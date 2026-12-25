//! What a paste into the message becomes: text, files, or a file made of very long text.

use std::path::PathBuf;

use rune::{ClipboardContent, Tx};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Toast, toast};

use crate::intake::{self, Incoming};
use crate::kind::{FileLimit, MAX_FILES, MAX_TEXT, size_label};
use crate::model::{Attachments, Source};

const LONG_TEXT: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Default)]
pub struct Paste {
    /// How long the message is without the text the paste replaces, in UTF-16 units as the
    /// server counts it.
    pub text_chars: usize,
    /// Pasted with Ctrl+Shift+V, which keeps text as text whatever its length.
    pub as_text: bool,
}

/// Call it first from the editor's paste handler. True means the paste is dealt with; false means
/// its text still belongs in the editor.
pub fn paste(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    content: &ClipboardContent,
    how: Paste,
) -> bool {
    let text = content.text();
    if !(how.as_text && !text.is_empty()) {
        let files = files(content.files(), text);
        if !files.is_empty() {
            let files = files.into_iter().map(Incoming::path).collect();
            intake::add(app, tx, thread, files);
            return true;
        }
        if let Some(image) = content.image() {
            let place = place_image(text, content.html());
            if place != ImagePlace::Ignored {
                let image = Incoming {
                    name: "image.png".into(),
                    source: Source::Memory(image.png().into()),
                    mime: None,
                    origin: None,
                };
                intake::add(app, tx, thread, vec![image]);
            }
            if place == ImagePlace::Instead {
                return true;
            }
        }
    }
    long_text(app, tx, thread, text, how)
}

/// File managers offer copied files beside a list of their names or paths. Text that says
/// anything else was copied for its own sake.
fn files(files: &[PathBuf], text: &str) -> Vec<PathBuf> {
    let names_one = |line: &str| {
        files.iter().any(|file| {
            let name = file.file_name().and_then(|name| name.to_str());
            line.starts_with("file://") || name == Some(line) || file.to_str() == Some(line)
        })
    };
    let only_names = text.lines().map(str::trim).filter(|line| !line.is_empty()).all(names_one);
    if only_names { files.to_vec() } else { Vec::new() }
}

#[derive(Debug, PartialEq, Eq)]
enum ImagePlace {
    /// The picture is what was copied.
    Instead,
    /// The text has pictures in it.
    Beside,
    /// Spreadsheets offer a picture of the cells they copy.
    Ignored,
}

fn place_image(text: &str, html: Option<&str>) -> ImagePlace {
    let has_picture = html.is_none_or(|html| html.to_ascii_lowercase().contains("<img"));
    match (text.trim().is_empty() || html.is_some_and(is_only_image), has_picture) {
        (true, _) => ImagePlace::Instead,
        (false, true) if html.is_some() => ImagePlace::Beside,
        _ => ImagePlace::Ignored,
    }
}

/// Browsers copy an image as its address in the text and a lone `<img>` in the HTML.
fn is_only_image(html: &str) -> bool {
    let (mut images, mut in_tag, mut tag) = (0, false, String::new());
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                images += usize::from(tag.to_ascii_lowercase().starts_with("img"));
            }
            _ if in_tag => tag.push(c),
            _ if c.is_whitespace() => {}
            _ => return false,
        }
    }
    images == 1
}

fn long_text(app: &mut App, tx: &mut Tx, thread: &ThreadRef, text: &str, how: Paste) -> bool {
    let overflows = how.text_chars + text.encode_utf16().count() > MAX_TEXT;
    if !overflows && (how.as_text || text.len() < LONG_TEXT) {
        return false;
    }
    let items = app.get::<Attachments>().items(thread);
    let name = free_name(items.iter().map(|item| item.name.as_str()));
    let size = text.len() as u64;
    let has_room = items.len() < MAX_FILES;
    let fits = match FileLimit::of(app, &thread.environment) {
        FileLimit::Up { max, .. } => size <= max,
        FileLimit::Unsupported => false,
    };
    if !how.as_text && fits && has_room {
        let file = Incoming {
            name: name.clone(),
            source: Source::Memory(text.as_bytes().into()),
            mime: Some("text/plain;charset=utf-8".into()),
            origin: Some(json!({ "_tag": "pasted-text" })),
        };
        intake::add(app, tx, thread, vec![file]);
        let shortcut = if cfg!(target_os = "macos") { "⇧⌘V" } else { "Ctrl+Shift+V" };
        let detail = [("size", size_label(app, size).into()), ("shortcut", shortcut.into())];
        let title = t(app, "Large paste attached as {name}", &[("name", name.into())]);
        let detail = t(app, "{size} · Use {shortcut} to keep a large paste inline.", &detail);
        toast(app, tx, Toast::info(title).description(detail).key("large-paste"));
        return true;
    }
    if !overflows {
        return false;
    }
    let (title, detail) = if fits {
        (
            "Pasted text is too large for this message",
            "Remove some text or an attachment, then paste again.",
        )
    } else {
        (
            "Pasted text is too large to attach",
            "Reduce the clipboard contents or save a smaller excerpt as a file.",
        )
    };
    let (title, detail) = (t(app, title, &[]), t(app, detail, &[]));
    toast(app, tx, Toast::error(title).description(detail).key("large-paste"));
    true
}

fn free_name<'a>(taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let free = |name: &String| !taken.clone().any(|other| other.eq_ignore_ascii_case(name));
    let mut names = std::iter::once("pasted-text.txt".to_owned())
        .chain((2..).map(|n| format!("pasted-text-{n}.txt")));
    names.find(free).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_taken_only_when_it_is_the_point() {
        let place = place_image;
        assert_eq!(place("", None), ImagePlace::Instead);
        let lone = "<meta charset='utf-8'><img src=\"https://a.b/c.png\">";
        assert_eq!(place("https://a.b/c.png", Some(lone)), ImagePlace::Instead);
        assert_eq!(place("Hi", Some("<p>Hi</p><img src=x>")), ImagePlace::Beside);
        assert_eq!(place("1\t2", Some("<table><td>1<td>2</table>")), ImagePlace::Ignored);
    }

    #[test]
    fn copied_files_win_over_their_own_names() {
        let paths = [PathBuf::from("/a/b.txt"), PathBuf::from("/a/c.png")];
        assert_eq!(files(&paths, "/a/b.txt\n/a/c.png\n").len(), 2);
        assert_eq!(files(&paths, "b.txt\r\nc.png").len(), 2);
        assert_eq!(files(&paths, "").len(), 2);
        assert!(files(&paths, "see b.txt").is_empty());
    }

    #[test]
    fn pasted_files_never_share_a_name() {
        assert_eq!(free_name([].into_iter()), "pasted-text.txt");
        let taken = ["Pasted-Text.txt", "pasted-text-2.txt"];
        assert_eq!(free_name(taken.into_iter()), "pasted-text-3.txt");
    }
}
