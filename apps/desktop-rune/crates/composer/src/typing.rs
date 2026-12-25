//! What typing turns into: Markdown shortcuts, chips, and what Return does.

use rune::{Block, Key, KeyEvent, Mark, Mods, TextEdit};

use crate::draft::block_at;
use crate::markdown;
use crate::tokens;

/// How far back a chip may start. Longer lines are pasted, and pasted text is read whole.
const REACH: usize = 1024;

/// Runs after each typed character. Everything it does undoes separately from the typing.
pub(crate) fn typed(edit: &mut TextEdit, rich: bool) {
    let (caret, end) = edit.range();
    if caret != end || caret == 0 || edit.secondary_carets().next().is_some() {
        return;
    }
    let block = block_at(edit, caret);
    if block == Block::Code || edit.active_marks().contains(&Mark::Code) {
        return;
    }
    let mut start = edit.text[..caret].rfind('\n').map_or(0, |at| at + 1);
    let head = &edit.text[start..caret];
    if head.ends_with(' ')
        && rich
        && block == Block::Paragraph
        && let Some(block) = prefix(edit, head, start)
    {
        edit.undo_group(|edit| {
            edit.set_selection(start, caret);
            edit.insert("");
            edit.set_block(block);
        });
        return;
    }
    if caret - start > REACH {
        start = caret - REACH;
        while !edit.text.is_char_boundary(start) {
            start += 1;
        }
    }
    if edit.text[..caret].ends_with(char::is_whitespace) {
        chip(edit, start, caret);
    } else if rich && edit.text[..caret].ends_with(['*', '~', '`']) {
        emphasize(edit, start, caret);
    }
}

fn prefix(edit: &TextEdit, head: &str, start: usize) -> Option<Block> {
    let mark = &head[..head.len() - 1];
    match mark {
        "-" | "*" => return Some(Block::Bullet(0)),
        ">" => return Some(Block::Quote),
        _ if mark.bytes().all(|b| b == b'#') && (1..=6).contains(&mark.len()) => {
            return Some(Block::Heading(mark.len() as u8));
        }
        _ => {}
    }
    // A list counts from one, or goes on from the one above it.
    let number: usize = mark.strip_suffix('.')?.parse().ok()?;
    let line = edit.line_of_byte(start);
    let above = edit.blocks()[..line.min(edit.blocks().len())].iter().rev();
    let above = above.take_while(|block| **block == Block::Numbered(0)).count();
    (number == above + 1).then_some(Block::Numbered(0))
}

/// Turns the mention or skill that was just finished into a chip.
fn chip(edit: &mut TextEdit, start: usize, caret: usize) {
    let line = &edit.text[start..caret];
    let written = line.trim_end().len();
    let Some(token) = tokens::find(line, true).pop() else { return };
    // Only the word at the caret: one further back was turned back into text on purpose.
    let after = &line[token.range.end..written];
    if after.contains(|c: char| c.is_whitespace() || c.is_alphanumeric())
        || line.len() - written > 1
    {
        return;
    }
    let range = start + token.range.start..start + token.range.end;
    if edit.pills().any(|(pill, _)| pill.start < range.end && range.start < pill.end) {
        return;
    }
    let source = edit.text[range.clone()].to_owned();
    let caret = caret - range.len() + token.label.len();
    edit.undo_group(|edit| {
        edit.replace_with_pill(range, source, &token.label);
        edit.set_caret(caret);
    });
}

/// `**bold**` becomes bold when its last star is typed.
fn emphasize(edit: &mut TextEdit, start: usize, caret: usize) {
    let line = &edit.text[start..caret];
    let styles = [(Mark::Code, "`")].into_iter().chain(markdown::EMPHASIS);
    let Some((mark, delimiter)) = styles.into_iter().find(|(_, it)| line.ends_with(it)) else {
        return;
    };
    let width = delimiter.len();
    let inner = &line[..line.len() - width];
    let sign = &delimiter[..1];
    let alone = |at: usize| !inner[..at].ends_with(sign) && !inner[at + width..].starts_with(sign);
    let Some(open) = inner.rfind(delimiter).filter(|at| alone(*at)) else { return };
    let is_text = !inner[open + width..].is_empty()
        && !inner.ends_with(|c: char| c.is_whitespace() || sign.starts_with(c));
    if !is_text || !markdown::opens(line, open, width) {
        return;
    }
    let (open, close) = (start + open, caret - width);
    if edit.pills().any(|(pill, _)| pill.contains(&open) || pill.contains(&close)) {
        return;
    }
    edit.undo_group(|edit| {
        edit.set_selection(close, caret);
        edit.insert("");
        edit.set_selection(open, open + width);
        edit.insert("");
        edit.set_selection(open, close - width);
        edit.set_mark(mark.clone());
        edit.set_caret(close - width);
        // What is typed next is outside it.
        if edit.active_marks().contains(&mark) {
            edit.toggle_mark(mark);
        }
    });
}

/// What Return means where the caret is, before it means send.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Return {
    Send,
    NewLine,
    /// Finishes a line of three backticks, which opens or closes a code block.
    Fence,
}

pub(crate) fn on_return(edit: &TextEdit, rich: bool) -> Return {
    let (caret, end) = edit.range();
    if !rich || caret != end {
        return Return::Send;
    }
    let line = &edit.text[edit.line_range(edit.line_of_byte(caret))];
    match block_at(edit, caret) {
        Block::Code if line.trim() == "```" => Return::Fence,
        Block::Code => Return::NewLine,
        Block::Paragraph if markdown::is_fence(line) && edit.text[..caret].ends_with(line) => {
            Return::Fence
        }
        _ => Return::Send,
    }
}

/// Starts a line, going on with the list, quote or code the caret is in.
pub(crate) fn new_line(edit: &mut TextEdit) {
    edit.key(&KeyEvent { key: Key::Enter, mods: Mods::default() }, None);
}

pub(crate) fn finish_fence(edit: &mut TextEdit) {
    let line = edit.line_of_byte(edit.range().0);
    let blocks = edit.blocks();
    let above =
        blocks[..line.min(blocks.len())].iter().rev().take_while(|block| **block == Block::Code);
    let opens_here = block_at(edit, edit.range().0) != Block::Code || {
        // Fences alternate, so an even number above means this one opens.
        let first = line - above.count();
        let fences = edit.text.split('\n').skip(first).take(line - first);
        fences.filter(|text| text.starts_with("```")).count() % 2 == 0
    };
    edit.undo_group(|edit| {
        edit.set_block(Block::Code);
        edit.insert("\n");
        edit.set_block(if opens_here { Block::Code } else { Block::Paragraph });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::Draft;

    /// Types into an empty draft; a line break is what Return does when it does not send.
    fn type_in(text: &str) -> Draft {
        let mut draft = Draft::new("", Vec::new(), true);
        for c in text.chars() {
            if c == '\n' {
                match on_return(&draft.edit, true) {
                    Return::Fence => finish_fence(&mut draft.edit),
                    _ => new_line(&mut draft.edit),
                }
            } else {
                draft.edit.insert_user(&c.to_string());
                typed(&mut draft.edit, true);
            }
        }
        draft
    }

    #[test]
    fn typing_markdown_formats_as_it_goes() {
        let draft = type_in("- a\nb **c** `d` e");
        assert_eq!(&*draft.edit.text, "a\nb c d e");
        assert_eq!(draft.edit.blocks(), [Block::Bullet(0), Block::Bullet(0)]);
        assert_eq!(draft.prompt(), "- a\n- b **c** `d` e");
        assert_eq!(type_in("a *b* ~~c~~ 2 * 3 * 4").prompt(), "a *b* ~~c~~ 2 * 3 * 4");
        assert_eq!(type_in("***both*** x").prompt(), "***both*** x");
        assert_eq!(type_in("3. late").edit.blocks(), [Block::Paragraph]);
        assert_eq!(type_in("1. a\nb").prompt(), "1. a\n2. b");
    }

    #[test]
    fn fences_open_and_close_code() {
        let draft = type_in("```rs\nlet a = 1;\n```\nok");
        assert_eq!(draft.edit.blocks(), [Block::Code, Block::Code, Block::Code, Block::Paragraph]);
        assert_eq!(draft.prompt(), "```rs\nlet a = 1;\n```\nok");
    }

    #[test]
    fn a_finished_mention_is_a_chip_until_undone() {
        let mut draft = type_in("see @src/Main.rs, $review ");
        assert_eq!(&*draft.edit.text, "see Main.rs, Review ");
        assert_eq!(draft.prompt(), "see @src/Main.rs, $review ");
        draft.edit.undo();
        assert_eq!(&*draft.edit.text, "see Main.rs, $review ");
        draft.edit.insert_user("x");
        typed(&mut draft.edit, true);
        draft.edit.insert_user(" ");
        typed(&mut draft.edit, true);
        assert_eq!(&*draft.edit.text, "see Main.rs, $review x ");
    }
}
