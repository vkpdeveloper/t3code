//! The bar of tabs: picking, closing, dragging, scrolling, and the panel's own buttons.

use rune::{
    Anim, Cx, Drag, DragAutoScroll, El, Key, KeyEvent, Phase, ScrollPos, Spring, SpringPair,
    Transition, Tx, el, row, text,
};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef, motion};
use t3_prefs::{keys, t};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, Menu, MenuItem, font, icon, input};

use crate::state::{Surface, Tabs};
use crate::{Shown, add, drag, storage_key, titles, update};

pub const STRIP: &str = "panel-tab-strip";
const GAP: f32 = 2.0;
const HEIGHT: f32 = 52.0;
/// Shorter travel is a click with an unsteady hand.
const DRAG_START: f32 = 6.0;

/// The scroll position of the row of tabs.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Strip {
    offset: f32,
    max: f32,
    viewport: f32,
}

pub struct Dragging {
    id: String,
    from: usize,
    to: usize,
    dx: f32,
    /// Where the strip was scrolled to when the drag began.
    scroll: f32,
}

pub fn tab_key(id: &str) -> String {
    format!("panel-tab-{id}")
}

pub fn bar(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, shown: &Tabs) -> El {
    let panel = app.get::<Shown>();
    let maximize = if shown.maximized {
        Button::icon(Icon::Minimize2, t(app, "Restore panel size", &[]))
    } else {
        Button::icon(Icon::Maximize2, t(app, "Maximize panel", &[]))
    };
    let command = |button: Button, id: &'static str| {
        let button = button.key(format!("panel-{id}")).size(ButtonSize::Compact);
        let button = match keys::label(app, id) {
            Some(keys) => button.shortcut(keys),
            None => button,
        };
        button.on_press(move |app, tx| {
            app.run_command(id, tx);
        })
    };
    let toggle = Button::icon(Icon::PanelRight, t(app, "Toggle right panel", &[])).pressed(true);
    let strip = (!shown.surfaces.is_empty()).then(|| strip(app, cx, thread, shown));
    let has_tabs = strip.is_some();
    let scroll_by = |left: bool| {
        let step = (panel.strip.viewport * 0.75).max(120.0);
        let to = panel.strip.offset + if left { -step } else { step };
        let (mark, label, end) = if left {
            (Icon::ChevronLeft, t(app, "Scroll tabs left", &[]), panel.strip.offset <= 0.5)
        } else {
            let end = panel.strip.offset >= panel.strip.max - 0.5;
            (Icon::ChevronRight, t(app, "Scroll tabs right", &[]), end)
        };
        Button::icon(mark, label)
            .key(if left { "panel-tabs-left" } else { "panel-tabs-right" })
            .size(ButtonSize::Xs)
            .disabled(end)
            .on_press(move |_, tx| tx.scroll_to(STRIP, to.max(0.0), 0.0))
            .build(app)
    };
    let overflows = has_tabs && panel.strip.max > 0.5;
    let clear = |app: &mut App, key: &KeyEvent, tx: &mut Tx| {
        let selected = &mut app.get_mut::<Shown>().selected;
        let clears = key.key == Key::Escape && !selected.is_empty();
        if clears {
            selected.clear();
            tx.animated();
        }
        clears
    };
    let tools = row()
        .gap(2.0)
        .items_center()
        .child(command(maximize, "rightPanel.toggleMaximized").build(app))
        .child(command(toggle, "rightPanel.toggle").build(app));
    let tabs = row()
        .key("panel-tabs")
        .grow(1.0)
        .min_w(0.0)
        .gap(GAP)
        .items_center()
        .children(overflows.then(|| scroll_by(true)))
        .children(strip)
        .children(overflows.then(|| scroll_by(false)))
        .children(has_tabs.then(|| add::menu_button(app, thread)));
    let controls =
        row().w_full().grow(1.0).gap(8.0).items_center().on_key(clear).child(tabs).child(tools);
    // The right end meets the thread header's, whose button for this panel is in the same place.
    let controls = t3_sidebar_chrome::fit_bar(app, cx, "panel-bar", [12.0, 20.0], controls);
    row().w_full().h(HEIGHT).items_center().child(controls)
}

fn strip(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, shown: &Tabs) -> El {
    let ids: Vec<String> = shown.surfaces.iter().map(Surface::id).collect();
    let widths = |id: &String| cx.layout_size(&tab_key(id)).map_or(0.0, |[width, _]| width);
    let widths: Vec<f32> = ids.iter().map(widths).collect();
    let tabs = shown.surfaces.iter().enumerate().map(|(index, surface)| {
        if *surface == Surface::Device
            && let Some(edit) = &app.get::<Shown>().rename
        {
            return name_field(app, edit);
        }
        let tab = tab(app, thread, shown, surface, &ids[index]);
        draggable(app, thread, tab, &ids[index], index, &widths)
    });
    let active = shown.active.as_deref().map(tab_key);
    let follow = move |app: &mut App, scroll: ScrollPos, tx: &mut Tx| {
        let next =
            Strip { offset: scroll.offset[0], max: scroll.max[0], viewport: scroll.viewport[0] };
        let last = std::mem::replace(&mut app.get_mut::<Shown>().strip, next);
        // The arrows take room from the strip once it overflows, as does a narrower panel.
        if let Some(active) = active.as_ref().filter(|_| next.viewport < last.viewport) {
            tx.scroll_into_view_in(STRIP, active.clone());
        }
        let ends = |strip: Strip| (strip.offset <= 0.5, strip.offset >= strip.max - 0.5);
        if ends(last) == ends(next) && last.max == next.max && last.viewport == next.viewport {
            tx.live_only();
        }
    };
    row()
        .key(STRIP)
        .shrink()
        .min_w(0.0)
        .h(32.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(20.0)
        .scroll_drag_auto_scroll(DragAutoScroll::new(48.0, 900.0).on_pointer_drag(true))
        .on_scroll_offset_state(follow)
        .role("tablist")
        .label(t(app, "Right panel", &[]))
        .child(row().gap(GAP).h_full().items_center().children(tabs))
}

fn tab(app: &App, owner: &ThreadRef, shown: &Tabs, surface: &Surface, id: &str) -> El {
    let c = &app.colors;
    let active = shown.active.as_deref() == Some(id);
    let preview = shown.preview.as_deref() == Some(id);
    let picked = app.get::<Shown>().selected.iter().any(|other| other == id);
    let title = titles::title(app, owner, surface);
    let ink = if active { c.text } else { c.text_muted };
    let close_button = {
        let (owner, id) = (owner.clone(), id.to_owned());
        row()
            .key(format!("panel-tab-close-{id}"))
            .absolute(-3.0, -3.0)
            .size(20.0, 20.0)
            .center()
            .radius(6.0)
            .group_opacity(0.0, 1.0)
            .hover_fill(c.hover())
            .role("button")
            .label(t_close(app, &title))
            .child(icon(Icon::X, 12.0).color(c.text))
            .on_press(move |app: &mut App, tx: &mut Tx| close(app, tx, &owner, &id))
    };
    let lead = el()
        .key("lead")
        .size(14.0, 14.0)
        .child(titles::mark(app, owner, surface, 14.0).group_opacity(1.0, 0.0))
        .child(close_button);
    let on_press = {
        let (owner, id) = (owner.clone(), id.to_owned());
        move |app: &mut App, tx: &mut Tx| {
            let range = if tx.mods().shift {
                crate::tabs(app, &owner).map(|tabs| tabs.range_to(&id))
            } else {
                None
            };
            let picks = range.is_some();
            app.get_mut::<Shown>().selected = range.unwrap_or_default();
            tx.animated();
            if !picks {
                update(app, tx, &owner, |tabs| tabs.activate(&id));
            }
        }
    };
    let middle = {
        let (owner, id) = (owner.clone(), id.to_owned());
        move |app: &mut App, tx: &mut Tx| close(app, tx, &owner, &id)
    };
    let tab = row()
        .key(tab_key(id))
        .h(28.0)
        .max_w(168.0)
        .pl(8.0)
        .pr(10.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .role("tab")
        .a11y_selected(active)
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .click_slop(DRAG_START)
        .on_press(on_press)
        .on_middle_press(middle);
    let tab = if preview {
        let (owner, id) = (owner.clone(), id.to_owned());
        tab.on_double_press(move |app: &mut App, tx: &mut Tx| {
            update(app, tx, &owner, |tabs| tabs.keep(&id));
        })
    } else if *surface == Surface::Device {
        tab.on_double_press(rename)
    } else {
        tab
    };
    let tab = if active {
        tab.child(t3_ui::motion::selection(app, &storage_key(owner), 8.0))
    } else {
        tab.hover_fill(c.hover())
    };
    let tab = if picked { tab.border(1.0, c.focus) } else { tab };
    let dot = titles::dot(app, owner, surface);
    let tab = tab
        .child(lead)
        .child(
            text(title.clone())
                .key("title")
                .font(if preview { font::SMALL.italic() } else { font::SMALL })
                .color(ink)
                .truncate()
                .shrink()
                .min_w(0.0)
                .help_when_truncated(title),
        )
        .children(dot.map(|color| t3_ui::status_dot(color, 6.0).key("dot")));
    let menu_key = format!("panel-tab-menu-{id}");
    t3_ui::context_menu(app, &menu_key, tab, |menu| tab_menu(app, owner, shown, surface, id, menu))
}

fn rename(app: &mut App, tx: &mut Tx) {
    if tx.mods().shift {
        return;
    }
    let Some(owner) = crate::current(app) else { return };
    let mut edit = rune::TextEdit::new(titles::title(app, &owner, &Surface::Device));
    edit.set_selection(0, edit.text.len());
    app.get_mut::<Shown>().rename = Some(edit);
    tx.scroll_into_view_in(STRIP, tab_key("device"));
    tx.focus_when_shown("panel-device-name", true);
}

fn finish_rename(app: &mut App, tx: &mut Tx) {
    let Some(edit) = app.get_mut::<Shown>().rename.take() else { return };
    let Some(owner) = crate::current(app) else { return };
    let title = edit.text.trim();
    update(app, tx, &owner, |tabs| {
        tabs.device_title = (!title.is_empty()).then(|| title.to_owned());
    });
}

fn name_field(app: &App, edit: &rune::TextEdit) -> El {
    let field = input(edit, t(app, "Rename", &[]), FieldSize::Compact)
        .on_edit_opt(|app: &mut App| app.get_mut::<Shown>().rename.as_mut())
        .on_submit(finish_rename)
        .on_blur(finish_rename)
        .on_key_preview(|app: &mut App, event: &KeyEvent, _: &mut Tx| {
            if event.key != Key::Escape {
                return false;
            }
            app.get_mut::<Shown>().rename = None;
            true
        })
        .build(&app.kit)
        .key("panel-device-name");
    row().key(tab_key("device")).w(144.0).h(28.0).child(field)
}

fn t_close(app: &App, title: &str) -> String {
    t3_prefs::t!(app, "Close {title}", title = title)
}

fn tab_menu(
    app: &App,
    owner: &ThreadRef,
    shown: &Tabs,
    surface: &Surface,
    id: &str,
    menu: Menu,
) -> Menu {
    let selected = &app.get::<Shown>().selected;
    let picked = selected.len() > 1 && selected.iter().any(|other| other == id);
    let act = |label: String, act: fn(&mut Tabs, &str)| {
        let (owner, id) = (owner.clone(), id.to_owned());
        MenuItem::new(label)
            .on_select(move |app, tx| update(app, tx, &owner, |tabs| act(tabs, &id)))
    };
    let main_view = surface.child().map(|child| {
        MenuItem::new(t(app, "Open in main view", &[]))
            .on_select(move |app, tx| app.emit(tx, Navigate(Route::Thread(child.clone()))))
    });
    let copy_path = match surface {
        Surface::File { path } => {
            let path = path.clone();
            Some(
                MenuItem::new(t(app, "Copy path", &[]))
                    .on_select(move |_, tx| t3_ui::copy(tx, path.clone())),
            )
        }
        _ => None,
    };
    let close_label = if picked { "Close selected tabs" } else { "Close" };
    let close_this = {
        let (owner, id) = (owner.clone(), id.to_owned());
        MenuItem::new(t(app, close_label, &[])).on_select(move |app, tx| {
            if picked { close_picked(app, tx, &owner) } else { close(app, tx, &owner, &id) }
        })
    };
    let last = shown.surfaces.last().is_some_and(|last| last.id() == id);
    menu.maybe(main_view)
        .maybe(
            (*surface == Surface::Device)
                .then(|| MenuItem::new(t(app, "Rename", &[])).on_select(rename)),
        )
        .maybe(
            (shown.preview.as_deref() == Some(id))
                .then(|| act(t(app, "Keep open", &[]), Tabs::keep)),
        )
        .maybe(copy_path)
        .separator()
        .item(close_this)
        .item(
            act(t(app, "Close others", &[]), Tabs::close_others).disabled(shown.surfaces.len() < 2),
        )
        .item(act(t(app, "Close to the right", &[]), Tabs::close_right_of).disabled(last))
        .item(act(t(app, "Close all", &[]), |tabs, _| tabs.close(|_| true)))
}

fn close(app: &mut App, tx: &mut Tx, owner: &ThreadRef, id: &str) {
    update(app, tx, owner, |tabs| tabs.close(|other| other == id));
}

/// Closes the tabs picked with shift, or the active one when there are none.
pub fn close_picked(app: &mut App, tx: &mut Tx, owner: &ThreadRef) {
    let picked = std::mem::take(&mut app.get_mut::<Shown>().selected);
    update(app, tx, owner, |tabs| {
        if !tabs.open {
            return;
        }
        let closing =
            if picked.is_empty() { tabs.active.clone().into_iter().collect() } else { picked };
        if !closing.is_empty() {
            tabs.close(|id| closing.iter().any(|other| other == id));
        }
    });
}

fn draggable(app: &App, owner: &ThreadRef, tab: El, id: &str, index: usize, widths: &[f32]) -> El {
    let panel = app.get::<Shown>();
    // A closed tab goes at once, or the next one would slide over its fading title.
    let tab = tab
        .frame_motion(motion::CONTROL)
        .transition(Transition::opacity().springs(SpringPair::new(motion::CONTROL, Spring::NONE)));
    let tab = match &panel.dragging {
        Some(held) if held.id == id => {
            tab.offset(held.dx, 0.0).offset_motion(Anim::INSTANT).paint_order(1)
        }
        Some(held) if held.from < widths.len() => tab
            .offset(drag::shift(widths, GAP, held.from, held.to, index), 0.0)
            .offset_motion(motion::CONTROL),
        _ => tab.offset(0.0, 0.0).offset_motion(motion::CONTROL),
    };
    let (owner, id, widths) = (owner.clone(), id.to_owned(), widths.to_vec());
    tab.on_drag(move |app: &mut App, pointer: &mut Drag, tx: &mut Tx| {
        let panel = app.get_mut::<Shown>();
        match pointer.phase {
            Phase::Down => tx.live_only(),
            Phase::Move => {
                if panel.dragging.is_none() && pointer.dx.abs() < DRAG_START {
                    tx.live_only();
                    return;
                }
                let scroll = panel.strip.offset;
                let held = panel.dragging.get_or_insert_with(|| Dragging {
                    id: id.clone(),
                    from: index,
                    to: index,
                    dx: 0.0,
                    scroll,
                });
                held.dx = pointer.dx + scroll - held.scroll;
                held.to = drag::landing(&widths, GAP, held.from, held.dx);
                tx.animated();
            }
            Phase::Up => {
                let Some(held) = panel.dragging.take() else {
                    tx.live_only();
                    return;
                };
                tx.animated();
                if pointer.cancelled() || held.to == held.from {
                    return;
                }
                let picked = &panel.selected;
                let moving =
                    if picked.contains(&held.id) { picked.clone() } else { vec![held.id.clone()] };
                update(app, tx, &owner, |tabs| {
                    if let Some(target) = tabs.surfaces.get(held.to).map(Surface::id) {
                        tabs.move_to(&moving, &target);
                    }
                });
            }
        }
    })
}

/// Whether the store knows the thread's project, which changes and terminals need.
pub fn has_project(app: &App, thread: &ThreadRef) -> bool {
    let store = app.get::<Store>();
    let project = store.thread(thread).map(|row| &row.project_id);
    project.is_some_and(|project| store.project(&thread.environment, project).is_some())
}
