//! What the panel says when there is no page to draw.

use rune::{Align, El, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Empty, Icon, font, icon};

use crate::sessions::{Download, Nav, Session};
use crate::state::{self, Listing, browser, browser_mut};
use crate::stream::{Ended, HostSetup};
use crate::{address, chrome, history, live, surface, web_tabs};

const RECENT: usize = 8;

pub fn body(app: &App, thread: &ThreadRef) -> El {
    let Some(shown) = browser(app).threads.get(thread) else {
        return el();
    };
    if !state::supported(app, &thread.environment) {
        return unsupported(app, thread);
    }
    let own = web_tabs::usable(app, &thread.environment);
    match &shown.listing {
        // Its own tabs need nothing from the server.
        _ if own && shown.tabs.active().is_none_or(Session::is_own) => {}
        Listing::Unasked | Listing::Asked if shown.tabs.active().is_none() => {
            if !app.environments.contains_key(&thread.environment) {
                return centred(prose(app, t(app, "This environment is not connected.", &[])));
            }
            return centred(t3_ui::busy(app, t(app, "Loading…", &[])));
        }
        Listing::NotAllowed => {
            let why = "Pair this client again with preview access to control browser previews.";
            return centred(prose(app, t(app, why, &[])));
        }
        Listing::Failed(why) => {
            let owner = thread.clone();
            let title = t(app, "Unable to open browser", &[]);
            return t3_ui::error_state(app, title, why.clone(), move |app, _| {
                state::list(app, &owner);
            });
        }
        _ => {}
    }
    let Some(tab) = browser(app).tab() else {
        return start(app, thread);
    };
    if tab.is_own() {
        return match &tab.nav_status {
            Nav::LoadFailed { url, code, description, .. } => {
                unreachable(app, url, *code, description)
            }
            _ => web_tabs::view(app, tab),
        };
    }
    if !tab.on_server() {
        return centred(prose(app, t(app, "This tab is open in the T3 Code desktop app.", &[])));
    }
    let Some(live) = browser(app).live.as_ref().filter(|live| live.tab == tab.tab_id) else {
        return el();
    };
    if let Some(why) = &live.ended {
        return ended(app, why);
    }
    match &tab.nav_status {
        Nav::Idle => start(app, thread),
        Nav::LoadFailed { url, download: Some(download), .. } => not_shown(app, url, download),
        Nav::LoadFailed { url, code, description, .. } => unreachable(app, url, *code, description),
        _ => surface::view(app, live, tab),
    }
}

fn centred(content: El) -> El {
    col().w_full().grow(1.0).min_h(0.0).padding(24.0).center().child(content)
}

fn prose(app: &App, words: String) -> El {
    text(words)
        .font(font::BODY)
        .color(app.colors.text_muted)
        .wrap()
        .max_w(440.0)
        .align(Align::Center)
}

fn unsupported(app: &App, thread: &ThreadRef) -> El {
    let why = "This server cannot show pages here. Addresses open in your system browser.";
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(
            row().w_full().px(20.0).pt(24.0).justify_center().child(prose(app, t(app, why, &[]))),
        )
        .child(lists(app, thread))
}

fn start(app: &App, thread: &ThreadRef) -> El {
    if browser(app).servers.is_empty() && history::list(app, thread).is_empty() {
        let hint = "Type a URL above, or run a dev script. Local servers this thread starts will \
                    show up here automatically.";
        let empty = Empty::new(t(app, "No preview yet", &[])).description(t(app, hint, &[]));
        return centred(empty.icon(Icon::Globe).build(app));
    }
    col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(lists(app, thread))
}

fn lists(app: &App, thread: &ThreadRef) -> El {
    let visits = history::list(app, thread);
    let now = now_ms();
    let recent = visits.iter().take(RECENT).map(|visit| {
        let host = address::host(&visit.url);
        let ago = tr(app).ago(visit.last_visited_at, now);
        let (title, detail) = match &visit.title {
            Some(title) => (title.clone(), format!("{host} · {ago}")),
            None => (host, ago),
        };
        let label = t3_prefs::t!(app, "Remove {url} from history", url = visit.url.clone());
        let (owner, url) = (thread.clone(), visit.url.clone());
        let remove = Button::icon(Icon::X, label)
            .key("remove")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(move |app, _| history::remove(app, &owner, &url))
            .build(app)
            .group_opacity(0.0, 1.0);
        entry(app, "recent", Icon::History, title, detail, &visit.url).child(remove)
    });
    let servers = browser(app).servers.iter().map(|server| {
        let name = server.process_name.clone().unwrap_or_else(|| t(app, "Listening", &[]));
        let place = format!("{}:{}", server.host, server.port);
        entry(app, "server", Icon::RadioTower, name, place, &server.url)
    });
    let groups = [
        group(app, "Recently used", recent.collect()),
        group(app, "Local servers", servers.collect()),
    ];
    row()
        .w_full()
        .px(20.0)
        .py(32.0)
        .justify_center()
        .child(col().w_full().max_w(576.0).gap(24.0).children(groups.into_iter().flatten()))
}

fn group(app: &App, label: &str, rows: Vec<El>) -> Option<El> {
    if rows.is_empty() {
        return None;
    }
    let heading = t3_ui::section_label(app, &t(app, label, &[]));
    Some(col().key(label.to_owned()).w_full().gap(4.0).child(heading).children(rows))
}

fn entry(app: &App, kind: &str, mark: Icon, title: String, detail: String, url: &str) -> El {
    let c = &app.colors;
    let target = url.to_owned();
    row()
        .key(format!("browser-{kind}-{url}"))
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .on_press(move |app: &mut App, tx: &mut Tx| state::go(app, tx, &target))
        .child(icon(mark, 16.0).color(c.text_muted))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(title).font(font::ROW_MEDIUM).color(c.text).truncate())
                .child(text(detail).font(font::SMALL).color(c.text_muted).truncate()),
        )
}

fn message(app: &App, title: String, why: String) -> El {
    let c = &app.colors;
    col()
        .w_full()
        .max_w(576.0)
        .gap(12.0)
        .child(text(title).font(font::TITLE).color(c.text).wrap())
        .child(text(why).font(font::BODY).color(c.text_muted).wrap())
}

fn place(content: El) -> El {
    let content = row().w_full().px(32.0).py(48.0).justify_center().child(content);
    col().w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(content)
}

fn friendly(description: &str) -> &str {
    match description.trim_start_matches("net::") {
        "ERR_NAME_NOT_RESOLVED" | "ERR_NAME_RESOLUTION_FAILED" => "DNS address could not be found",
        "ERR_CONNECTION_REFUSED" => "Connection refused",
        "ERR_SOCKS_CONNECTION_FAILED" => "Could not reach this port on the environment",
        "ERR_CONNECTION_RESET" => "Connection was reset",
        "ERR_CONNECTION_CLOSED" => "Connection was closed",
        "ERR_CONNECTION_TIMED_OUT" | "ERR_TIMED_OUT" => "Connection timed out",
        "ERR_INTERNET_DISCONNECTED" => "No internet connection",
        "ERR_CERT_AUTHORITY_INVALID" => "Certificate authority is not trusted",
        "ERR_CERT_COMMON_NAME_INVALID" => "Certificate hostname mismatch",
        "ERR_CERT_DATE_INVALID" => "Certificate is expired or not yet valid",
        "ERR_TOO_MANY_REDIRECTS" => "Too many redirects",
        "" => "Network error",
        other => other,
    }
}

fn unreachable(app: &App, url: &str, code: i64, description: &str) -> El {
    let c = &app.colors;
    let why = format!("{}: {}.", address::host(url), t(app, friendly(description), &[]));
    let open = browser(app).error_details;
    let reload = Button::new(t(app, "Reload", &[]))
        .key("browser-error-reload")
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Compact)
        .disabled(browser(app).driven().is_none())
        .on_press(|app, _| chrome::reload(app, false))
        .build(app);
    let details = Button::new(t(app, if open { "Hide details" } else { "Details" }, &[]))
        .key("browser-error-details")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Compact)
        .expanded(open)
        .on_press(|app, _| {
            let open = &mut browser_mut(app).error_details;
            *open = !*open;
        })
        .build(app);
    let mut content = message(app, t(app, "This site can't be reached", &[]), why);
    if open {
        let line = |words: String| text(words).font(font::ROW).color(c.text_muted).wrap();
        let tips = [
            "Checking your connection",
            "Confirming the dev server is running",
            "Checking the proxy and the firewall",
        ];
        let label =
            if description.is_empty() { format!("ERR_{code}") } else { description.to_uppercase() };
        // The web view says why in a sentence, which is above already.
        let label = (!description.contains(' '))
            .then(|| text(label).font(font::MONO).color(c.text_faint).wrap());
        content = content
            .child(line(t(app, "Try:", &[])))
            .children(tips.map(|tip| line(format!("•  {}", t(app, tip, &[])))))
            .children(label);
    }
    place(content.child(row().gap(8.0).child(reload).child(details)))
}

fn not_shown(app: &App, url: &str, download: &Download) -> El {
    let why = t3_prefs::t!(
        app,
        "{fileName} from {host} was downloaded instead.",
        fileName = download.file_name.clone(),
        host = address::host(url)
    );
    let outside = url.to_owned();
    let open = Button::new(t(app, "Open in browser", &[]))
        .key("browser-file-open")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Compact)
        .on_press(move |app, tx| t3_ui::open_link(app, tx, &outside))
        .build(app);
    let save = download.id.clone().map(|id| {
        let name = download.file_name.clone();
        Button::new(t(app, "Download", &[]))
            .key("browser-file-save")
            .kind(ButtonKind::Primary)
            .size(ButtonSize::Compact)
            .on_press(move |app, tx| live::save_download(app, tx, id.clone(), &name))
            .build(app)
    });
    let content = message(app, t(app, "This file can't be shown here", &[]), why);
    place(content.child(row().gap(8.0).child(open).children(save)))
}

fn ended(app: &App, why: &Ended) -> El {
    let again = |label: &str| {
        Button::new(t(app, label, &[]))
            .key("browser-again")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .on_press(live::reopen)
            .build(app)
    };
    let (words, command, label) = match why {
        Ended::Gone => return el(),
        Ended::HostSetup(HostSetup { need, command }) => {
            let words = if need == "libraries" {
                "This server's host is missing libraries its browser needs. Run this once on the \
                 host, then try again:"
            } else {
                "This server's host blocks the sandbox its browser runs in. Run this once on the \
                 host, then try again:"
            };
            (t(app, words, &[]), Some(command.clone()), "Try again")
        }
        Ended::Unavailable(reason) => (reason.clone(), None, "Try again"),
        Ended::Refused => (t(app, "Browser connection was refused.", &[]), None, "Reconnect"),
    };
    let c = &app.colors;
    let command = command.map(|command| {
        let copied = command.clone();
        let copy = t(app, "Copy", &[]);
        row()
            .max_w(440.0)
            .pl(12.0)
            .pr(4.0)
            .py(4.0)
            .gap(8.0)
            .items_center()
            .radius(8.0)
            .fill(c.code_background)
            .border(1.0, c.code_border)
            .child(text(command).font(font::MONO).color(c.text).wrap().shrink().selectable(true))
            .child(t3_ui::copy_button(app, "browser-setup", &copy, ButtonSize::Xs, move |_| {
                copied.clone()
            }))
    });
    // The page may still be fine in the browser on this computer.
    let outside = browser(app).tab().and_then(Session::url).map(|url| {
        let url = url.to_owned();
        Button::new(t(app, "Open in browser", &[]))
            .key("browser-ended-open")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .on_press(move |app, tx| t3_ui::open_link(app, tx, &url))
            .build(app)
    });
    let actions = row().gap(8.0).child(again(label)).children(outside);
    let content = col().gap(12.0).items_center().child(prose(app, words)).children(command);
    centred(content.child(actions))
}

/// Who controls the page, above it.
pub fn control_bar(app: &App) -> Option<El> {
    use crate::stream::Controller;
    let live = browser(app).live.as_ref().filter(|live| live.ended.is_none())?;
    let tab: &Session = browser(app).tab()?;
    if tab.nav_status == Nav::Idle {
        return None;
    }
    let c = &app.colors;
    let control = &live.control;
    let status = match control.controller {
        _ if !live.settled => t(app, "Connecting...", &[]),
        _ if !control.can_operate => t(app, "Read-only", &[]),
        Controller::You => t(app, "You have control", &[]),
        Controller::Agent => t(app, "Agent has control", &[]),
        Controller::AnotherViewer => t(app, "Another viewer has control", &[]),
        Controller::Unclaimed => {
            t3_prefs::t_in(app, "preview stream status, viewing without control", "Watching", &[])
        }
    };
    let yours = control.is_yours();
    let (label, kind) =
        if yours { ("Release control", "releaseControl") } else { ("Take control", "takeControl") };
    let button = (live.settled && control.can_operate).then(|| {
        Button::new(t(app, label, &[]))
            .key("browser-control")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(control.controller == Controller::AnotherViewer)
            .on_press(move |app, _| live::send(app, serde_json::json!({ "type": kind })))
            .build(app)
    });
    Some(
        row()
            .key("browser-control-bar")
            .w_full()
            .h(34.0)
            .px(12.0)
            .gap(8.0)
            .items_center()
            .justify_between()
            .child(text(status).font(font::SMALL).color(c.text_muted).truncate().shrink())
            .children(button),
    )
}
