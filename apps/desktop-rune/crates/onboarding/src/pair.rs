//! Pairing with a server: from a link another app opened, which is confirmed first, or from an
//! address and a code typed here.

use rune::{Cx, El, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text};
use t3_backend::PairingTarget;
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, font, input, labelled, motion};

const PAGE: Route = Route::Page("pair");
const COLUMN: f32 = 440.0;

#[derive(Default)]
enum Stage {
    /// Waiting for an address and a code.
    #[default]
    Form,
    /// Any page can open a pairing link, so its host is shown before the code is spent.
    Confirm,
    Pairing,
    Paired,
    Failed,
}

#[derive(Default)]
pub struct Pair {
    stage: Stage,
    /// From a link. The form keeps its own fields.
    target: Option<PairingTarget>,
    problem: Option<String>,
    host: TextEdit,
    code: TextEdit,
    busy: bool,
    /// A link given to [`open`], until the page picks it up.
    next: Option<String>,
    /// The link on the page, and the last one that worked: its code is spent.
    link: Option<String>,
    spent: Option<String>,
    back: Option<Route>,
    /// Tells a late answer from the visit it belongs to.
    visit: u64,
}

/// Opens the pairing page for a link, which asks before it uses it.
pub fn open(app: &mut App, tx: &mut Tx, link: &str) {
    app.get_mut::<Pair>().next = Some(link.to_owned());
    app.emit(tx, Navigate(PAGE));
}

pub fn navigated(app: &mut App, tx: &mut Tx, to: &Route) {
    if *to != PAGE {
        app.get_mut::<Pair>().back = Some(to.clone());
        return;
    }
    let link = app.get_mut::<Pair>().next.take().or_else(|| t3_desktop::take_pairing_link(app));
    let read = link.as_deref().map(PairingTarget::from_link);
    let (target, problem) = match read {
        None => (None, None),
        Some(Ok(target)) => (Some(target), None),
        Some(Err(message)) => (None, Some(message.show(app))),
    };
    let pair = app.get_mut::<Pair>();
    let spent = link.is_some() && link == pair.spent;
    let stage = match (&target, &problem) {
        _ if spent => Stage::Paired,
        (Some(_), _) => Stage::Confirm,
        (None, Some(_)) => Stage::Failed,
        (None, None) => Stage::Form,
    };
    *pair = Pair {
        stage,
        target,
        problem,
        link,
        spent: pair.spent.take(),
        back: pair.back.take(),
        visit: pair.visit + 1,
        ..Pair::default()
    };
    if matches!(app.get::<Pair>().stage, Stage::Form) {
        tx.focus_when_shown("pair-host", false);
    }
    tx.animated();
}

fn leave(app: &mut App, tx: &mut Tx) {
    let back = app.get_mut::<Pair>().back.take().unwrap_or(Route::Home);
    app.emit(tx, Navigate(back));
}

/// Spends the link's code.
fn accept(app: &mut App, tx: &mut Tx) {
    let pair = app.get_mut::<Pair>();
    let Some(target) = pair.target.clone() else { return };
    pair.stage = Stage::Pairing;
    let visit = pair.visit;
    tx.animated();
    t3_backend::pair(app, target, move |app, tx, result| {
        let words = result.as_ref().err().map(|failure| failure.message.show(app));
        let problem = words.map(|words| {
            let again = "{error} If the backend accepted this one-time token, request a new pairing link before retrying.";
            t(app, again, &[("error", words.replace('\n', " ").as_str().into())])
        });
        let pair = app.get_mut::<Pair>();
        if pair.visit != visit {
            return;
        }
        if problem.is_none() {
            pair.spent.clone_from(&pair.link);
        }
        pair.stage = if problem.is_none() { Stage::Paired } else { Stage::Failed };
        pair.problem = problem;
        tx.animated();
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let pair = app.get_mut::<Pair>();
    if pair.busy || pair.host.text.trim().is_empty() {
        return;
    }
    tx.animated();
    let (host, code) = (pair.host.text.trim().to_owned(), pair.code.text.clone());
    // A whole pairing link in the host field brings its own code.
    let pasted = PairingTarget::from_link(&host).ok().filter(|_| code.trim().is_empty());
    let target = match pasted.map_or_else(|| PairingTarget::from_host(&host, &code), Ok) {
        Ok(target) => target,
        Err(message) => {
            app.get_mut::<Pair>().problem = Some(message.show(app));
            return;
        }
    };
    let pair = app.get_mut::<Pair>();
    (pair.busy, pair.problem) = (true, None);
    let visit = pair.visit;
    t3_backend::pair(app, target, move |app, tx, result| {
        let problem = result.err().map(|failure| failure.message.show(app));
        let pair = app.get_mut::<Pair>();
        if pair.visit != visit {
            return;
        }
        pair.busy = false;
        if problem.is_none() {
            pair.stage = Stage::Paired;
        }
        pair.problem = problem;
        tx.animated();
    });
}

/// The next stage comes in from the right and the last one leaves to the left.
fn onward() -> Transition {
    Transition::asymmetric(
        Transition::opacity().combined(Transition::offset(16.0, 0.0)),
        Transition::opacity().combined(Transition::offset(-16.0, 0.0)),
    )
    .springs(motion::PANEL)
}

pub fn page(app: &App, _: &mut Cx<App>) -> El {
    let c = &app.colors;
    let pair = app.get::<Pair>();
    let (key, stage) = match pair.stage {
        Stage::Form => ("form", form(app, pair)),
        // One card, so only its words and buttons change while it works.
        Stage::Confirm | Stage::Pairing => ("link", ask(app, pair)),
        Stage::Paired => ("paired", paired(app)),
        Stage::Failed => ("failed", failed(app, pair)),
    };
    let column = col().w_full().max_w(COLUMN + 32.0).px(16.0).py(48.0).child(
        el().w_full()
            .radius(16.0)
            .fill(c.composer)
            .border(1.0, c.composer_border)
            .clip_rounded(16.0)
            .animate_layout()
            .child(stage.key(key).padding(24.0).transition(onward())),
    );
    col()
        .key("pair")
        .w_full()
        .h_full()
        .fill(c.canvas)
        .scroll(ScrollSpec::default())
        .child(col().w_full().grow(1.0).center().child(column))
}

fn title(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::TITLE).color(app.colors.text).wrap().role("heading")
}

fn line(app: &App, words: String) -> El {
    text(words).font(font::BODY).color(app.colors.text_muted).wrap().mt(8.0)
}

fn button(app: &App, key: &str, label: &str) -> Button {
    Button::new(t(app, label, &[]))
        .key(key.to_owned())
        .size(ButtonSize::Md)
        .kind(ButtonKind::Secondary)
}

fn buttons() -> El {
    row().w_full().mt(24.0).gap(8.0).flex_wrap().justify_end()
}

/// The scheme stays visible, so a plain HTTP server is not mistaken for HTTPS.
fn host(app: &App, target: &PairingTarget) -> El {
    let c = &app.colors;
    row()
        .w_full()
        .mt(20.0)
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .fill(c.text.alpha(0.05))
        .child(text(t(app, "Host", &[])).font(font::SMALL).color(c.text_muted))
        .child(
            text(target.http_base.trim_end_matches('/').to_owned())
                .font(font::MONO)
                .color(c.text)
                .wrap()
                .shrink()
                .selectable(true),
        )
}

fn ask(app: &App, pair: &Pair) -> El {
    let busy = matches!(pair.stage, Stage::Pairing);
    let words = if busy { "Pairing..." } else { "Add backend" };
    let add = button(app, "pair-add", words).primary().busy(busy).on_press(accept).build(app);
    let cancel = (!busy).then(|| button(app, "pair-cancel", "Cancel").on_press(leave).build(app));
    col()
        .w_full()
        .child(title(app, if busy { "Pairing backend" } else { "Add this backend?" }))
        .children(pair.target.as_ref().map(|target| host(app, target)))
        .child(buttons().children(cancel).child(add))
}

fn paired(app: &App) -> El {
    let words = t(app, "The environment is saved and will reconnect on app startup.", &[]);
    let done = button(app, "pair-done", "Open app").primary().on_press(leave).build(app);
    col()
        .w_full()
        .child(title(app, "Backend added"))
        .child(line(app, words))
        .child(buttons().child(done))
}

fn failed(app: &App, pair: &Pair) -> El {
    let again = pair
        .target
        .is_some()
        .then(|| button(app, "pair-again", "Try again").primary().on_press(accept).build(app));
    let close = button(app, "pair-cancel", "Cancel").on_press(leave).build(app);
    col()
        .w_full()
        .child(title(app, "Could not add backend"))
        .children(pair.problem.clone().map(|words| line(app, words).selectable(true)))
        .children(pair.target.as_ref().map(|target| host(app, target)))
        .child(buttons().child(close).children(again))
}

fn form(app: &App, pair: &Pair) -> El {
    let c = &app.colors;
    let field = |key: &str,
                 label: &str,
                 hint: String,
                 value: &TextEdit,
                 at: fn(&mut App) -> &mut TextEdit| {
        let label = t(app, label, &[]);
        let edit = input(value, label.clone(), FieldSize::Md)
            .placeholder(hint)
            .disabled(pair.busy)
            .on_edit(at)
            .on_submit(submit)
            .build(&app.kit)
            .key(key.to_owned())
            .w_full();
        labelled(app, label, edit, None)
    };
    let host = field("pair-host", "Host", "backend.example.com".to_owned(), &pair.host, |app| {
        &mut app.get_mut::<Pair>().host
    });
    let code = field("pair-code", "Pairing code", t(app, "PAIRCODE", &[]), &pair.code, |app| {
        &mut app.get_mut::<Pair>().code
    });
    let hint = t(app, "Paste a full pairing URL here to fill both fields automatically.", &[]);
    let problem = pair.problem.as_ref().map(|words| {
        text(words.clone())
            .key("problem")
            .font(font::SMALL)
            .color(c.error)
            .wrap()
            .mt(12.0)
            .role("alert")
            .transition(motion::rise())
    });
    let words = if pair.busy { "Adding…" } else { "Add environment" };
    let add = button(app, "pair-submit", words)
        .primary()
        .busy(pair.busy)
        .disabled(pair.host.text.trim().is_empty())
        .on_press(submit)
        .build(app);
    let cancel = button(app, "pair-cancel", "Cancel").on_press(leave).build(app);
    col()
        .w_full()
        .child(title(app, "Add Environment"))
        .child(col().w_full().mt(24.0).gap(12.0).child(host).child(code))
        .child(text(hint).font(font::SMALL).color(c.text_muted).wrap().mt(8.0))
        .children(problem)
        .child(buttons().child(cancel).child(add))
}
