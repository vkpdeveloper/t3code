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
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| state::toggle(app, tx, &toggled))
}

/// How many threads a heading stands over. Its digits roll as they come and go.
fn count(app: &App, key: &str, count: usize) -> El {
    let count = tr(app).count(count as i64);
    motion::number(app, format!("{key}-count"), count, font::SMALL, app.colors.text_faint)
}

/// The chevron under the ends of the rows.
fn chevron(app: &App, open: bool) -> El {
    row().h(16.0).w(12.0).shrink_by(0.0).center().child(disclosure_chevron(app, open, 12.0))
}

pub fn shelf(app: &App, section: Section, threads: usize, open: bool, target: bool) -> El {
    let c = &app.colors;
    let name = section_name(app, section);
    let ink = if target { c.link } else { c.text_muted };
    let words = text(name.clone()).font(font::SMALL_MEDIUM).color(ink).group_color(c.text);
    let key = shelf_key(section);
    let line = heading(app, &key, name, open)
        .gap(6.0)
        .child(words)
        .child(count(app, &key, threads))
        .child(el().grow(1.0))
        .child(chevron(app, open));
    el().w_full().pt(8.0).pb(2.0).child(line)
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
    Some(status_dot(color, 8.0))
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
    let new = Button::icon(Icon::Plus, label)
        .key(format!("{key}-new"))
        .size(ButtonSize::Xs)
        .ghost()
        .on_press(move |app, tx| new_thread(app, tx, &start))
        .build(app);
    let over = row().absolute(0.0, 0.0).w_full().h_full().items_center().justify_end().child(new);
    let count = hidden.then(|| count(app, &key, folder.members.len()));
    let dot = hidden.then(|| folder_dot(app, folder)).flatten();
    let rest = row().gap(6.0).items_center().children(pin).children(dot).children(count);
    let rest = rest.group_opacity(1.0, 0.0).group_focus_within(focus_key(&key));
    // The button lies in their place, which is wide enough for both.
    let end = row().h(24.0).min_w(24.0).shrink_by(0.0).items_center().justify_end();
    let end = end.child(rest).child(motion::reveal_on_hover(over, focus_key(&key)));
    // The arrow takes the icon's place under the pointer, so it costs the list no room.
    let place = || row().absolute(0.0, 0.0).size(16.0, 16.0).center();
    let project = group.map(|group| place().child(group_icon(app, group, 16.0)));
    let arrow = place().child(disclosure_chevron(app, folder.open, 12.0));
    let mark = el()
        .size(16.0, 16.0)
        .shrink_by(0.0)
        .children(project.map(|icon| icon.group_opacity(1.0, 0.0)))
        .child(arrow.group_opacity(0.0, 1.0));
    let line = heading(app, &key, folder.label.clone(), folder.open)
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            menus::open_folder(app, tx, &menu, [press.x, press.y]);
        })
        .child(mark)
        .child(
            text(folder.label.clone())
                .font(font::ROW_STRONG)
                .color(c.text_strong)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(end);
    el().w_full().pt(10.0).child(line)
}

/// Starts a thread in a folder's main checkout.
pub fn new_thread(app: &mut App, tx: &mut Tx, folder: &str) {
    let scope = t3_sidebar_chrome::scope(app);
    if let Some(group) = scope.groups.iter().find(|group| group.key == folder) {
        let checkout = group.representative();
        t3_composer::new_thread(app, tx, &checkout.environment, &checkout.project.id);
    }
}

/// Where the titles of threads start.
const TITLES: f32 = 32.0;

fn more(app: &App, key: &str, label: String, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let c = &app.colors;
    let words = text(label.clone()).font(font::SMALL).color(c.text_faint).group_color(c.text);
    row()
        .key(format!("{key}-button"))
        .w_full()
        .h(28.0)
        .pl(TITLES)
        .items_center()
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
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
    more(app, key, label, |app, tx| {
        let sidebar = app.get_mut::<Sidebar>();
        sidebar.settled_shown += SETTLED_PAGE;
        sidebar.touch();
        state::glide(tx);
    })
}

pub fn more_in_folder(app: &App, key: &str, folder: &str, hidden: Option<usize>) -> El {
    let label = match hidden {
        Some(count) => t(app, "Show {count} more", &[("count", (count as i64).into())]),
        None => t(app, "Show less", &[]),
    };
    let folder = folder.to_owned();
    more(app, key, label, move |app, tx| {
        app.get_mut::<Sidebar>().toggle_all_in_folder(&folder);
        state::glide(tx);
    })
}

/// Names a section while something is dragged.
pub fn marker(app: &App, section: Section, target: bool) -> El {
    let c = &app.colors;
    if section == Section::Settled {
        let (ground, ink) =
            if target { (c.accent_soft(), c.text) } else { (c.hover(), c.text_muted) };
        let words = text(section_name(app, section)).font(font::SMALL_MEDIUM).color(ink);
        let area = row().w_full().h(36.0).center().radius(8.0).fill(ground).child(words);
        return el().w_full().pt(8.0).child(area);
    }
    let (ink, line) = if target { (c.link, c.accent) } else { (c.text_muted, c.hairline) };
    row()
        .w_full()
        .h(24.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(text(section_name(app, section)).font(font::SMALL_MEDIUM).color(ink))
        .child(el().grow(1.0).h(1.0).fill(line))
}
