//! A message being written.

use std::ops::Range;

use rune::{Block, Mark, MarkRange, TextEdit};
use serde_json::Value;

use crate::markdown::{self, Doc};
use crate::tokens;
use t3_requests::pasted::Keys;

pub(crate) struct Draft {
    pub edit: TextEdit,
    /// Records of the context chips in the text.
    pub contexts: Vec<Value>,
    /// Why the last message did not go.
    pub error: Option<String>,
    pub background_refusal: bool,
    /// The next message starts a fresh session.
    pub fresh: bool,
    /// The message shown from the history: its id, and the text as the editor holds it.
    pub recalled: Option<(t3_store::Id, String)>,
    pub unsaved: bool,
    /// Pasted keys that wait to be stored.
    pub keys: Keys,
}

impl Draft {
    pub fn new(prompt: &str, contexts: Vec<Value>, rich: bool) -> Self {
        Self {
            edit: editor(markdown::parse(prompt, rich), rich),
            contexts,
            error: None,
            background_refusal: false,
            fresh: false,
            recalled: None,
            unsaved: false,
            keys: Keys::default(),
        }
    }

    pub fn prompt(&self) -> String {
        markdown::serialize(&self.edit)
    }

    pub fn is_empty(&self) -> bool {
        self.edit.text.trim().is_empty()
    }

    pub fn is_rich(&self) -> bool {
        self.edit.allows_mark(&Mark::Bold)
    }

    /// Records whose chip is still in the text, in a message's shape.
    pub fn context(&self) -> Option<Value> {
        let mut named: Vec<&str> =
            self.edit.pills().filter_map(|(_, id)| tokens::context_id(id)).collect();
        // An annotation names its screenshot even when the image has no chip of its own.
        for record in &self.contexts {
            if record["kind"] == "preview-annotation"
                && record["contextId"].as_str().is_some_and(|id| named.contains(&id))
                && let Some(image) = record["screenshotContextId"].as_str()
            {
                named.push(image);
            }
        }
        let records = self
            .contexts
            .iter()
            .filter(|record| record["contextId"].as_str().is_some_and(|id| named.contains(&id)));
        let records: Vec<&Value> = records.collect();
        (!records.is_empty()).then(|| serde_json::json!({ "version": 1, "records": records }))
    }

    pub fn add_context(&mut self, record: Value) {
        self.contexts.retain(|other| other["contextId"] != record["contextId"]);
        self.contexts.push(record);
    }

    /// Reads a prompt the way it would be shown at `range`: literally inside a code block.
    pub fn read(&self, prompt: &str, range: &Range<usize>) -> Doc {
        let prompt = prompt.replace("\r\n", "\n").replace('\r', "\n");
        if block_at(&self.edit, range.start) == Block::Code {
            let blocks = vec![Block::Code; prompt.split('\n').count()];
            return Doc { text: prompt, marks: Vec::new(), blocks };
        }
        markdown::parse(&prompt, self.is_rich())
    }
}

fn editor(doc: Doc, rich: bool) -> TextEdit {
    let mut edit = TextEdit::new(doc.text).rich().with_return_inserts_newline(true);
    if rich {
        // What Markdown can hold.
        edit = edit.allow_marks([Mark::Bold, Mark::Italic, Mark::Strike, Mark::Code]).allow_blocks(
            [Block::Bullet(0), Block::Numbered(0), Block::Quote, Block::Code]
                .into_iter()
                .chain((1..=6).map(Block::Heading)),
        );
    } else {
        edit = edit.allow_marks([]).allow_blocks([]);
    }
    edit.set_blocks(doc.blocks);
    edit.set_marks(doc.marks);
    edit.set_caret(edit.text.len());
    edit.clear_history();
    edit
}

pub(crate) fn block_at(edit: &TextEdit, at: usize) -> Block {
    edit.blocks().get(edit.line_of_byte(at)).copied().unwrap_or_default()
}

/// Puts formatted text in place of `range`, as one step for undo, with the caret after it.
pub(crate) fn splice(edit: &mut TextEdit, range: Range<usize>, doc: Doc) {
    edit.undo_group(|edit| {
        let lines = edit.text.split('\n').count();
        let mut blocks = edit.blocks().to_vec();
        blocks.resize(lines, Block::Paragraph);
        let (first, last) = (edit.line_of_byte(range.start), edit.line_of_byte(range.end));
        let at_line_start = edit.line_range(first).start == range.start;
        let marks = edit.marks().to_vec();

        edit.clear_typing_style();
        edit.set_selection(range.start, range.end);
        edit.insert(&doc.text);
        let end = range.start + doc.text.len();

        let mut inserted = doc.blocks;
        inserted.resize(doc.text.split('\n').count(), Block::Paragraph);
        // A line that already has text, or a list item, keeps what it is.
        if !at_line_start || inserted[0] == Block::Paragraph {
            inserted[0] = blocks[first];
        }
        blocks.splice(first..=last, inserted);

        let plain = doc.marks.is_empty();
        let mut kept: Vec<MarkRange> = Vec::with_capacity(marks.len() + doc.marks.len());
        for mark in marks {
            let old = mark.range();
            let is_pill = mark.mark.pill_id().is_some();
            let around = old.start < range.start && range.end < old.end;
            if around && plain && !is_pill {
                kept.push(MarkRange::new(
                    old.start..old.end - range.len() + doc.text.len(),
                    mark.mark,
                ));
                continue;
            }
            if is_pill && old.start < range.end && range.start < old.end {
                continue;
            }
            if old.start < range.start {
                kept.push(MarkRange::new(old.start..old.end.min(range.start), mark.mark.clone()));
            }
            if old.end > range.end {
                let from = old.start.max(range.end) - range.end + end;
                kept.push(MarkRange::new(from..old.end - range.end + end, mark.mark));
            }
        }
        kept.extend(doc.marks.into_iter().map(|mark| {
            MarkRange::new(mark.start + range.start..mark.end + range.start, mark.mark)
        }));
        edit.set_blocks(blocks);
        edit.set_marks(kept);
        edit.set_caret(end);
        edit.clear_typing_style();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spliced(prompt: &str, range: Range<usize>, insert: &str) -> Draft {
        let mut draft = Draft::new(prompt, Vec::new(), true);
        let doc = draft.read(insert, &range);
        splice(&mut draft.edit, range, doc);
        draft
    }

    #[test]
    fn inserted_text_keeps_what_is_around_it() {
        // The text is "a bold z", with the range inside "bold".
        assert_eq!(spliced("a **bold** z", 4..5, "XX").prompt(), "a **boXXd** z");
        assert_eq!(spliced("- one\n- two", 3..3, " **b**\nc").prompt(), "- one **b**\nc\n- two");
        assert_eq!(spliced("```\nx\n```", 5..5, "**y**\nz").prompt(), "```\nx**y**\nz\n```");
        assert_eq!(spliced("see @a/b.rs now", 0..3, "read").prompt(), "read @a/b.rs now");
    }

    #[test]
    fn an_insert_is_one_step_to_undo() {
        let before = "# Title\nsee @a/b.rs **now**";
        let mut draft = spliced(before, 6..14, "- $review it\n- x");
        assert_ne!(draft.prompt(), before);
        draft.edit.undo();
        assert_eq!(draft.prompt(), before);
    }

    #[test]
    fn restored_references_keep_their_records_and_annotation_screenshot() {
        let prompt = "[Reply](t3-context://v1/response/r) [Page](t3-context://v1/preview-annotation/a) [Review](t3-context://v1/review-comment/c) ![Photo](t3-context://v1/image/i) [File](t3-context://v1/file/f) [Note](t3-context://v1/note/n)";
        let records = serde_json::json!([
            {"kind":"response","contextId":"r","itemId":"original"},
            {"kind":"preview-annotation","contextId":"a","screenshotContextId":"s"},
            {"kind":"image","contextId":"s","attachmentId":"shot"},
            {"kind":"review-comment","contextId":"c","diff":"-old"},
            {"kind":"image","contextId":"i","attachmentId":"photo"},
            {"kind":"file","contextId":"f","attachmentId":"file"},
            {"kind":"note","contextId":"n","payload":{"text":"full text"}},
        ]);
        for rich in [true, false] {
            let draft = Draft::new(prompt, records.as_array().unwrap().clone(), rich);
            assert_eq!(draft.prompt(), prompt);
            assert_eq!(draft.context().unwrap()["records"], records);
        }
    }

    #[test]
    fn only_context_that_is_still_named_is_sent() {
        let record = |id: &str| serde_json::json!({ "contextId": id });
        let contexts = vec![record("note_1"), record("note_2")];
        let draft = Draft::new("[a](t3-context://v1/note/note_2) hi", contexts, true);
        assert_eq!(draft.context().unwrap()["records"], serde_json::json!([record("note_2")]));
    }
}
