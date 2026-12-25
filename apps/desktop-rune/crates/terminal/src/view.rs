//! A thread's terminals in the bottom drawer or the right panel.

use rune::live::Binding;
use rune::{Cx, El, Live, ScrollSpec, Transition, Tx, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, SplitAxis, SplitHandle, font, icon};

use crate::actions;
use crate::layout::{DEFAULT_HEIGHT, Direction, Group, Layout, MAX_PER_GROUP};
use crate::pane::{self, with_shortcut};
use crate::session;
use crate::state::{self, Place, Surface, Terminals};

const MIN_HEIGHT: f32 = 180.0;
const SIDEBAR: f32 = 144.0;

/// Fills `Slot::Terminal`. The outer box holds the drawer's place below the chat and grows or
/// shrinks; the drawer inside keeps its full height, so the shell is not resized on the way.
pub fn drawer(app: &App, cx: &mut Cx<App>) -> El {
    let Some(thread) = state::current_thread(app) else { return el() };
    let place = Place::drawer(&thread);
    let layout = state::layout(app, &place);
    let tallest = (cx.window_height() * 0.75).max(MIN_HEIGHT);
    let height = layout.height.clamp(MIN_HEIGHT, tallest);
    // One per thread, so going to another thread shows its drawer as it was left.
    let outer = el()
        .key(format!("terminal-place:{}:{}", thread.environment, thread.thread))
        .w_full()
        .clip_rounded(0.0)
        .live_height(room(app, &thread, if layout.open { height } else { 0.0 }))
        .transition(Transition::none());
    if !layout.open {
        return outer;
    }
    let edge = {
        let place = place.clone();
        SplitHandle::new("terminal-edge", SplitAxis::Vertical, height, MIN_HEIGHT..=tallest)
            .resizes_next()
            .reset(DEFAULT_HEIGHT.min(tallest))
            .on_resize(move |app, height, done, tx| {
                state::change(app, &place, |layout| layout.height = height);
                // Pressing the edge takes the keyboard from the shell.
                if done {
                    actions::focus(app, tx, &place);
                }
            })
            .build(app)
    };
    let inner = col()
        .key(Surface::Drawer.name())
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .h(height)
        .fill(app.colors.terminal)
        .transition(Transition::opacity().springs(motion::PANEL))
        .child(body(app, cx, &place, &layout))
        .child(edge.absolute(0.0, 0.0).w_full());
    outer.child(inner)
}

/// The height the chat gives up. `El::animated_height` would stay shut: it forgets a new height when
/// a second commit lands in the same frame, and a pane being laid out for the first time causes one.
fn room(app: &App, thread: &ThreadRef, height: f32) -> Binding<f32> {
    let mut rooms = app.get::<Terminals>().rooms.borrow_mut();
    let room = rooms.entry(thread.clone()).or_insert_with(|| Live::new(height));
    let before = room.get();
    // Dragging the edge follows the pointer.
    if before != height && before > 0.0 && height > 0.0 {
        room.snap(height);
    } else if before != height {
        room.set(height);
    }
    room.smooth_with(motion::PANEL.enter).rest_with(motion::PANEL.exit)
}

pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let place = Place::panel(thread);
    let layout = state::layout(app, &place);
    col()
        .key(Surface::Panel.name())
        .w_full()
        .h_full()
        .fill(app.colors.terminal)
        .child(body(app, cx, &place, &layout))
}

fn body(app: &App, cx: &mut Cx<App>, place: &Place, layout: &Layout) -> El {
    let content = row().w_full().grow(1.0).min_h(0.0).clip_rounded(0.0).child(pane::ruler(app));
    let Some(group) = layout.active_group() else {
        return content.child(empty(app, place)).children(hide_only(app, place));
    };
    let several = layout.ids().nth(1).is_some();
    let content = content.child(panes(app, cx, place, group));
    if several {
        return content.child(sidebar(app, place, layout));
    }
    // The find bar takes the toolbar's corner while it is open.
    let finding = app
        .get::<Terminals>()
        .find
        .as_ref()
        .is_some_and(|find| find.key.thread == place.thread && layout.contains(&find.key.id));
    content.children((!finding).then(|| {
        let mut buttons = tools(app, place, layout).into_iter();
        let first = buttons.next();
        let rest = buttons.flat_map(|button| [divider(app), button]);
        toolbar(app).children(first).children(rest)
    }))
}

fn panes(app: &App, cx: &mut Cx<App>, place: &Place, group: &Group) -> El {
    let across = group.direction == Direction::Horizontal;
    let mut panes = if across { row() } else { col() }
        .key(format!("panes:{}", group.terminals[0]))
        .grow(1.0)
        .min_w(0.0)
        .h_full();
    for (index, id) in group.terminals.iter().enumerate() {
        if index > 0 {
            let line = el().fill(app.colors.hairline);
            panes = panes.child(if across { line.w(1.0).h_full() } else { line.h(1.0).w_full() });
        }
        panes = panes.child(pane::view(app, cx, &state::key(place, id)));
    }
    panes
}

fn tool(
    place: &Place,
    mark: Icon,
    name: &str,
    label: String,
    press: impl Fn(&mut App, &mut Tx, &Place) + 'static,
) -> Button {
    let on = place.clone();
    Button::icon(mark, label)
        .key(format!("{}-{name}", place.surface.name()))
        .size(ButtonSize::Micro)
        .on_press(move |app, tx| press(app, tx, &on))
}

fn hide_button(app: &App, place: &Place) -> Option<El> {
    (place.surface == Surface::Drawer).then(|| {
        let label = with_shortcut(app, "Hide Terminal", "terminal.toggle");
        tool(place, Icon::X, "hide", label, actions::hide).build(app)
    })
}

fn hide_only(app: &App, place: &Place) -> Option<El> {
    hide_button(app, place).map(|button| toolbar(app).child(button))
}

fn tools(app: &App, place: &Place, layout: &Layout) -> Vec<El> {
    let split = |mark, direction, name: &str, label: &str, command: &str| {
        let label = if layout.can_split() {
            with_shortcut(app, label, command)
        } else {
            let max = MAX_PER_GROUP.to_string();
            let pattern = format!("{label} (max {{max}} per group)");
            t(app, &pattern, &[("max", max.as_str().into())])
        };
        tool(place, mark, name, label, move |app, tx, place| {
            actions::split(app, tx, place, direction);
        })
        .disabled(!layout.can_split())
        .build(app)
    };
    let mut buttons = vec![
        split(
            Icon::SquareSplitHorizontal,
            Direction::Horizontal,
            "split",
            "Split Terminal Horizontally",
            "terminal.split",
        ),
        split(
            Icon::SquareSplitVertical,
            Direction::Vertical,
            "split-vertical",
            "Split Terminal Vertically",
            "terminal.splitVertical",
        ),
        {
            let label = with_shortcut(app, "New Terminal", "terminal.new");
            tool(place, Icon::Plus, "new", label, actions::new).build(app)
        },
        {
            let label = with_shortcut(app, "Close Terminal", "terminal.close");
            tool(place, Icon::Trash2, "close", label, |app, tx, place| {
                if let Some(id) = state::layout(app, place).active {
                    actions::request_close(app, tx, &state::key(place, &id));
                }
            })
            .build(app)
        },
    ];
    buttons.extend(hide_button(app, place));
    buttons
}

fn divider(app: &App) -> El {
    el().w(1.0).h(16.0).fill(app.colors.hairline)
}

fn toolbar(app: &App) -> El {
    row()
        .key("terminal-toolbar")
        .pin(None, Some(8.0), Some(8.0), None)
        .items_center()
        .radius(6.0)
        .clip_rounded(6.0)
        .fill(app.colors.canvas)
        .border(1.0, app.colors.border)
        .hit()
}

fn empty(app: &App, place: &Place) -> El {
    let label = with_shortcut(app, "New Terminal", "terminal.new");
    let on = place.clone();
    col()
        .key("terminal-empty")
        .grow(1.0)
        .h_full()
        .items_center()
        .justify_center()
        .gap(12.0)
        .child(
            text(t(app, "No terminal sessions for this thread yet.", &[]))
                .font(font::ROW)
                .color(app.colors.text_muted),
        )
        .child(
            Button::new(label)
                .key("terminal-empty-new")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Xs)
                .on_press(move |app, tx| actions::new(app, tx, &on))
                .build(app),
        )
}

fn sidebar(app: &App, place: &Place, layout: &Layout) -> El {
    let c = &app.colors;
    let headers = layout.groups.len() > 1 || layout.groups.iter().any(|g| g.terminals.len() > 1);
    let mut list =
        col().key("terminal-list").grow(1.0).min_h(0.0).padding(4.0).scroll(ScrollSpec::default());
    for group in &layout.groups {
        if headers {
            list = list.child(group_header(app, group));
        }
        for id in &group.terminals {
            list = list.child(entry(app, place, layout, id));
        }
    }
    row().key("terminal-sidebar").h_full().child(el().w(1.0).h_full().fill(c.hairline)).child(
        col()
            .w(SIDEBAR)
            .h_full()
            .child(
                row()
                    .h(24.0)
                    .px(2.0)
                    .items_center()
                    .justify_end()
                    .children(tools(app, place, layout)),
            )
            .child(el().h(1.0).w_full().fill(c.hairline))
            .child(list),
    )
}

fn group_header(app: &App, group: &Group) -> El {
    let count = group.terminals.len();
    let (mark, label) = match group.direction {
        _ if count < 2 => (Icon::Square, "Single"),
        Direction::Horizontal => (Icon::SquareSplitHorizontal, "Side by side"),
        Direction::Vertical => (Icon::SquareSplitVertical, "Stacked"),
    };
    let faint = app.colors.text_faint;
    row()
        .key(format!("terminal-group:{}", group.terminals[0]))
        .h(20.0)
        .px(4.0)
        .gap(5.0)
        .items_center()
        .child(icon(mark, 11.0).color(faint))
        .child(text(t(app, label, &[])).font(font::MICRO).color(faint).truncate().shrink())
        .children((count > 1).then(|| text(count.to_string()).font(font::MICRO).color(faint)))
}

fn entry(app: &App, place: &Place, layout: &Layout, id: &str) -> El {
    let c = &app.colors;
    let key = state::key(place, id);
    let active = layout.active.as_deref() == Some(id);
    let label = state::label(app, &key);
    let rang = session::get(app, &key).is_some_and(|session| session.pane.rang);
    let close = {
        let name = &[("terminal", label.as_str().into())];
        let shortcut = active.then(|| t3_prefs::keys::label(app, "terminal.close")).flatten();
        let tip = match shortcut {
            Some(keys) => format!("{} ({keys})", t(app, "Close {terminal}", name)),
            None => t(app, "Close {terminal}", name),
        };
        let key = key.clone();
        Button::icon(Icon::X, tip)
            .key(format!("terminal-close:{id}"))
            .size(ButtonSize::Tiny)
            .on_press(move |app, tx| actions::request_close(app, tx, &key))
            .build(app)
    };
    let ink = if active { c.text } else { c.text_muted };
    let mark = icon(Icon::SquareTerminal, 12.0).color(if rang { c.attention } else { ink });
    let (on, id) = (place.clone(), id.to_owned());
    row()
        .key(format!("terminal-entry:{id}"))
        .h(24.0)
        .w_full()
        .px(4.0)
        .gap(5.0)
        .items_center()
        .radius(5.0)
        .hover_group()
        .hover_fill(c.row_hover)
        .fill(if active { c.row_selected } else { rune::Color::TRANSPARENT })
        .role("tab")
        .label(label.clone())
        .on_press(move |app: &mut App, tx: &mut Tx| actions::activate(app, tx, &on, &id))
        .child(
            el().size(16.0, 16.0)
                .child(el().absolute(2.0, 2.0).group_opacity(1.0, 0.0).child(mark))
                .child(el().absolute(0.0, 0.0).group_opacity(0.0, 1.0).child(close)),
        )
        .child(text(label).font(font::SMALL).color(ink).truncate().grow(1.0).min_w(0.0))
}
