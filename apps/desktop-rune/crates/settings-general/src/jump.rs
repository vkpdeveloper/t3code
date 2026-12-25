//! Going to one setting: its page opens, its row scrolls to the middle and is marked for a moment.

use std::time::Duration;

use rune::{El, LiveRegion, Transition, Tx, el};
use t3_core::intent::Navigate;
use t3_core::{App, Route, motion};
use t3_ui::after;

use crate::index::{self, Entry};
use crate::{Settings, frame, scope};

const MARKED_FOR: Duration = Duration::from_millis(1800);
const RETRY: Duration = Duration::from_millis(120);
/// A page may still be loading what the row is made of.
const TRIES: u8 = 25;

#[derive(Clone, Copy)]
pub struct Jump {
    pub entry: &'static Entry,
    tries: u8,
}

#[derive(Clone, Copy)]
pub struct Mark {
    target: &'static str,
    run: u32,
}

/// Opens settings at the row of `id`, an id from the web app's `settingsSearch.ts`. False when
/// there is no such setting.
pub fn open_setting(app: &mut App, tx: &mut Tx, id: &str) -> bool {
    let Some(entry) = index::find(id) else { return false };
    app.get_mut::<Settings>().jump = Some(Jump { entry, tries: 0 });
    if app.route != Route::Settings(entry.section) {
        app.emit(tx, Navigate(Route::Settings(entry.section)));
    }
    land(app, tx);
    tx.animated();
    true
}

/// Whether search or a link is on its way to this row, so a closed group has to show it.
pub fn is_wanted(app: &App, id: &str) -> bool {
    let settings = app.get::<Settings>();
    let marked = settings.mark.is_some_and(|mark| mark.target == id);
    marked || settings.jump.is_some_and(|jump| jump.entry.target == id)
}

/// The setting being opened, when it cannot be changed for the chosen target.
pub fn held_back(app: &App) -> Option<&'static Entry> {
    let entry = app.get::<Settings>().jump?.entry;
    // These pages offer their own way to choose.
    if matches!(entry.section, "projects" | "scheduled-tasks") {
        return None;
    }
    let wanted = entry.scope()?;
    let kind = scope::scope(app).kind;
    let fits = wanted.allows(kind)
        // One server's page shows this window's own until another is chosen.
        || (wanted == index::Scope::Environment && kind == scope::Kind::All);
    (!fits).then_some(entry)
}

pub fn land(app: &mut App, tx: &mut Tx) {
    if app.get::<Settings>().jump.is_some() && held_back(app).is_none() {
        tx.after_presented(|app: &mut App, _, tx| reveal(app, tx));
    }
}

fn reveal(app: &mut App, tx: &mut Tx) {
    let Some(jump) = app.get::<Settings>().jump else { return };
    let target = jump.entry.target;
    let settings = app.get_mut::<Settings>();
    if settings.seen.take() != Some(target) {
        settings.jump = (jump.tries < TRIES).then_some(Jump { tries: jump.tries + 1, ..jump });
        after(app, RETRY, reveal);
        return;
    }
    settings.jump = None;
    settings.marks += 1;
    let run = settings.marks;
    settings.mark = Some(Mark { target, run });
    tx.scroll_center_in(frame::scroller_key(jump.entry.section), target);
    tx.announce(index::title(app, jump.entry.id), LiveRegion::Polite);
    tx.animated();
    after(app, MARKED_FOR, move |app, tx| {
        let settings = app.get_mut::<Settings>();
        if settings.mark.is_some_and(|mark| mark.run == run) {
            settings.mark = None;
            tx.animated();
        }
    });
}

/// Drawn over the page rather than by the row, so it works on rows from every crate.
pub fn mark(app: &App, content_key: &str) -> Option<El> {
    let settings = app.get::<Settings>();
    // Only a view can tell whether an element is on the page.
    let wanted = settings.jump.map(|jump| jump.entry.target);
    settings.seen.set(wanted.filter(|target| rune::memo::layout(target).is_some()));
    let mark = settings.mark?;
    let [left, top, ..] = rune::memo::layout(content_key)?;
    let [x, y, width, height] = rune::memo::layout(mark.target)?;
    let edge = 3.0;
    Some(
        el().key(format!("settings-mark-{}", mark.run))
            .absolute(x - left + edge, y - top + edge)
            .size(width - edge * 2.0, height - edge * 2.0)
            .radius(10.0)
            .fill(app.colors.focus.alpha(0.10))
            .border(1.0, app.colors.focus.alpha(0.6))
            .transition(Transition::opacity().springs(motion::PANEL))
            .a11y_hidden(),
    )
}
