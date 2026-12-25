//! "Settled 2, Undo" in the footer, for a few seconds after a thread leaves the list.

use std::rc::Rc;
use std::time::Duration;

use rune::{El, LiveRegion, Tx, row, text};
use t3_core::App;
use t3_prefs::{keys, t};
use t3_ui::{Icon, after, font, icon};

const SHOWN_FOR: Duration = Duration::from_secs(5);
const LINE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoAction {
    Settled,
    Snoozed,
    Unpinned,
    Archived,
    Discarded,
}

type Revert = Rc<dyn Fn(&mut App, &mut Tx)>;

#[derive(Default)]
struct Undo {
    shown: Option<Notice>,
    turn: u64,
}

struct Notice {
    action: UndoAction,
    reverts: Vec<Revert>,
}

pub fn register(app: &mut App) {
    app.insert(Undo::default());
    app.command("thread.undo", undo);
}

/// Says what just happened to one thread and offers to take it back. The same action again within
/// a few seconds joins it, and one undo then reverts them all.
pub fn show_undo(
    app: &mut App,
    tx: &mut Tx,
    action: UndoAction,
    revert: impl Fn(&mut App, &mut Tx) + 'static,
) {
    let state = app.get_mut::<Undo>();
    let revert: Revert = Rc::new(revert);
    match &mut state.shown {
        Some(notice) if notice.action == action => notice.reverts.push(revert),
        shown => *shown = Some(Notice { action, reverts: vec![revert] }),
    }
    state.turn += 1;
    let turn = state.turn;
    tx.animated();
    after(app, SHOWN_FOR, move |app, tx| {
        let state = app.get_mut::<Undo>();
        if state.turn == turn {
            state.shown = None;
            tx.animated();
        }
    });
}

/// Takes back what the notice names. Does nothing once it is gone.
pub fn undo(app: &mut App, tx: &mut Tx) {
    let Some(notice) = app.get_mut::<Undo>().shown.take() else { return };
    for revert in notice.reverts.iter().rev() {
        revert(app, tx);
    }
    tx.animated();
}

pub fn view(app: &App) -> Option<El> {
    let notice = app.get::<Undo>().shown.as_ref()?;
    let source = match notice.action {
        UndoAction::Settled => "{count, plural, =1 {Settled,} other {Settled {count},}}",
        UndoAction::Snoozed => "{count, plural, =1 {Snoozed,} other {Snoozed {count},}}",
        UndoAction::Unpinned => "{count, plural, =1 {Unpinned,} other {Unpinned {count},}}",
        UndoAction::Archived => "{count, plural, =1 {Archived,} other {Archived {count},}}",
        UndoAction::Discarded => "{count, plural, =1 {Discarded,} other {Discarded {count},}}",
    };
    let words = t(app, source, &[("count", (notice.reverts.len() as i64).into())]);
    let label = match keys::label(app, "thread.undo") {
        Some(shortcut) => t(app, "{shortcut} to undo", &[("shortcut", shortcut.into())]),
        None => t(app, "Undo", &[]),
    };
    let c = &app.colors;
    // Lines too narrow for the words wrap, and only one of the two is in sight: the button without
    // its summary, then the icon without its label. The icon takes no room beside the label.
    let button = row()
        .key("sidebar-undo-button")
        .shrink()
        .min_w(0.0)
        .h(LINE)
        .flex_wrap()
        .justify_end()
        .clip_rounded(3.0)
        .radius(3.0)
        .hover_group()
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(undo)
        .child(
            row()
                .size(16.0, LINE)
                .ml(-16.0)
                .center()
                .child(icon(Icon::Undo2, 14.0).color(c.text_muted).group_color(c.text)),
        )
        .child(row().h(LINE).center_y().child(
            text(label).font(font::TINY_MEDIUM).color(c.text_muted).group_color(c.text).nowrap(),
        ));
    let summary = text(words).font(font::TINY).color(c.text_muted).nowrap();
    let lines = row()
        .w_full()
        .flex_wrap()
        .justify_end()
        .child(row().h(LINE).pr(4.0).center_y().child(summary))
        .child(button);
    Some(
        row()
            .key("sidebar-undo")
            .grow(1.0)
            .w(0.0)
            .h(LINE)
            .items_end()
            .pr(6.0)
            .clip_y()
            .live_region(LiveRegion::Polite)
            .transition(t3_ui::motion::swap())
            .child(lines),
    )
}
