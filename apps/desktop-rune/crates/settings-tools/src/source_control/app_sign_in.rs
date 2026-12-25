//! Signing in to a code host through its app, by typing a code on the host's page.

use rune::{El, TextStyle, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{server, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, copy, copy_button, font, host_icon, icon, link,
    open_link, separator, status_dot,
};

use super::forges::SignInApp;
use super::logins::{Saved, is_token};
use super::{save, scan, state};
use crate::common::{hidden, muted, problem, string, t};

#[derive(Default)]
pub enum SignIn {
    #[default]
    Idle,
    Starting,
    /// The code to type on the host's page, until it is approved there.
    Waiting {
        code: String,
        page: String,
        expires_at: i64,
    },
    Failed(String),
}

/// The attempt `count` is still the one on screen.
fn is_current(app: &App, count: u64) -> bool {
    app.get::<super::SourceControl>().sign_in_count == count
}

fn begin(app: &mut App, tx: &mut Tx, environment: &str, kind: &'static str, host: &'static str) {
    let source_control = state(app);
    source_control.sign_in = SignIn::Starting;
    source_control.sign_in_count += 1;
    let count = source_control.sign_in_count;
    tx.animated();
    let input = json!({"provider": kind, "host": host});
    let environment = environment.to_owned();
    app.call(
        &environment.clone(),
        "sourceControl.signInStart",
        input.clone(),
        move |app, tx, answer| {
            if !is_current(app, count) {
                return;
            }
            tx.animated();
            let prompt = match answer {
                Ok(prompt) => prompt,
                Err(why) => return state(app).sign_in = SignIn::Failed(why.to_string()),
            };
            state(app).sign_in = SignIn::Waiting {
                code: string(&prompt, "userCode"),
                page: string(&prompt, "verificationUri"),
                expires_at: prompt["expiresAt"].as_i64().unwrap_or_default(),
            };
            app.call(&environment, "sourceControl.signInWait", input, move |app, tx, answer| {
                if !is_current(app, count) {
                    return;
                }
                tx.animated();
                match answer {
                    Ok(_) => {
                        state(app).sign_in = SignIn::Idle;
                        scan(app);
                    }
                    Err(why) => state(app).sign_in = SignIn::Failed(why.to_string()),
                }
            });
        },
    );
}

fn cancel(app: &mut App, tx: &mut Tx, environment: &str, kind: &str, host: &str) {
    let source_control = state(app);
    source_control.sign_in = SignIn::Idle;
    source_control.sign_in_count += 1;
    tx.animated();
    let input = json!({"provider": kind, "host": host});
    app.call(environment, "sourceControl.signInCancel", input, |_, _, _| {});
}

fn sign_out(app: &mut App, tx: &mut Tx, environment: &str, kind: &str, host: &str) {
    state(app).sign_in = SignIn::Idle;
    let saved = server::settings(app, environment).source_control_hosts.get(kind);
    // The whole map goes: the markers of the other hosts keep their sessions.
    let mut sign_ins = Saved::read(saved).sign_ins;
    sign_ins.insert(host.to_owned(), json!(""));
    let patch = json!({"sourceControlHosts": {kind: {"signIns": sign_ins}}});
    save(app, tx, environment, kind, patch, Vec::new(), |_, _, _| {});
}

const CODE: TextStyle = TextStyle::new(17.0, 500.0).lh(24.0).mono();

/// The code with a box per character, as the host prints it.
fn code_boxes(app: &App, code: &str) -> El {
    let c = &app.colors;
    let boxes = code.chars().map(|letter| {
        let glyph = text(letter.to_string()).font(CODE);
        if letter == '-' {
            return row().px(2.0).child(glyph.color(c.text_muted));
        }
        row()
            .size(28.0, 36.0)
            .items_center()
            .justify_center()
            .radius(6.0)
            .fill(c.canvas)
            .border(1.0, c.border)
            .child(glyph.color(c.text))
    });
    row().gap(4.0).items_center().role("group").label(code.to_owned()).children(boxes)
}

pub fn build(
    app: &App,
    environment: &str,
    kind: &'static str,
    target: &'static SignInApp,
    account: Option<String>,
) -> El {
    let c = &app.colors;
    let host = target.host;
    let saved = Saved::read(server::settings(app, environment).source_control_hosts.get(kind));
    let signed_in = saved.sign_ins.get(host).is_some_and(is_token);
    let overridden = saved.tokens.get(host).is_some_and(is_token);
    let sign_in = &app.get::<super::SourceControl>().sign_in;
    let owned = environment.to_owned();
    let (about, action, below) = match sign_in {
        _ if signed_in => {
            let about = match account.filter(|_| !overridden) {
                Some(account) => {
                    let shown =
                        hidden(app, "app-account", &account, "Show account", "Hide account");
                    let said = muted(app, t(app, "Signed in as", &[]));
                    row().gap(4.0).items_center().child(said).child(shown)
                }
                None if overridden => {
                    let line = "Signed in, but the token saved below is used while it can be read.";
                    muted(app, t(app, line, &[]))
                }
                None => muted(app, t(app, "Signed in", &[])),
            };
            let out = Button::new(t(app, "Sign out", &[]))
                .kind(ButtonKind::Outline)
                .on_press(move |app, tx| sign_out(app, tx, &owned, kind, host));
            let line = "Reaches repositories in accounts and organizations that installed the app.";
            let install = t(app, "Install on an organization", &[]);
            let foot = row()
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(12.0)
                .items_center()
                .flex_wrap()
                .child(muted(app, t(app, line, &[])))
                .child(link(app, &install, target.install_page))
                .child(link(app, &t(app, "Manage on GitHub", &[]), target.revoke_page));
            (about, out, Some(foot))
        }
        SignIn::Waiting { code, page, expires_at } => {
            let line = "Approve the app on GitHub to finish signing in.";
            let stop = Button::new(t(app, "Cancel", &[]))
                .kind(ButtonKind::Ghost)
                .on_press(move |app, tx| cancel(app, tx, &owned, kind, host));
            (muted(app, t(app, line, &[])), stop, Some(waiting(app, code, page, *expires_at)))
        }
        sign_in => {
            let line = "A far higher GitHub API rate limit than a personal token or gh login.";
            let failed = match sign_in {
                SignIn::Failed(why) => Some(why),
                _ => None,
            };
            let label = if failed.is_some() { "Try again" } else { "Sign in with GitHub" };
            let start = Button::new(t(app, label, &[]))
                .primary()
                .busy(matches!(sign_in, SignIn::Starting))
                .on_press(move |app, tx| begin(app, tx, &owned, kind, host));
            let below = failed.map(|why| row().w_full().px(12.0).py(8.0).child(problem(app, why)));
            (muted(app, t(app, line, &[])), start, below)
        }
    };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .gap(2.0)
        .child(text(target.name).font(font::BODY_MEDIUM).color(c.text))
        .child(about);
    let head = row()
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .child(host_icon(app, kind, 24.0))
        .child(words)
        .children(signed_in.then(|| icon(Icon::CircleCheck, 16.0).color(c.success)))
        .child(action.key("app-sign-in").size(ButtonSize::Xs).build(app));
    let edge = match sign_in {
        SignIn::Failed(_) if !signed_in => c.error.alpha(0.4),
        _ => c.border,
    };
    let below = below.map(|below| col().w_full().child(separator(app)).child(below));
    col().w_full().radius(10.0).border(1.0, edge).child(head).children(below)
}

fn waiting(app: &App, code: &str, page: &str, expires_at: i64) -> El {
    let (typed, opened, page) = (code.to_owned(), code.to_owned(), page.to_owned());
    let copy_code =
        copy_button(app, "copy-code", &t(app, "Copy code", &[]), ButtonSize::Xs, move |_| {
            typed.clone()
        });
    let go = Button::new(t(app, "Copy code & open GitHub", &[]))
        .key("open-host")
        .primary()
        .size(ButtonSize::Sm)
        .trail(Icon::ExternalLink)
        .on_press(move |app, tx| {
            copy(tx, opened.clone());
            open_link(app, tx, &page);
        })
        .build(app);
    let line = "Waiting for approval \u{b7} code expires at {time}";
    let line = t(app, line, &[("time", &tr(app).time(expires_at))]);
    let state = row()
        .gap(6.0)
        .items_center()
        .child(status_dot(app.colors.attention, 6.0))
        .child(muted(app, line));
    row()
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(16.0)
        .items_center()
        .flex_wrap()
        .child(row().gap(8.0).items_center().child(code_boxes(app, code)).child(copy_code))
        .child(col().gap(8.0).items_start().child(go).child(state))
}

/// What the scan said the server is signed in as.
pub fn account(provider: &Value) -> Option<String> {
    crate::common::optional(&provider["auth"]["account"])
}
