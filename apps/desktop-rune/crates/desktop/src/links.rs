//! One running app, and the links the system hands it: `t3code://pair`, `t3code://threads/..`.
//! Installing the app registers the scheme (see `packaging`); running it never does.

use rune::Tx;
use rune_url::Url;
use t3_core::intent::{InsertText, Navigate};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_ui::{Toast, toast};

const MAX_PROMPT: usize = 8_000;

/// Not the Electron app's, so both can be installed and open at once.
pub(crate) const fn app_id() -> &'static str {
    if cfg!(debug_assertions) { "com.t3tools.t3code.rune.dev" } else { "com.t3tools.t3code.rune" }
}

pub(crate) const fn scheme() -> &'static str {
    if cfg!(debug_assertions) { "t3code-dev" } else { "t3code" }
}

/// A `t3code://` link no part of this crate handles: a new thread link or a sign-in callback.
/// Listen with `app.on::<AppLink>(..)`. The text comes from outside, so treat it as such.
pub struct AppLink(pub String);

/// The pairing link that opened `Route::Page("pair")`, once. It holds a one-time token and any
/// web page can open one, so the page shows the host and asks before using it.
pub fn take_pairing_link(app: &mut App) -> Option<String> {
    app.get_mut::<Links>().pairing.take()
}

/// The prompt a link carries without the characters nobody can see, and how many those were.
/// The error is a sentence for the person.
pub fn link_prompt(app: &App, raw: &str) -> Result<(String, usize), String> {
    clean(raw).map_err(|refused| refused.reason(app))
}

#[derive(Default)]
struct Links {
    pairing: Option<String>,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Links::default());
}

/// Hands this launch's links to the app already running and ends this process, if there is one.
pub(crate) fn configure(app: rune::App<App>) -> rune::App<App> {
    rune::set_app_id(app_id());
    rune::url_schemes([scheme()]);
    if !rune::is_headless() && !rune::single_instance(app_id()) {
        std::process::exit(0);
    }
    app.on_open_url(open)
}

#[derive(Debug, PartialEq)]
enum Link {
    Pair(String),
    Thread { thread: ThreadRef, prompt: Option<String> },
    Other,
}

#[derive(Debug, PartialEq)]
enum Refused {
    TooLong,
    OnlyHidden,
}

impl Refused {
    fn reason(&self, app: &App) -> String {
        match self {
            Refused::TooLong => t(
                app,
                "This prompt is longer than {limit} characters, so T3 Code did not open it.",
                &[("limit", "8,000".into())],
            ),
            Refused::OnlyHidden => t(
                app,
                "This prompt had only hidden characters, so it may be malicious. T3 Code did not open it.",
                &[],
            ),
        }
    }
}

fn parse(link: &str) -> Option<Result<Link, Refused>> {
    let url = Url::parse(link).ok()?;
    if url.scheme() != "t3code" && !url.scheme().starts_with("t3code-") {
        return None;
    }
    let parameter = |name: &str| {
        url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
    };
    let path: Vec<&str> = url.path().split('/').filter(|part| !part.is_empty()).collect();
    Some(match (url.host_str(), path.as_slice()) {
        (Some("pair"), []) => {
            let link = parameter("pairingUrl").map(|link| link.trim().to_owned());
            Ok(link.filter(|link| !link.is_empty()).map_or(Link::Other, Link::Pair))
        }
        (Some("threads"), [environment, thread]) => {
            let thread = ThreadRef { environment: (*environment).into(), thread: (*thread).into() };
            let prompt = parameter("prompt").map(|raw| visible(&raw)).transpose();
            prompt.map(|prompt| Link::Thread { thread, prompt: prompt.flatten() })
        }
        _ => Ok(Link::Other),
    })
}

/// A prompt without the characters a person cannot see but a model reads.
fn visible(raw: &str) -> Result<Option<String>, Refused> {
    clean(raw).map(|(text, _)| (!text.is_empty()).then_some(text))
}

/// Whether every character of a text is one a person can see.
pub(crate) fn shows_as_written(text: &str) -> bool {
    clean(text).is_ok_and(|(_, hidden)| hidden == 0)
}

fn clean(raw: &str) -> Result<(String, usize), Refused> {
    if raw.encode_utf16().count() > MAX_PROMPT {
        return Err(Refused::TooLong);
    }
    let lines = raw.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let shown: Vec<char> = lines.chars().filter(|c| !is_hidden(*c)).collect();
    // A joiner is only honest between two parts of one emoji.
    let part = |at: Option<usize>| at.and_then(|at| shown.get(at)).is_some_and(|c| is_emoji(*c));
    let kept = |(at, c): (usize, &char)| {
        (*c != '\u{200D}' || (part(at.checked_sub(1)) && part(Some(at + 1)))).then_some(*c)
    };
    let text: String = shown.iter().enumerate().filter_map(kept).collect();
    let hidden = lines.chars().count() - text.chars().count();
    let text = text.trim();
    if text.is_empty() && hidden > 0 {
        return Err(Refused::OnlyHidden);
    }
    Ok((text.to_owned(), hidden))
}

/// The list in `packages/shared/src/promptLinks.ts`.
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\0'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{7F}'..='\u{9F}'
        | '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}' | '\u{200C}' | '\u{200E}' | '\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}'
        | '\u{FE00}'..='\u{FE0D}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
        | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

fn is_emoji(c: char) -> bool {
    matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{2190}'..='\u{2BFF}' | '\u{FE0F}')
}

/// Brings the app up with a thread open, in the thread's own window if it has one.
pub fn show_thread(app: &mut App, tx: &mut Tx, thread: ThreadRef) {
    let route = Route::Thread(thread);
    if let Some(window) = app.window_of(&route) {
        return tx.focus_window(&**window);
    }
    crate::raise(app);
    app.emit(tx, Navigate(route));
}

fn open(app: &mut App, link: &str, tx: &mut Tx) {
    let Some(found) = parse(link) else { return };
    crate::raise(app);
    match found {
        Ok(Link::Pair(url)) => {
            app.get_mut::<Links>().pairing = Some(url);
            app.emit(tx, Navigate(Route::Page("pair")));
        }
        Ok(Link::Thread { thread, prompt }) => {
            app.emit(tx, Navigate(Route::Thread(thread.clone())));
            if let Some(text) = prompt {
                app.emit(tx, InsertText { thread, text });
            }
        }
        Ok(Link::Other) => app.emit(tx, AppLink(link.to_owned())),
        Err(refused) => {
            let title = t(app, "Could not open the link", &[]);
            let reason = refused.reason(app);
            toast(app, tx, Toast::error(title).description(reason));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_their_target() {
        assert_eq!(
            parse("t3code://pair?pairingUrl=https%3A%2F%2Fbox.example%2Fpair%23token%3Dab"),
            Some(Ok(Link::Pair("https://box.example/pair#token=ab".into()))),
        );
        let thread = ThreadRef { environment: "env".into(), thread: "one".into() };
        assert_eq!(
            parse("t3code-dev://threads/env/one?prompt=fix+the%20build"),
            Some(Ok(Link::Thread { thread, prompt: Some("fix the build".into()) })),
        );
        assert_eq!(parse("t3code://new?prompt=hi"), Some(Ok(Link::Other)));
        assert_eq!(parse("t3codes://pair?pairingUrl=x"), None);
        assert_eq!(parse("https://example.com/pair?pairingUrl=x"), None);
    }

    #[test]
    fn a_prompt_loses_what_nobody_can_see() {
        assert_eq!(visible("ship\u{200B} it\u{E0041}"), Ok(Some("ship it".into())));
        assert_eq!(
            visible("\u{1F469}\u{200D}\u{1F4BB}"),
            Ok(Some("\u{1F469}\u{200D}\u{1F4BB}".into()))
        );
        assert_eq!(visible("a\u{200D}b"), Ok(Some("ab".into())));
        assert_eq!(visible("\u{E0041}\u{200B}"), Err(Refused::OnlyHidden));
        assert_eq!(visible(&"x".repeat(8_001)), Err(Refused::TooLong));
    }
}
