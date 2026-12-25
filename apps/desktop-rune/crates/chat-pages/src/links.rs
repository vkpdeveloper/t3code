//! What a page may ask for once the person has touched it: a link, a picture, a shortcut.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::rc::Rc;

use rune::{KeyPlatform, Tx};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::keys;
use t3_timeline_user::{Media, Source, open_media};
use t3_web_view::WantsKey;

/// The shortcuts that work while a page has focus. They only change what is on screen, since a
/// page can lead someone into pressing a key.
const SHORTCUTS: [&str; 15] = [
    "commandPalette.toggle",
    "filePicker.toggle",
    "projectSearch.toggle",
    "chat.find",
    "preview.find",
    "sidebar.toggle",
    "rightPanel.toggle",
    "rightPanel.toggleMaximized",
    "threadPanel.toggle",
    "terminal.toggle",
    "preview.toggle",
    "navigation.back",
    "navigation.forward",
    "thread.previous",
    "thread.next",
];

pub fn wants_key(app: &App) -> WantsKey {
    let bindings = keys::bindings(app);
    Rc::new(move |event| {
        if !event.mods.cmd && !event.mods.ctrl {
            return false;
        }
        let mut hit = bindings.iter().filter(|it| it.chord.matches_on(event, KeyPlatform::Mac));
        let allowed = |command: &str| SHORTCUTS.contains(&command) || command.contains(".jump.");
        hit.next().is_some_and(|first| allowed(&first.command))
            && hit.all(|it| allowed(&it.command))
    })
}

/// Answers `ui/open-link` from a page.
pub fn open_link(app: &mut App, tx: &mut Tx, thread: &ThreadRef, message: &Value) -> Option<Value> {
    let id = message.get("id").filter(|id| id.is_string() || id.is_number())?;
    let wanted = &message["params"];
    let url = wanted["url"].as_str().filter(|url| is_web(url))?;
    if wanted["metaKey"] == true || wanted["ctrlKey"] == true {
        t3_ui::open_link(app, tx, url);
    } else {
        t3_markdown::open_address(app, tx, thread, url);
    }
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} }))
}

pub fn is_web(url: &str) -> bool {
    let starts = |scheme: &str| {
        url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    starts("https://") || starts("http://")
}

pub fn open_pictures(app: &mut App, tx: &mut Tx, thread: &ThreadRef, params: &Value) {
    let Some(clicked) = picture(params) else { return };
    let mut pictures = Vec::new();
    let mut at = None;
    for (index, entry) in params["images"].as_array().into_iter().flatten().enumerate() {
        let Some(picture) = picture(entry) else { continue };
        if params["index"].as_u64() == Some(index as u64) && picture.0 == clicked.0 {
            at = Some(pictures.len());
        }
        pictures.push(picture);
    }
    let (pictures, index) = match at {
        Some(at) => (pictures, at),
        None => (vec![clicked], 0),
    };
    let media = pictures.into_iter().enumerate().map(|(index, (source, name))| {
        Media::image(format!("page-picture-{index}"), Source::url(source), name)
    });
    open_media(app, tx, media.collect(), index, Some(thread.clone()));
}

/// The address and name of a picture the app may fetch for a page. The page itself cannot reach
/// this machine or its network, so it cannot have the app do it either.
fn picture(entry: &Value) -> Option<(String, String)> {
    let source = entry["src"].as_str()?;
    let is_data = source.get(..5).is_some_and(|start| start.eq_ignore_ascii_case("data:"));
    let allowed = if is_data {
        let kind = source[5..].split([';', ',']).next().unwrap_or_default().trim();
        kind.is_empty() || kind.to_ascii_lowercase().starts_with("image/")
    } else {
        is_web(source) && !is_local(source)
    };
    let name: String =
        entry["name"].as_str().unwrap_or_default().trim().chars().take(200).collect();
    let name = if name.is_empty() { "Image".to_owned() } else { name };
    allowed.then(|| (source.to_owned(), name))
}

/// Whether a web address names this machine or something on its network.
fn is_local(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    // A backslash is a slash to whoever fetches it.
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default().to_ascii_lowercase();
    if let Some(inside) = host.strip_prefix('[') {
        let address = inside.split(']').next().unwrap_or_default().parse::<Ipv6Addr>();
        return address.map_or(true, |address| {
            let first = address.segments()[0];
            let near = first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80;
            near || first == 0
        });
    }
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.');
    if let Ok(address) = host.parse::<Ipv4Addr>() {
        let [a, b, ..] = address.octets();
        let shared = a == 100 && (64..128).contains(&b);
        return a == 0
            || shared
            || address.is_loopback()
            || address.is_private()
            || address.is_link_local();
    }
    // Numbers in other notations, such as 0x7f000001 or 127.1, are addresses too.
    let last = host.rsplit('.').next().unwrap_or_default();
    let numeric = last.starts_with(|c: char| c.is_ascii_digit());
    let names = [".localhost", ".local", ".internal", ".ts.net"];
    numeric || !host.contains('.') || names.iter().any(|name| host.ends_with(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_cannot_have_the_app_fetch_from_the_local_network() {
        let local = [
            "http://localhost:3000/a.png",
            "https://user@127.0.0.1/a",
            "http://127.1/a",
            "http://0x7f000001/a",
            "http://2130706433/a",
            "http://192.168.1.4/a",
            "http://100.100.2.3/a",
            "http://169.254.169.254/latest",
            "http://[::1]:80/a",
            "http://[::ffff:127.0.0.1]/a",
            "http://[fd00::1]/a",
            "http://printer.local/a",
            "http://nas/a",
            "http://studio.tail1234.ts.net/a",
            r"http://localhost\@example.com/a",
        ];
        for url in local {
            assert!(picture(&json!({ "src": url })).is_none(), "{url}");
        }
        for url in ["https://example.com/a.png", "http://8.8.8.8/a", "data:image/png;base64,AA"] {
            assert!(picture(&json!({ "src": url })).is_some(), "{url}");
        }
        assert!(picture(&json!({ "src": "data:text/html,hi" })).is_none());
        assert!(picture(&json!({ "src": "file:///etc/passwd" })).is_none());
    }
}
