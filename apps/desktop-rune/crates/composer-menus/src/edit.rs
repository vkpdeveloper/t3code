//! What accepting a suggestion does to the message.

use std::ops::Range;

use serde_json::{Value, json};
use t3_core::ThreadRef;

use crate::fold::basename;

/// A suggestion was taken by key, click or, for `:skill`, once its file was read. The composer
/// applies the edit and then calls [`crate::update`] with the new text.
#[derive(Clone, Debug)]
pub struct Accepted {
    pub thread: ThreadRef,
    pub edit: Edit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Bytes of the text to replace.
    pub range: Range<usize>,
    /// What `range` held. When the text there has changed since, drop the edit.
    pub replaces: String,
    /// The caret goes after it.
    pub text: String,
    /// What `text`, less its trailing space, is drawn as. Plain text when None.
    pub pill: Option<Pill>,
    /// What to do once the text is replaced.
    pub action: Option<Action>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pill {
    File {
        path: String,
        directory: bool,
    },
    Skill {
        name: String,
    },
    /// A browser or this computer: `@Browser Use`.
    Tool {
        name: &'static str,
    },
    Model {
        instance: String,
        slug: String,
        label: String,
    },
    /// A thread, machine, bot or pull request. `record` goes in the message's context, as
    /// `packages/contracts/src/composerContext.ts` describes it.
    Context {
        record: Value,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Opens the model picker.
    Model,
    /// Asks for a key or password, starting where the command was.
    Secret,
    Fork,
    /// Starts a fresh session.
    Clear,
    UsageLimits,
    Wrapped,
}

/// `[name](path)`, as files are written in messages.
pub fn file_link(path: &str) -> String {
    let mut label = String::new();
    for c in basename(path.trim_end_matches(['/', '\\'])).chars() {
        match c {
            '[' => label.push_str("&#91;"),
            ']' => label.push_str("&#93;"),
            '\\' | '*' | '_' | '~' | '&' | '`' | '<' => label.extend(['\\', c]),
            _ => label.push(c),
        }
    }
    let here = if needs_here(path) { "./" } else { "" };
    format!("[{label}]({here}{})", encode_path(path))
}

/// Whether a path would read as a web address or a plain word without `./` before it.
fn needs_here(path: &str) -> bool {
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    if path.starts_with(['/', '\\']) || drive {
        return false;
    }
    let scheme = path.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    let extension = path.rsplit_once('.').is_some_and(|(_, extension)| {
        !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric())
    });
    scheme || !(path.contains('/') || extension)
}

fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b";,/:@=+$-_.!~*'".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A link to a record of the message's context, and the record. `producer` names what it points
/// at, `fields` is the rest of the record.
pub fn context(kind: &str, label: &str, producer: &str, fields: Value) -> (String, Pill) {
    let id = context_id(&format!("{kind}_{producer}"));
    let label = context_label(label, kind);
    let mut record = json!({ "version": 1, "kind": kind, "contextId": id, "label": label });
    if let (Some(record), Value::Object(fields)) = (record.as_object_mut(), fields) {
        record.extend(fields);
    }
    (format!("[{label}](t3-context://v1/{kind}/{id}) "), Pill::Context { record })
}

fn context_label(label: &str, fallback: &str) -> String {
    let plain = label.replace(['[', ']', '\\', '\r', '\n'], " ");
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut length = 0;
    let short: String = plain
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= 200
        })
        .collect();
    if short.is_empty() { fallback.to_owned() } else { short }
}

/// The same id the web app gives, so a thread mentioned from two clients is one record.
fn context_id(producer: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if (1..=128).contains(&producer.len()) && producer.chars().all(plain) {
        return producer.to_owned();
    }
    let parts = producer.split(|c| !plain(c)).filter(|part| !part.is_empty());
    let slug = parts.collect::<Vec<_>>().join("-");
    let slug = slug.trim_matches('-');
    let slug = &slug[..slug.len().min(48)];
    let slug = if slug.is_empty() { "ctx" } else { slug };
    let units: Vec<u16> = producer.encode_utf16().collect();
    let hash = |seed: u32, units: &mut dyn Iterator<Item = &u16>| {
        units.fold(seed, |hash, unit| (hash ^ u32::from(*unit)).wrapping_mul(0x0100_0193))
    };
    let forward = hash(0x811c_9dc5, &mut units.iter());
    let backward = hash(0x9dc5_811c, &mut units.iter().rev());
    format!("{slug}-{forward:08x}{backward:08x}")
}

/// A skill file's instructions, without the fields at its top.
pub fn skill_instructions(contents: &str) -> Option<String> {
    let contents = contents.trim_start_matches('\u{feff}');
    let body = contents
        .strip_prefix("---")
        .and_then(|rest| rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')))
        .and_then(|fields| {
            let mut at = 0;
            fields.split_inclusive('\n').find_map(|line| {
                at += line.len();
                (line.trim_end() == "---").then(|| &fields[at..])
            })
        })
        .unwrap_or(contents)
        .trim();
    (!body.is_empty()).then(|| format!("{body}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_as_links() {
        assert_eq!(file_link("src/main.rs"), "[main.rs](src/main.rs)");
        assert_eq!(file_link("src/a (b)#1?.ts"), "[a (b)#1?.ts](src/a%20%28b%29%231%3F.ts)");
        assert_eq!(file_link("app/[id]_x.tsx"), "[&#91;id&#93;\\_x.tsx](app/%5Bid%5D_x.tsx)");
        assert_eq!(file_link("src"), "[src](./src)");
        assert_eq!(file_link("/tmp/plan"), "[plan](/tmp/plan)");
        assert_eq!(file_link("docs/日本.md"), "[日本.md](docs/%E6%97%A5%E6%9C%AC.md)");
    }

    #[test]
    fn a_context_link_names_its_record() {
        let fields = json!({ "threadId": "t1" });
        let (text, pill) = context("thread", "Fix [sync]\nnow", "t1", fields);
        assert_eq!(text, "[Fix sync now](t3-context://v1/thread/thread_t1) ");
        let Pill::Context { record } = pill else { panic!() };
        assert_eq!(record["contextId"], "thread_t1");
        assert_eq!(record["threadId"], "t1");
        // Ids that do not fit in a link get a short name and a hash.
        assert_eq!(context_id("bot_env:one"), "bot_env-one-c9ff8b38d9ba09b3");
        assert_eq!(context_id("::"), "ctx-980630f591da3738");
        assert_eq!(context_id("thread_日本"), "thread_-657c1823421adb78");
    }

    #[test]
    fn skill_instructions_leave_out_the_fields() {
        let text = |contents| skill_instructions(contents);
        assert_eq!(text("---\nname: a\n---\n\nDo it.\n").as_deref(), Some("Do it.\n"));
        assert_eq!(text("Do it.").as_deref(), Some("Do it.\n"));
        assert_eq!(text("---\nname: a\n---\n"), None);
    }
}
