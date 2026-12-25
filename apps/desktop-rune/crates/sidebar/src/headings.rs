//! The rows between threads: shelves, project folders, "show more" and the marks shown while
//! something is dragged.

use rune::{El, PointerPress, Tx, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_sidebar_chrome::group_icon;
use t3_store::{Store, ThreadStatus};
use t3_ui::{Button, ButtonSize, Icon, disclosure_chevron, font, icon, motion, status_dot};

use crate::list::{Folder, SETTLED_PAGE, Section, folder_key, shelf_key};
use crate::menus;
use crate::state::{self, Sidebar};

fn section_name(app: &App, section: Section) -> String {
    t_in(app, "sidebar section", section.name(), &[])
}

/// The key that takes keyboard focus on a shelf's or folder's heading.
pub fn focus_key(row_key: &str) -> String {
    format!("{row_key}-heading")
}

fn heading(app: &App, key: &str, label: String, open: bool) -> El {
    let c = &app.colors;
    let toggled = key.to_owned();
    row()
        .key(focus_key(key))
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_group()
        .hover_fill(c.row_hover)
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| state::toggle(app, tx, &toggled))
}

fn count(app: &App, count: usize) -> El {
    text(tr(app).count(count as i64))
        .font(font::TINY.features("'tnum' 1"))
        .color(app.colors.text_faint)
}

pub fn shelf(app: &App, section: Section, threads: usize, open: bool, target: bool) -> El {
    let c = &app.colors;
    let name = section_name(app, section);
    let ink = if target { c.link } else { c.text_muted };
    let words = text(name.clone()).font(font::SMALL_MEDIUM).color(ink).group_color(c.text);
    let line = heading(app, &shelf_key(section), name, open)
        .child(words)
        .child(el().grow(1.0))
        .child(count(app, threads))
        .child(disclosure_chevron(app, open, 12.0));
    el().w_full().pt(4.0).child(line)
}

/// The most pressing thing among threads a closed folder hides.
fn folder_dot(app: &App, folder: &Folder) -> Option<El> {
    let store = app.get::<Store>();
    let c = &app.colors;
    let rank = folder.members.iter().filter_map(|thread| {
        let status = store.status(thread);
        let unread = store.thread(thread).is_some_and(|it| it.is_unread());
        if status.needs_user() {
            Some(0)
        } else if status == ThreadStatus::Failed {
            Some(1)
        } else if store.thread(thread).is_some_and(|it| it.is_working()) {
            Some(2)
        } else {
            unread.then_some(3)
        }
    });
    let color = [c.attention, c.error, c.link, c.success][rank.min()?];
    Some(status_dot(color, 6.0))
}

pub fn folder(app: &App, folder: &Folder) -> El {
    let c = &app.colors;
    let scope = t3_sidebar_chrome::scope(app);
    let group = scope.groups.iter().find(|group| group.key == folder.key);
    let key = folder_key(&folder.key);
    let menu = folder.key.clone();
    let hidden = !folder.open && !folder.members.is_empty();
    let pin = folder.pinned.then(|| {
        icon(Icon::Pin, 12.0).color(c.text_faint).role("img").label(t(app, "Pinned", &[]))
    });
    let label = t(app, "New thread in {project}", &[("project", folder.label.as_str().into())]);
    let start = folder.key.clone();
    let new = Button::icon(Icon::SquarePen, label)
        .key(format!("{key}-new"))
        .size(ButtonSize::Xs)
        .ghost()
        .on_press(move |app, tx| new_thread(app, tx, &start))
        .build(app);
    let over = row().absolute(0.0, 0.0).w_full().h_full().pr(26.0).items_center().justify_end();
    let over = over.child(row().fill(c.row_hover).child(new));
    let line = heading(app, &key, folder.label.clone(), folder.open)
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            menus::open_folder(app, tx, &menu, [press.x, press.y]);
        })
        .children(group.map(|group| group_icon(app, group, 16.0)))
        .child(
            text(folder.label.clone())
                .font(font::ROW_MEDIUM)
                .color(c.text_strong)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(pin)
        .children(hidden.then(|| folder_dot(app, folder)).flatten())
        .children(hidden.then(|| count(app, folder.members.len()).group_opacity(1.0, 0.0)))
        .child(disclosure_chevron(app, folder.open, 12.0))
        .child(motion::reveal_on_hover(over, focus_key(&key)));
    el().w_full().pt(8.0).child(line)
}

/// Starts a thread in a folder's main checkout.
pub fn new_thread(app: &mut App, tx: &mut Tx, folder: &str) {
    let scope = t3_sidebar_chrome::scope(app);
    if let Some(group) = scope.groups.iter().find(|group| group.key == folder) {
        let checkout = group.representative();
        t3_composer::new_thread(app, tx, &checkout.environment, &checkout.project.id);
    }
}

fn more(
    app: &App,
    key: &str,
    label: String,
    inset: f32,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let words = text(label.clone()).font(font::SMALL).color(c.text_faint).group_color(c.text);
    row()
        .key(format!("{key}-button"))
        .w_full()
        .h(28.0)
        .pl(inset)
        .items_center()
        .radius(6.0)
        .hover_group()
        .hover_fill(c.row_hover)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(press)
        .child(words)
}

pub fn more_settled(app: &App, key: &str, hidden: usize) -> El {
    let label = t(app, "Show {count} more", &[("count", (hidden.min(SETTLED_PAGE) as i64).into())]);
    more(app, key, label, 10.0, |app, tx| {
        let sidebar = app.get_mut::<Sidebar>();
        sidebar.settled_shown += SETTLED_PAGE;
        sidebar.touch();
        tx.animated();
    })
}

pub fn more_in_folder(app: &App, key: &str, folder: &str, hidden: Option<usize>) -> El {
    let label = match hidden {
        Some(count) => t(app, "Show {count} more", &[("count", (count as i64).into())]),
        None => t(app, "Show less", &[]),
    };
    let folder = folder.to_owned();
    more(app, key, label, 34.0, move |app, tx| {
        app.get_mut::<Sidebar>().toggle_all_in_folder(&folder);
        tx.animated();
    })
}

/// Names a section while something is dragged.
pub fn marker(app: &App, section: Section, target: bool) -> El {
    let c = &app.colors;
    if section == Section::Settled {
        let (edge, ink) = if target { (c.accent, c.link) } else { (c.border, c.text_muted) };
        let words = text(section_name(app, section)).font(font::SMALL).color(ink);
        let area = row().w_full().h(36.0).center().radius(6.0).border(1.0, edge).child(words);
        return el().w_full().pt(4.0).child(area);
    }
    let (ink, line) = if target { (c.link, c.accent) } else { (c.text_muted, c.border) };
    row()
        .w_full()
        .h(24.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .child(text(section_name(app, section)).font(font::SMALL_MEDIUM).color(ink))
        .child(el().grow(1.0).h(1.0).fill(line))
}
