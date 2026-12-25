//! Replies to one message. A sent reply starts with a link to what it answers, and its context has
//! the words. Follows `composerContextReferences.ts` and `assistantCitations.ts`.

use serde_json::{Value, json};
use t3_core::ThreadRef;
use t3_store::Id;

const LINK: &str = "](t3-context://v1/";
/// Enough of a message to recognise it, not to send it again.
const OPENING: usize = 300;
const LABEL: usize = 64;
const CONTEXT: usize = 32;

/// The message the next one answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub item: Id,
    pub message: Id,
    pub text: String,
    /// The user answers a message of their own.
    pub mine: bool,
    start: usize,
    prefix: String,
    suffix: String,
}

/// What a sent reply answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub text: String,
    pub item: Id,
}

fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first `units` UTF-16 units, which is how the server counts, without half a character.
fn first(text: &str, units: usize) -> &str {
    let mut count = 0;
    let fits = |(_, letter): &(usize, char)| {
        count += letter.len_utf16();
        count <= units
    };
    let end = text.char_indices().take_while(fits).last();
    &text[..end.map_or(0, |(at, letter)| at + letter.len_utf8())]
}

fn context_id(message: &str) -> String {
    let id = format!("response_{message}");
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if id.len() <= 128 && id.chars().all(plain) {
        return id;
    }
    let mut slug = String::new();
    for letter in id.chars() {
        if plain(letter) {
            slug.push(letter);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(48).collect();
    let units: Vec<u16> = id.encode_utf16().collect();
    let hash = |seed: u32, units: &mut dyn Iterator<Item = &u16>| {
        units.fold(seed, |hash, unit| (hash ^ u32::from(*unit)).wrapping_mul(0x0100_0193))
    };
    let forward = hash(0x811c_9dc5, &mut units.iter());
    let backward = hash(0x9dc5_811c, &mut units.iter().rev());
    format!("{slug}-{forward:08x}{backward:08x}")
}

impl Reply {
    pub fn new(bubble: &crate::rows::Bubble, words: &str, passage: Option<(&str, usize)>) -> Self {
        let whole =
            if bubble.mine { squash(words) } else { squash(&t3_markdown::plain_text(words)) };
        let selected = passage.map(|(words, offset)| (squash(words), offset));
        let (before, text) = match selected.as_ref() {
            Some((text, offset)) if !text.is_empty() => {
                let at = whole
                    .match_indices(text)
                    .map(|(at, _)| at)
                    .min_by_key(|at| at.abs_diff(*offset))
                    .unwrap_or(0);
                (&whole[..at], first(text, 8_000))
            }
            _ => ("", first(&whole, OPENING)),
        };
        let rest = whole[before.len()..].strip_prefix(text).unwrap_or("");
        let start = before.encode_utf16().count();
        let mut prefix = before.len();
        let mut units = 0;
        for (at, c) in before.char_indices().rev() {
            units += c.len_utf16();
            if units > CONTEXT {
                break;
            }
            prefix = at;
        }
        Self {
            item: bubble.item.clone(),
            message: bubble.message.clone(),
            mine: bubble.mine,
            text: text.to_owned(),
            start,
            prefix: before[prefix..].to_owned(),
            suffix: first(rest, CONTEXT).to_owned(),
        }
    }
}

/// The text and context of a message that answers another.
pub fn quoting(thread: &ThreadRef, reply: &Reply, text: &str) -> (String, Value) {
    let opening = &reply.text;
    let end = reply.start + opening.encode_utf16().count();
    let label = squash(&first(opening, LABEL).replace(['[', ']', '\\'], " "));
    let label = if label.is_empty() { "response" } else { &label };
    let id = context_id(&reply.message);
    let mut record = json!({
        "version": 1,
        "kind": "response",
        "contextId": id,
        "label": label,
        "citation": {
            "version": 1,
            "environmentId": thread.environment,
            "threadId": thread.thread,
            "messageId": reply.message,
            "text": opening,
            "start": reply.start,
            "end": end,
            "prefix": reply.prefix,
            "suffix": reply.suffix,
        },
        "itemId": reply.item,
    });
    if reply.mine {
        record["author"] = "user".into();
    }
    let text = format!("[{label}{LINK}response/{id}) {text}");
    (text, json!({ "version": 1, "records": [record] }))
}

/// Splits what a sent reply answers off its text.
pub fn split<'a>(text: &'a str, context: Option<&Value>) -> (Option<Quote>, &'a str) {
    let quote = || {
        let from = text.trim_start().strip_prefix('[')?;
        let (_, rest) = from.split_once(LINK).filter(|(label, _)| !label.contains(']'))?;
        let (id, rest) = rest.strip_prefix("response/")?.split_once(')')?;
        let records = context?["records"].as_array()?;
        let record = records.iter().find(|it| it["contextId"] == id)?;
        let text = squash(record["citation"]["text"].as_str()?);
        Some((Quote { text, item: record["itemId"].as_str()?.into() }, rest.trim_start()))
    };
    match quote() {
        Some((quote, rest)) => (Some(quote), rest),
        None => (None, text),
    }
}

/// The text with its links to context as plain words.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(LINK) {
        let after = &rest[at + LINK.len()..];
        let (Some(open), Some(end)) = (rest[..at].rfind('['), after.find(')')) else {
            out.push_str(&rest[..at + LINK.len()]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..at]);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The first line that says something, without its Markdown marks, for lists.
pub fn preview(text: &str, longest: usize) -> String {
    let mut fenced = false;
    let line = text.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with("```") {
            fenced = !fenced;
            return None;
        }
        let marks = ['#', '>', '-', '*', '+', ' '];
        let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let line = match numbered.strip_prefix(". ").or(numbered.strip_prefix(") ")) {
            Some(rest) if numbered.len() < line.len() => rest,
            _ => line.trim_start_matches(marks),
        };
        let line = unlinked(line).replace(['`'], "").replace("**", "").replace("__", "");
        (!fenced && !line.trim().is_empty()).then(|| line.trim().to_owned())
    });
    let line = line.unwrap_or_default();
    if line.chars().count() <= longest {
        return line;
    }
    let cut: String = line.chars().take(longest - 1).collect();
    format!("{}…", cut.trim_end())
}

/// `[words](address)` as its words.
fn unlinked(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(middle) = rest.find("](") {
        let (Some(open), Some(end)) = (rest[..middle].rfind('['), rest[middle..].find(')')) else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..middle]);
        rest = &rest[middle + end + 1..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_preview_is_the_first_line_that_says_something() {
        let text = "```sh\nls\n```\n\n## **Done**, see [the PR](https://x.y/1)\nmore";
        assert_eq!(super::preview(text, 80), "Done, see the PR");
        assert_eq!(super::preview("1. first\n2. second", 80), "first");
        assert_eq!(super::preview("2024 was long", 6), "2024…");
    }

    use super::*;

    #[test]
    fn a_reply_comes_back_as_the_quote_it_was_sent_with() {
        let thread = ThreadRef { environment: "mac".into(), thread: "chat".into() };
        let bubble = crate::rows::Bubble {
            item: "item".into(),
            message: "message:7".into(),
            ..Default::default()
        };
        let reply = Reply::new(&bubble, &format!("Fixed [the]  test.\n{}", "a".repeat(400)), None);
        let (text, context) = quoting(&thread, &reply, "Thanks!");
        let citation = &context["records"][0]["citation"];
        assert_eq!(citation["end"], 300);
        assert_eq!(citation["suffix"].as_str().unwrap().len(), 32);
        assert!(text.starts_with("[Fixed the test. aaa"));

        let (quote, rest) = split(&text, Some(&context));
        assert_eq!(rest, "Thanks!");
        assert_eq!(quote.unwrap().item, "item".into());
        assert_eq!(split(&text, None).0, None);

        let reply = Reply::new(&bubble, "First 🐝 **the second** reply", Some(("the second", 11)));
        let (_, context) = quoting(&thread, &reply, "Why?");
        let citation = &context["records"][0]["citation"];
        assert_eq!(citation["text"], "the second");
        assert_eq!(citation["start"], 9);
        assert_eq!(citation["end"], 19);
        assert_eq!(citation["prefix"], "First 🐝 ");
        assert_eq!(citation["suffix"], " reply");
        let repeated = Reply::new(&bubble, "one and one", Some(("one", 8)));
        assert_eq!(repeated.start, 8);
        assert_eq!(plain("See [Fix it](t3-context://v1/thread/a) now"), "See Fix it now");
    }

    #[test]
    fn ids_the_server_cannot_take_are_named_by_their_hash() {
        assert_eq!(context_id("abc-1"), "response_abc-1");
        let id = context_id("message:7");
        assert!(
            id.starts_with("response_message-7-") && id.len() == "response_message-7-".len() + 16
        );
    }
}
