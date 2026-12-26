//! The list above the composer.

use rune::{Cx, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use t3_core::motion::{CONTROL, rise};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{agent_icon, file_icon, folder_icon, font, icon, machine_icon};

use crate::items::{Item, Mark};
use crate::state::{Menu, Menus, accept_item, light};
use crate::trigger::Kind;

const ROW: f32 = 32.0;
const PADDING: f32 = 4.0;
/// The row at the end is cut in half, which says there is more.
const TALLEST: f32 = PADDING + 8.5 * ROW;
/// Enough rows to fill it.
pub const ROWS: usize = 9;
const RADIUS: f32 = 12.0;

fn list_key(menu: &Menu) -> String {
    format!("composer-suggestions-{}", menu.opened)
}

/// The suggestion list above the composer, empty when closed.
pub fn menu(app: &App, _cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let c = &app.colors;
    let Some(menu) = app.get::<Menus>().open(thread) else { return el() };
    if !menu.shown() {
        return el();
    }
    let height = (menu.room.max(menu.items.len()) as f32 * ROW + 2.0 * PADDING).min(TALLEST);
    let content = if menu.items.is_empty() { note(app, menu) } else { list(app, menu, thread) };
    col()
        .key("composer-menu")
        .w_full()
        .h(height.max(ROW + 2.0 * PADDING))
        .fill(c.overlay)
        .radius(RADIUS)
        .border(1.0, c.overlay_border)
        .clip_rounded(RADIUS)
        .preserve_focus_on_press(true)
        .transition(rise())
        // Typing lands at once, but the list it opens still rises.
        .enter_in_instant()
        .child(content)
}

fn note(app: &App, menu: &Menu) -> El {
    let words = text(menu.note.clone()).font(font::SMALL).color(app.colors.text_muted).truncate();
    row().key("note").w_full().h(ROW + 2.0 * PADDING).px(12.0).center_y().child(words.shrink())
}

fn list(app: &App, menu: &Menu, thread: &ThreadRef) -> El {
    let label = match menu.open.as_ref().map(|open| open.kind) {
        Some(Kind::PullRequest) => "Pull requests",
        Some(Kind::Command) => "Commands",
        Some(Kind::Skill) => "Skills",
        _ => "Files and folders",
    };
    let item = |app: &App, thread: &ThreadRef, index: usize| -> Option<(Item, bool)> {
        let menu = app.get::<Menus>().open(thread)?;
        Some((menu.items.get(index)?.clone(), menu.lit() == index))
    };
    let (keyed, drawn) = (thread.clone(), thread.clone());
    let rows = col()
        .key("rows")
        .w_full()
        .growth(GrowthSpec::default())
        .role("listbox")
        .label(t(app, label, &[]))
        .virtual_rows(
            menu.items.len(),
            ROW,
            move |app: &App, index| {
                let menu = app.get::<Menus>().open(&keyed);
                menu.and_then(|menu| menu.items.get(index)).map_or("", |item| &item.id).into()
            },
            move |app: &App, index| match item(app, &drawn, index) {
                Some((item, lit)) => suggestion(app, &drawn, item, lit),
                None => el(),
            },
        );
    col()
        .key(list_key(menu))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .py(PADDING)
        .scroll(ScrollSpec::default())
        .scroll_margin(PADDING)
        .child(
            el().key("inset")
                .w_full()
                .px(PADDING)
                .child(el().key("body").w_full().child(highlight(app, menu.lit())).child(rows)),
        )
}

/// One fill behind all rows rather than one in the lit row: rows out of sight are not built, and
/// it has to slide from those too.
fn highlight(app: &App, lit: usize) -> El {
    el().key("highlight")
        .absolute(0.0, 0.0)
        .w_full()
        .h(ROW)
        .radius(8.0)
        .fill(app.colors.accent_soft())
        .offset(0.0, lit as f32 * ROW)
        .offset_motion(CONTROL)
        .a11y_hidden()
}

fn suggestion(app: &App, thread: &ThreadRef, item: Item, lit: bool) -> El {
    let c = &app.colors;
    let (muted, name) = item.label.split_at(item.muted);
    let mut label = row().max_w_frac(0.45).shrink().center_y();
    if !muted.is_empty() {
        label = label.child(text(muted).font(font::SMALL_MEDIUM).color(c.text_muted));
    }
    let name = text(name).font(font::SMALL_MEDIUM).color(c.text).truncate().shrink();
    let label = label.child(name);
    let description = text(item.description.clone())
        .font(font::SMALL)
        .color(c.text_muted)
        .truncate()
        .grow(1.0)
        .w(0.0)
        .help_when_truncated(item.description.clone());
    let mut content =
        row().w_full().h_full().px(8.0).gap(8.0).center_y().children(mark(app, &item.mark));
    content = content.child(label).child(description);
    if let Some((mark, source)) = &item.source {
        content = content.child(
            row()
                .gap(4.0)
                .center_y()
                .child(icon(*mark, 12.0).color(c.text_faint))
                .child(text(source.clone()).font(font::TINY).color(c.text_muted)),
        );
    }
    let spoken = format!("{} {}", item.label, item.description);
    let (pointed, pressed) = (thread.clone(), thread.clone());
    let (over, id) = (item.id.clone(), item.id);
    el().w_full()
        .h(ROW)
        .role("option")
        .label(spoken.trim())
        .a11y_selected(lit)
        .child(content)
        // Moving, not hovering: rows that slide under a still pointer must not take the highlight.
        .on_pointer_move(move |app: &mut App, _| light(app, &pointed, &over))
        .on_press(move |app: &mut App, tx: &mut Tx| accept_item(app, tx, &pressed, &id))
        .focusable(false)
}

fn mark(app: &App, mark: &Mark) -> Option<El> {
    let muted = app.colors.text_muted;
    Some(match mark {
        Mark::None => return None,
        Mark::Icon(name) => icon(*name, 16.0).color(muted),
        Mark::File(path) => file_icon(path, 16.0),
        Mark::Folder => folder_icon(app, 16.0),
        Mark::Agent(driver) => agent_icon(app, driver, 16.0),
        Mark::Machine(kind) => machine_icon(app, kind, 16.0),
        Mark::PullRequest(state) => {
            let (name, color) = t3_ui::pull_request_mark(app, state);
            icon(name, 16.0).color(color)
        }
    })
}

/// Scrolls the lit row into view.
pub fn reveal(app: &App, tx: &mut Tx, thread: &ThreadRef) {
    if let Some(menu) = app.get::<Menus>().open(thread)
        && let Some(item) = menu.items.get(menu.lit())
    {
        tx.scroll_into_view_in(list_key(menu), item.id.clone());
    }
}
