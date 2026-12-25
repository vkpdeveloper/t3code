//! The heading over a group's threads, and its menu.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{Color, El, PointerPress, Tx, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_store::{ProjectIcon, ThreadGroup, Timestamp};
use t3_ui::{
    Button, ButtonSize, Icon, Menu, MenuItem, ProjectMark, context_menu, disclosure_chevron, font,
    icon, is_open, motion, open_menu_at, project_icon,
};

use crate::items::numbers;
use crate::snooze_times::{wake_label, wake_minutes};
use crate::state::{self, GROUP_MENU, Rows, rows};
use crate::status::{Facts, facts, urgency};
use crate::{actions, group_dialog, snooze};

pub type NewThread = Rc<dyn Fn(&mut App, &mut Tx)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Pinned,
    Active,
    Snoozed,
    Settled,
}

#[derive(Clone)]
pub struct GroupHeading {
    pub group: ThreadGroup,
    pub section: Section,
    /// The members this heading stands over.
    pub threads: Vec<ThreadRef>,
    /// The list left out some members, so counts are a minimum.
    pub partial: bool,
    pub open: bool,
    /// The group holds the open thread.
    pub active: bool,
    pub on_toggle: Rc<dyn Fn(&mut App, &mut Tx)>,
    /// Starts a thread in the group. Leave empty where that cannot be done.
    pub new_thread: Option<NewThread>,
}

impl GroupHeading {
    fn key(&self) -> String {
        format!("thread-group-{:?}-{}", self.section, self.group.id)
    }
}

/// A saved icon as the shared drawing helper wants it.
pub fn mark(icon: &ProjectIcon) -> Option<ProjectMark> {
    let color = icon.color.as_ref().map(ToString::to_string);
    if let Some(emoji) = &icon.emoji {
        Some(ProjectMark::Emoji(emoji.to_string()))
    } else if let Some(name) = &icon.name {
        Some(ProjectMark::Icon { name: name.to_string(), color })
    } else {
        let text = icon.text.as_ref()?.to_string();
        Some(ProjectMark::Monogram { text, color })
    }
}

/// The group's heading: 32 points high, 2 of them the gap above it.
pub fn group_row(app: &App, heading: &GroupHeading) -> El {
    let members: Vec<Facts> = heading.threads.iter().filter_map(|it| facts(app, it)).collect();
    let menu_open = is_open(app, GROUP_MENU)
        && rows(app).group_menu.as_ref().is_some_and(|it| it.key() == heading.key());
    let now = Timestamp::now();
    let wakes = shared_wake(heading.section, &members);
    if wakes.is_some() {
        state::wake_at(app, now.0 + 60_000 - now.0.rem_euclid(60_000));
    }
    let states: Vec<_> =
        members.iter().map(|it| (it.thread.revision, it.status, it.unread)).collect();
    let look = (heading.open, heading.active, heading.partial, menu_open);
    let wakes_in = wakes.map(|until| wake_minutes(until, now));
    let version = (&heading.group.name, look, states, wakes_in, tr(app).code());
    rune::memo(heading.key(), version, || draw(app, heading, &members, wakes, menu_open))
}

/// The wake time, when every member has the same one.
fn shared_wake(section: Section, members: &[Facts]) -> Option<Timestamp> {
    let first = members.first().filter(|_| section == Section::Snoozed)?.thread.snoozed_until?;
    members.iter().all(|it| it.thread.snoozed_until == Some(first)).then_some(first)
}

fn draw(
    app: &App,
    heading: &GroupHeading,
    members: &[Facts],
    wakes: Option<Timestamp>,
    menu_open: bool,
) -> El {
    let c = &app.colors;
    let name = &heading.group.name;
    let plus = if heading.partial { "+" } else { "" };
    let small = |words: String, color| text(words).font(numbers(font::SMALL)).color(color);
    let saved = heading.group.icon.as_ref();
    let saved =
        saved.or_else(|| members.iter().find_map(|it| it.thread.group.as_ref()?.icon.as_ref()));
    let mark = saved.map(|icon| project_icon(app, name, mark(icon).as_ref(), 16.0));
    let ink = if heading.active { c.text } else { c.text_prose };

    let wakes = wakes.map(|until| {
        row()
            .gap(4.0)
            .items_center()
            .child(icon(Icon::AlarmClock, 12.0).color(c.text_faint))
            .child(small(wake_label(&tr(app), until, Timestamp::now()), c.text_muted))
    });
    let links = members.iter().flat_map(|it| it.thread.shown_pull_requests());
    let links: HashSet<&str> = links.map(|link| link.url.as_str()).collect();
    let requests = (!links.is_empty()).then(|| {
        let count = format!("{}{plus}", links.len());
        let label = t(app, "Pull requests: {count}", &[("count", count.as_str().into())]);
        row()
            .gap(2.0)
            .items_center()
            .role("img")
            .label(label)
            .child(icon(Icon::GitPullRequestArrow, 12.0).color(c.text_muted))
            .child(small(count, c.text_muted))
    });
    let urgent = members.iter().filter_map(|it| Some((urgency(it)?, it))).min_by_key(|it| it.0);
    let urgent = urgent.filter(|_| !heading.open).and_then(|(_, it)| it.mark(app));
    let end = match urgent {
        Some(mark) => mark.draw(),
        None => small(format!("{}{plus}", heading.threads.len()), c.text_faint),
    };
    let key = format!("{}-row", heading.key());
    let end = if menu_open {
        end.opacity(0.0)
    } else {
        end.group_opacity(1.0, 0.0).group_focus_within(key.clone())
    };
    // The button lies in the count's place, which is wide enough for both.
    let end = row()
        .h(24.0)
        .min_w(24.0)
        .shrink_by(0.0)
        .items_center()
        .justify_end()
        .child(end)
        .child(more(app, heading, &key, menu_open));
    let toggle = heading.on_toggle.clone();
    let spot = heading.clone();
    let line = row()
        .key(key.clone())
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .fill(if menu_open { c.hover() } else { Color::TRANSPARENT })
        .hover_fill(c.hover())
        .role("button")
        .label(name.clone())
        .expanded(heading.open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| toggle(app, tx))
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            open_menu(app, tx, &spot, [press.x, press.y]);
        })
        .child(row().size(16.0, 16.0).center().child(disclosure_chevron(app, heading.open, 12.0)))
        .children(mark)
        .child(
            text(name.clone())
                .font(font::ROW_MEDIUM)
                .color(ink)
                .group_color(c.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(wakes)
        .children(requests)
        .child(end);
    el().w_full().h(32.0).pt(2.0).child(line)
}

/// The button over the count.
fn more(app: &App, heading: &GroupHeading, row_key: &str, menu_open: bool) -> El {
    let label = t(app, "Group actions for {name}", &[("name", heading.group.name.as_str().into())]);
    let (spot, key) = (heading.clone(), format!("{}-more", heading.key()));
    let button = Button::icon(Icon::Ellipsis, label)
        .key(key.clone())
        .size(ButtonSize::Xs)
        .expanded(menu_open)
        .on_press(move |_, tx| {
            let spot = spot.clone();
            tx.read_layout(key.clone(), move |app: &mut App, rect, tx: &mut Tx| {
                if let Some([x, y, _, height]) = rect {
                    open_menu(app, tx, &spot, [x, y + height + 4.0]);
                }
            });
        });
    let over = row().absolute(0.0, 0.0).w_full().h_full().items_center().justify_end();
    // Its icon ends where the count did.
    let over = over.child(button.build(app).mr(-5.0));
    if menu_open { over } else { motion::reveal_on_hover(over, row_key.to_owned()) }
}

fn open_menu(app: &mut App, tx: &mut Tx, heading: &GroupHeading, point: [f32; 2]) {
    state::close_card(app);
    app.get_mut::<Rows>().group_menu = Some(heading.clone());
    open_menu_at(app, tx, GROUP_MENU, point);
}

/// Draws the open group menu. Only the overlay calls it.
pub fn menu(app: &App) {
    if let Some(heading) = &rows(app).group_menu {
        let _ = context_menu(app, GROUP_MENU, el(), |menu| fill(app, menu, heading));
    }
}

fn fill(app: &App, menu: Menu, heading: &GroupHeading) -> Menu {
    let item = |glyph, label: &str| MenuItem::new(t(app, label, &[])).icon(glyph);
    let act = |run: fn(&mut App, &mut Tx, &[ThreadRef])| {
        let threads = heading.threads.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &threads)
    };
    let new = heading.new_thread.clone().map(|start| {
        item(Icon::SquarePen, "New thread in group").on_select(move |app, tx| start(app, tx))
    });
    let menu = menu.maybe(new).separator();
    let menu = match heading.section {
        Section::Pinned => {
            menu.item(item(Icon::PinOff, "Unpin group").on_select(act(actions::unpin)))
        }
        Section::Active => menu.item(item(Icon::Pin, "Pin group").on_select(act(actions::pin))),
        _ => menu,
    };
    let menu = menu.item(if heading.section == Section::Settled {
        item(Icon::Undo2, "Reopen group").on_select(act(actions::unsettle))
    } else {
        item(Icon::CircleCheck, "Settle group").on_select(act(actions::settle))
    });
    let menu = if heading.section == Section::Snoozed {
        menu.item(item(Icon::AlarmClockOff, "Wake group").on_select(act(actions::wake)))
    } else {
        let can = heading.threads.iter().all(|it| facts(app, it).is_some_and(|it| it.can_snooze));
        let sleep = item(Icon::Clock, "Snooze group");
        menu.item(if can {
            sleep.submenu(|menu| snooze::choices(app, menu, heading.threads.clone()))
        } else {
            sleep.disabled(true)
        })
    };
    let (group, id) = (heading.group.clone(), heading.group.id.clone());
    menu.separator()
        .item(item(Icon::Pencil, "Edit group").on_select(move |app, tx| {
            group_dialog::edit(app, tx, group.clone());
        }))
        .item(item(Icon::Ungroup, "Ungroup threads").on_select(move |app, tx| {
            group_dialog::dissolve(app, tx, &id);
        }))
}
