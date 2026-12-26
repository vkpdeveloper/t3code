//! A thread's terminals in the bottom drawer or the right panel.

use rune::live::Binding;
use rune::{Cx, El, Live, Transition, Tx, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, SplitAxis, SplitHandle, font, icon};

use crate::actions;
use crate::layout::{DEFAULT_HEIGHT, Direction, Group, Layout, MAX_PER_GROUP};
use crate::pane::{self, with_shortcut};
use crate::session;
use crate::state::{self, Place, Surface, Terminals};

const MIN_HEIGHT: f32 = 180.0;
const BAR: f32 = 36.0;

fn strip_key(place: &Place) -> String {
    format!("{}-tabs-{}", place.surface.name(), place.thread.thread)
}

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
        let content = content.child(empty(app, place));
        let hide = hide_button(app, place).map(|button| bar().child(el().grow(1.0)).child(button));
        return col().w_full().grow(1.0).min_h(0.0).children(hide).child(content);
    };
    let content = content.child(panes(app, cx, place, group));
    col().w_full().grow(1.0).min_h(0.0).child(strip(app, place, layout)).child(content)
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
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| press(app, tx, &on))
}

fn hide_button(app: &App, place: &Place) -> Option<El> {
    (place.surface == Surface::Drawer).then(|| {
        let label = with_shortcut(app, "Hide Terminal", "terminal.toggle");
        tool(place, Icon::X, "hide", label, actions::hide).build(app)
    })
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

fn bar() -> El {
    row().key("terminal-bar").w_full().h(BAR).pl(8.0).pr(12.0).gap(8.0).items_center()
}

/// The tabs, those that share the screen side by side, then what works on the one in front.
fn strip(app: &App, place: &Place, layout: &Layout) -> El {
    let new = {
        let label = with_shortcut(app, "New Terminal", "terminal.new");
        tool(place, Icon::Plus, "new", label, actions::new).build(app)
    };
    let groups = layout.groups.iter().map(|group| tab_group(app, place, layout, group));
    let tabs = row()
        .key(strip_key(place))
        .shrink()
        .min_w(0.0)
        .h_full()
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(20.0)
        .role("tablist")
        .label(t(app, "Terminal", &[]))
        .child(row().h_full().gap(8.0).items_center().children(groups));
    let tabs = row().grow(1.0).min_w(0.0).h_full().gap(2.0).items_center().child(tabs).child(new);
    let tools = row().gap(2.0).items_center().children(tools(app, place, layout));
    bar().child(tabs).child(tools)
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
                .kind(ButtonKind::Secondary)
                .size(ButtonSize::Sm)
                .on_press(move |app, tx| actions::new(app, tx, &on))
                .build(app),
        )
}

fn tab_group(app: &App, place: &Place, layout: &Layout, group: &Group) -> El {
    let (mark, label) = match group.direction {
        _ if group.terminals.len() < 2 => (None, "Single"),
        Direction::Horizontal => (Some(Icon::SquareSplitHorizontal), "Side by side"),
        Direction::Vertical => (Some(Icon::SquareSplitVertical), "Stacked"),
    };
    let label = t(app, label, &[]);
    let mark = mark.map(|mark| {
        let mark = icon(mark, 12.0).color(app.colors.text_faint);
        row().size(20.0, 24.0).center().help(label.clone()).child(mark)
    });
    row()
        .key(format!("terminal-group:{}", group.terminals[0]))
        .role("group")
        .label(label)
        .gap(2.0)
        .items_center()
        .children(mark)
        .children(group.terminals.iter().map(|id| entry(app, place, layout, id)))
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
    let tab_key = format!("terminal-entry:{id}");
    let chosen = active.then(|| {
        let tab_key = tab_key.clone();
        let strip = strip_key(place);
        // Mounts when the tab comes to the front, which may be out of sight in a full strip.
        let front = el().key("front").on_mount(move |_: &mut App, tx: &mut Tx| {
            tx.scroll_into_view_in(strip.clone(), tab_key.clone());
        });
        [t3_ui::motion::selection(app, &strip_key(place), 6.0), front]
    });
    let (on, id) = (place.clone(), id.to_owned());
    row()
        .key(tab_key)
        .h(24.0)
        .max_w(160.0)
        .pl(4.0)
        .pr(8.0)
        .gap(5.0)
        .items_center()
        .radius(6.0)
        .hover_group()
        .hover_fill(if active { rune::Color::TRANSPARENT } else { c.hover() })
        .role("tab")
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .press_on_return()
        .a11y_selected(active)
        .label(label.clone())
        .on_press(move |app: &mut App, tx: &mut Tx| actions::activate(app, tx, &on, &id))
        .children(chosen.into_iter().flatten())
        .child(
            el().key("lead")
                .size(16.0, 16.0)
                .child(el().absolute(2.0, 2.0).group_opacity(1.0, 0.0).child(mark))
                .child(el().absolute(0.0, 0.0).group_opacity(0.0, 1.0).child(close)),
        )
        .child(text(label).key("title").font(font::SMALL).color(ink).truncate().shrink().min_w(0.0))
}
