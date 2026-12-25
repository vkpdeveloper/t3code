//! Machines that ask to join the account. The person compares a code before letting one in.

use std::sync::Arc;
use std::time::Duration;

use rune::{El, TextStyle, Tx, col, row, text};
use t3_core::App;
use t3_prefs::client::settings;
use t3_prefs::{now_ms, parse_time, t, tr};
use t3_ui::{
    Button, ButtonSize, Dialog, Toast, Tone, after, close, dismiss_toast, font, notice,
    settings_card, settings_label, toast,
};

use crate::account::{AccountChanged, Query, account, work};
use crate::dpop::{host_code, key_matches};
use crate::environments::failed;
use crate::relay::{Client, HostRequest};

const CODE: TextStyle = TextStyle::new(20.0, 600.0).lh(27.0).mono();
const REVIEW: &str = "cloud-host-review";
const NOTICE: &str = "cloud-host-request";
const SLOW: Duration = Duration::from_secs(60);
const FAST: Duration = Duration::from_secs(10);
/// A machine that was let in needs about this long to finish joining.
const JOINING_MS: i64 = 3 * 60 * 1000;

#[derive(Default)]
pub(crate) struct Hosts {
    pub requests: Query<Vec<HostRequest>>,
    /// The newest request a toast has offered, by when it was made.
    offered: i64,
    reviewing: Option<HostRequest>,
    /// The request being answered, and whether that is a yes.
    answering: Option<(String, bool)>,
    approved: Option<(String, i64)>,
    /// Names the running timer, so only one is ever going.
    timer: u64,
    pub page_open: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Hosts::default());
    app.on::<AccountChanged>(|app, tx, _| {
        let timer = state(app).timer + 1;
        *state(app) = Hosts { timer, ..Hosts::default() };
        dismiss_toast(app, tx, NOTICE);
        close(app, tx, REVIEW);
        if account(app).is_some() {
            poll(app);
        }
    });
}

fn state(app: &mut App) -> &mut Hosts {
    app.get_mut::<Hosts>()
}

/// Whether a request still waits for an answer.
fn is_open(request: &HostRequest, approved: Option<&str>, now: i64) -> bool {
    request.status == "pending"
        && approved != Some(request.request_id.as_str())
        && parse_time(&request.expires_at).is_none_or(|at| at > now)
}

/// Asks now, then again after a while for as long as the person is signed in.
fn poll(app: &mut App) {
    if account(app).is_some() && (settings(app).host_request_notifications_enabled || watched(app))
    {
        load(app);
    }
    let every = if watched(app) { FAST } else { SLOW };
    let state = state(app);
    state.timer += 1;
    let timer = state.timer;
    after(app, every, move |app, _| {
        if state_timer(app) == timer {
            poll(app);
        }
    });
}

fn state_timer(app: &App) -> u64 {
    app.get::<Hosts>().timer
}

/// Whether someone is looking at the requests or waits for a machine to finish joining.
fn watched(app: &App) -> bool {
    let hosts = app.get::<Hosts>();
    let joining = hosts.approved.as_ref().is_some_and(|(_, at)| now_ms() - at < JOINING_MS);
    hosts.page_open || hosts.reviewing.is_some() || joining
}

/// Restarts the timer at the pace the screen now needs.
pub(crate) fn watch(app: &mut App, page_open: bool) {
    if std::mem::replace(&mut state(app).page_open, page_open) != page_open && page_open {
        poll(app);
    }
}

fn load(app: &mut App) {
    if state(app).requests.start() {
        work(
            app,
            |client| client.host_requests(),
            |app, tx, result| {
                state(app).requests.finish(result);
                compare(app, tx);
                offer(app, tx);
                tx.animated();
            },
        );
    }
}

/// Closes the review when what it shows is no longer what would be approved.
fn compare(app: &mut App, tx: &mut Tx) {
    let hosts = app.get::<Hosts>();
    let (Some(seen), Some(now)) = (&hosts.reviewing, &hosts.requests.data) else { return };
    let same = now.iter().any(|request| {
        request.request_id == seen.request_id
            && request.host_key_thumbprint == seen.host_key_thumbprint
            && request.environment_public_key == seen.environment_public_key
            && is_open(request, None, now_ms())
    });
    if !same && hosts.answering.is_none() {
        end_review(app, tx);
    }
}

fn end_review(app: &mut App, tx: &mut Tx) {
    state(app).reviewing = None;
    close(app, tx, REVIEW);
}

/// Offers the newest request once.
fn offer(app: &mut App, tx: &mut Tx) {
    if !settings(app).host_request_notifications_enabled {
        return;
    }
    let hosts = app.get::<Hosts>();
    let approved = hosts.approved.as_ref().map(|(id, _)| id.as_str());
    let made = |request: &&HostRequest| parse_time(&request.created_at).unwrap_or_default();
    let open = hosts.requests.data.iter().flatten().filter(|it| is_open(it, approved, now_ms()));
    let Some(newest) = open.max_by_key(made).cloned() else {
        dismiss_toast(app, tx, NOTICE);
        return;
    };
    if made(&&newest) <= hosts.offered || hosts.reviewing.is_some() || hosts.page_open {
        return;
    }
    state(app).offered = made(&&newest);
    let name = t!(app, "Reported name · {hostName}", hostName = &newest.reported.host_name);
    let message = Toast::info(t!(app, "Add machine to T3 Connect?"))
        .key(NOTICE)
        .description(name)
        .persistent()
        .action(t!(app, "Review"), move |app, tx| {
            dismiss_toast(app, tx, NOTICE);
            state(app).reviewing = Some(newest.clone());
            t3_ui::open(app, tx, REVIEW);
            poll(app);
        });
    toast(app, tx, message);
}

fn answer(app: &mut App, request: &HostRequest, approve: bool) {
    let id = request.request_id.clone();
    if state(app).answering.is_some() {
        return;
    }
    state(app).answering = Some((id.clone(), approve));
    let (asked, thumbprint) = (id.clone(), request.host_key_thumbprint.clone());
    let send = move |client: &Arc<Client>| {
        if approve { client.approve_host(&asked, &thumbprint) } else { client.reject_host(&asked) }
    };
    work(app, send, move |app, tx, result| {
        state(app).answering = None;
        match result {
            Ok(()) => {
                if approve {
                    state(app).approved = Some((id.clone(), now_ms()));
                } else if let Some(list) = &mut state(app).requests.data {
                    list.retain(|request| request.request_id != id);
                }
                end_review(app, tx);
            }
            Err(failure) => {
                let title = if approve {
                    t!(app, "Could not add machine")
                } else {
                    t!(app, "Could not reject machine")
                };
                failed(app, tx, title, &failure);
            }
        }
        poll(app);
        tx.animated();
    });
}

/// What the machine says about itself, where it was seen, and the code to compare.
fn details(app: &App, request: &HostRequest) -> El {
    let c = &app.colors;
    let reported = &request.reported;
    let platform = match reported.platform.as_str() {
        "darwin" => "macOS",
        "linux" => "Linux",
        "win32" | "windows" => "Windows",
        other => other,
    };
    let small = |line: String| text(line).font(font::SMALL).color(c.text_muted).wrap();
    let mut lines = vec![small(t!(
        app,
        "Reported: {platform} {arch}, T3 Code {version}",
        platform = platform,
        arch = &reported.arch,
        version = &reported.version
    ))];
    if let Some(seen) = &request.observed {
        let place = [&seen.city, &seen.country, &seen.as_organization];
        let place: Vec<&str> = place.into_iter().flatten().map(String::as_str).collect();
        if !place.is_empty() {
            lines.push(small(t!(app, "Seen from {observed}", observed = place.join(", "))));
        }
    }
    if let Some(at) = parse_time(&request.created_at) {
        let ago = tr(app).ago(at, now_ms());
        lines.push(small(t!(app, "Requested {ago}", ago = ago)));
    }
    let code = if is_genuine(request) {
        let code = host_code(&request.request_id, &request.host_key_thumbprint);
        col()
            .w_full()
            .gap(4.0)
            .child(text(code).font(CODE).color(c.text_strong).selectable(true))
            .child(small(t!(app, "Add it only if the machine shows this code.")))
    } else {
        notice(app, Tone::Error, t!(app, "This request's key does not match. Reject it."), None)
    };
    col().w_full().gap(10.0).child(col().w_full().gap(2.0).children(lines)).child(code)
}

fn is_genuine(request: &HostRequest) -> bool {
    key_matches(&request.environment_public_key, &request.host_key_thumbprint)
}

fn buttons(app: &App, request: &HostRequest) -> [Button; 2] {
    let answering = app.get::<Hosts>().answering.as_ref();
    let waiting = |yes| answering.is_some_and(|(id, it)| *id == request.request_id && *it == yes);
    let (no, yes) = (request.clone(), request.clone());
    let reject = Button::new(t!(app, "Reject"))
        .key(format!("reject-{}", request.request_id))
        .busy(waiting(false))
        .disabled(answering.is_some())
        .on_press(move |app, _| answer(app, &no, false));
    let add = Button::new(t!(app, "Add machine"))
        .key(format!("add-{}", request.request_id))
        .primary()
        .busy(waiting(true))
        .disabled(answering.is_some() || !is_genuine(request))
        .on_press(move |app, _| answer(app, &yes, true));
    [reject, add]
}

pub(crate) fn dialog(app: &App) {
    let Some(request) = &app.get::<Hosts>().reviewing else { return };
    let name = t!(app, "Reported name · {hostName}", hostName = &request.reported.host_name);
    Dialog::new(REVIEW, t!(app, "Add machine to T3 Connect?"))
        .description(name)
        .width(440.0)
        .on_close(|app, _| state(app).reviewing = None)
        .build(app, |dialog| {
            let [reject, add] = buttons(app, request);
            let later =
                Button::new(t!(app, "Not now")).key("review-later").ghost().on_press(end_review);
            dialog.child(details(app, request)).action(later).action(reject).action(add)
        });
}

/// The requests on the account page. `None` when nobody is asking.
pub(crate) fn section(app: &App) -> Option<El> {
    let requests = &app.get::<Hosts>().requests;
    let title = settings_label(app, t!(app, "Machines waiting to join")).px(16.0);
    let error = requests.error.as_ref().map(|failure| {
        let retry = Button::new(t!(app, "Retry"))
            .key("hosts-retry")
            .size(ButtonSize::Sm)
            .busy(requests.pending)
            .on_press(|app, _| load(app));
        notice(app, Tone::Error, failure.text(app), Some(retry))
    });
    let cards: Vec<El> =
        requests.data.iter().flatten().map(|request| request_card(app, request)).collect();
    if cards.is_empty() && error.is_none() {
        return None;
    }
    Some(col().key("hosts").w_full().gap(8.0).child(title).children(error).children(cards))
}

fn request_card(app: &App, request: &HostRequest) -> El {
    let c = &app.colors;
    let name = text(request.reported.host_name.clone())
        .font(font::BODY_MEDIUM)
        .color(c.text_strong)
        .wrap();
    let [reject, add] = buttons(app, request);
    let last = if request.status == "pending" {
        add.size(ButtonSize::Sm).build(app)
    } else {
        text(t!(app, "Waiting for the machine to connect")).font(font::SMALL).color(c.text_muted)
    };
    let footer = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(reject.size(ButtonSize::Sm).build(app))
        .child(last);
    settings_card(app)
        .key(format!("host-{}", request.request_id))
        .w_full()
        .padding(14.0)
        .gap(10.0)
        .child(name)
        .child(details(app, request))
        .child(footer)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_answered_or_expired_request_is_not_offered_again() {
        let mut request: HostRequest = serde_json::from_value(json!({
            "requestId": "hr_1",
            "status": "pending",
            "environmentPublicKey": "",
            "hostKeyThumbprint": "k",
            "reported": { "hostName": "h", "platform": "linux", "arch": "x64", "version": "1" },
            "observed": null,
            "createdAt": "2026-01-01T00:00:00.000Z",
            "expiresAt": "2026-01-01T00:10:00.000Z",
        }))
        .unwrap();
        let end = parse_time(&request.expires_at).unwrap();
        assert!(is_open(&request, None, end - 1));
        assert!(!is_open(&request, None, end));
        assert!(!is_open(&request, Some("hr_1"), end - 1));
        request.status = "approved".into();
        assert!(!is_open(&request, None, end - 1));
    }
}
