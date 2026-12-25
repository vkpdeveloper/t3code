//! One terminal on screen: its cells, cursor, scrollbar and find bar.

use std::ops::Range;
use std::sync::atomic::Ordering;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::Line;
use alacritty_terminal::term::TermMode;
use rune::{
    Cursor, Cx, Drag, El, Family, ImePurpose, KeyEvent, Phase, PointerButton, PointerEvent,
    TextStyle, Tx, WheelEvent, el, grid, row, text, text_input,
};
use t3_core::App;
use t3_prefs::{client, keys, t};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, context_menu, font};

use crate::emulator::Size;
use crate::hover::Target;
use crate::rows::{Marks, Metrics};
use crate::session::{self, Key};
use crate::state::Terminals;
use crate::{actions, find, input as keyboard, pointer};

const PADDING: f32 = 6.0;
const SAMPLE: usize = 100;
/// The web terminal's row height for a font size.
const LINE_HEIGHT: f32 = 1.35;

type HoverLink = (Vec<(Line, Range<usize>)>, Target);

/// What the pane remembers between events.
#[derive(Default)]
pub struct PaneState {
    pub focused: bool,
    /// Its bell rang while someone looked elsewhere.
    pub rang: bool,
    pub flash: bool,
    /// The pane's size in points and what one cell takes.
    pub area: [f32; 2],
    pub cell: [f32; 2],
    /// Scrolling not yet worth a whole row.
    pub wheel: f32,
    /// The cell last told to a program that follows the mouse, and the button held there.
    pub reported: Option<(usize, usize)>,
    pub held: Option<u32>,
    /// The cell under the pointer.
    pub over: Option<(usize, usize)>,
    /// The press began on this link.
    pub pressed: Option<Target>,
    pub link: Option<HoverLink>,
    /// Text an input method is still composing.
    pub composing: String,
}

impl PaneState {
    /// The cell under a point of the pane, and whether the point is in its right half.
    pub fn cell_at(&self, x: f32, y: f32, size: Size) -> ((usize, usize), bool) {
        let [w, h] = self.cell;
        if w <= 0.0 || h <= 0.0 {
            return ((0, 0), false);
        }
        let col = ((x - PADDING) / w).max(0.0);
        let row = ((y - PADDING) / h).max(0.0);
        let past = col >= size.cols as f32;
        let place = ((col as usize).min(size.cols - 1), (row as usize).min(size.rows - 1));
        (place, past || col.fract() >= 0.5)
    }

    /// How many rows above (negative) or below the pane a point is.
    pub fn rows_outside(&self, y: f32) -> i32 {
        let h = self.cell[1].max(1.0);
        if y < 0.0 {
            (y / h).floor() as i32
        } else {
            ((y - self.area[1]) / h).ceil().max(0.0) as i32
        }
    }
}

/// The font as picked in settings, with nothing that joins characters.
fn style(app: &App) -> (String, TextStyle) {
    let settings = client::settings(app);
    let size = (settings.font_size_terminal as f32).clamp(6.0, 40.0);
    let family = settings.font_family_terminal.trim();
    let style = TextStyle::new(size, 400.0)
        .lh((size * LINE_HEIGHT).round())
        .mono()
        .features("'liga' 0, 'calt' 0, 'trak' 0");
    let style = if family.is_empty() { style } else { style.family(Family::intern(family)) };
    (format!("{family}:{size}"), style)
}

/// Whole device pixels per cell, so columns and box lines meet. The text is spaced to match.
fn metrics(app: &App, scale: f32) -> Option<Metrics> {
    let (name, style) = style(app);
    let (measured, advance) = app.get::<Terminals>().advance.as_ref()?;
    if *measured != name {
        return None;
    }
    let px = 1.0 / scale.max(0.5);
    let w = (advance / px).round().max(1.0) * px;
    let h = (style.size * LINE_HEIGHT / px).round().max(1.0) * px;
    Some(Metrics { w, h, px, style: style.lh(h).tracking(w - advance) })
}

/// Measures the font. Put one in each surface that shows panes.
pub fn ruler(app: &App) -> El {
    let (name, style) = style(app);
    text("M".repeat(SAMPLE))
        .key(format!("terminal-ruler:{name}"))
        .font(style)
        .absolute(0.0, 0.0)
        .opacity(0.0)
        .a11y_hidden()
        .on_layout_tx(move |app: &mut App, [_, _, w, _], tx: &mut Tx| {
            let advance = Some((name.clone(), w / SAMPLE as f32));
            let terminals = app.get_mut::<Terminals>();
            if terminals.advance == advance {
                return;
            }
            terminals.advance = advance;
            let shown: Vec<Key> = terminals
                .sessions
                .iter()
                .filter(|(_, session)| session.pane.area[0] > 0.0)
                .map(|(key, _)| key.clone())
                .collect();
            shown.iter().for_each(|key| fit(app, tx, key));
        })
}

fn fit(app: &mut App, tx: &Tx, key: &Key) {
    let Some(metrics) = metrics(app, tx.scale()) else { return };
    let Some(session) = session::get_mut(app, key) else { return };
    let [w, h] = session.pane.area;
    // A drawer sliding shut passes through every height. The shell need not hear of it.
    if w < 2.0 * PADDING + 2.0 * metrics.w || h < 2.0 * PADDING + metrics.h {
        return;
    }
    session.pane.cell = [metrics.w, metrics.h];
    let size = Size {
        cols: ((w - 2.0 * PADDING) / metrics.w + 0.01) as usize,
        rows: ((h - 2.0 * PADDING) / metrics.h + 0.01) as usize,
    };
    let device = |points: f32| (points / metrics.px).round() as u16;
    session::fit(app, key, size, (device(metrics.w), device(metrics.h)));
}

pub fn view(app: &App, cx: &mut Cx<App>, key: &Key) -> El {
    let element = key.element();
    let base = el().key(element.clone()).grow(1.0).min_w(0.0).min_h(0.0).clip_rounded(0.0);
    let base = base.fill(app.colors.terminal).focusable(true).no_focus_ring().cursor(Cursor::Text);
    let base = lifecycle(base, key);
    let (Some(session), Some(metrics)) = (session::get(app, key), metrics(app, cx.env().scale))
    else {
        return base;
    };

    if !session.attached_once && !app.environments.contains_key(&key.thread.environment) {
        let message = t(app, "This environment is not connected.", &[]);
        let notice = text(message)
            .font(font::SMALL)
            .color(app.colors.text_muted)
            .w_full()
            .wrap()
            .align(rune::Align::Center);
        return base.center().px(8.0).child(notice);
    }

    // Cleared first: output that lands while the cells are read asks for another frame.
    session.shared.dirty.store(false, Ordering::Release);
    let pane = &session.pane;
    let searching = app.get::<Terminals>().find.as_ref().filter(|find| find.key == *key);
    let (frame, mode) = {
        let engine = session.shared.engine.lock();
        let history = engine.term.history_size();
        let top = -(engine.offset() as i32);
        let shown = top..top + engine.term.screen_lines() as i32;
        let mut found = Vec::new();
        let mut current = None;
        if let Some(find) = searching {
            for (index, (start, end)) in find::marks(find, history).enumerate() {
                if start.line.0 < shown.end && end.line.0 >= shown.start {
                    found.push((start, end));
                    if index == find.current {
                        current = Some((start, end));
                    }
                }
            }
        }
        let marks = Marks {
            focused: pane.focused && cx.window_focused(),
            found: &found,
            current,
            link: pane.link.as_ref().map_or(&[], |(ranges, _)| ranges),
        };
        (session.rows.borrow_mut().frame(&engine, metrics, &marks), engine.mode())
    };

    let mut cells = grid(frame.cols, metrics.w, metrics.h, frame.rows)
        .key(format!("{element}:cells"))
        .absolute(PADDING, PADDING);
    if let Some((col, row)) = frame.caret {
        cells = cells.grid_caret(col, row);
    }
    let caret = frame.caret.map(|(col, row)| {
        [PADDING + f32::from(col) * metrics.w, PADDING + f32::from(row) * metrics.h]
    });
    let composing = caret.filter(|_| pane.focused).map(|[x, y]| {
        let caret = el()
            .key(format!("{element}:caret"))
            .absolute(x, y)
            .h(metrics.h)
            .min_w(metrics.w)
            .ime_cursor()
            .ime_purpose(ImePurpose::Terminal);
        if pane.composing.is_empty() {
            return caret;
        }
        let composing = text(pane.composing.clone()).font(metrics.style).color(app.colors.text);
        let line = el().absolute(0.0, metrics.h - 1.0).w_full().h(1.0).fill(app.colors.text);
        caret.fill(app.colors.terminal).child(composing).child(line)
    });
    let flash = pane.flash.then(|| {
        el().key(format!("{element}:bell"))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .border(1.0, app.colors.accent)
    });
    let bar = scrollbar(app, key, frame.history, frame.offset, pane.area[1], metrics.h);
    let area = base
        .hover_group()
        .cursor(if pane.link.is_some() { Cursor::Pointer } else { Cursor::Text })
        .child(cells)
        .children(composing)
        .children(flash)
        .children(bar)
        .children(searching.map(|find| find_bar(app, find)));
    // A program that takes the mouse gets the right button too.
    let mouse = mode.intersects(TermMode::MOUSE_MODE);
    let area = handlers(area, key, mouse);
    if mouse { area } else { menu(app, area, key) }
}

fn lifecycle(area: El, key: &Key) -> El {
    let (mounted, unmounted, sized, focus) = (key.clone(), key.clone(), key.clone(), key.clone());
    area.on_mount(move |app: &mut App, _: &mut Tx| session::mount(app, &mounted))
        .on_unmount(move |app: &mut App, _: &mut Tx| session::unmount(app, &unmounted))
        // A new terminal gets the keyboard in the frame that first shows it.
        .on_focus_change(move |app: &mut App, focused: bool, _: &mut Tx| {
            keyboard::focus(app, &focus, focused);
        })
        .on_layout_tx(move |app: &mut App, [_, _, w, h], tx: &mut Tx| {
            // Layout can be told before the mount.
            if session::get(app, &sized).is_none() {
                session::mount(app, &sized);
            }
            if let Some(session) = session::get_mut(app, &sized) {
                session.pane.area = [w, h];
                fit(app, tx, &sized);
            }
        })
}

fn handlers(area: El, key: &Key, mouse: bool) -> El {
    let keys = || key.clone();
    let (press, move_, wheel, down, up) = (keys(), keys(), keys(), keys(), keys());
    let middle = PointerButton::Middle;
    let buttons = if mouse {
        vec![middle, PointerButton::Secondary, PointerButton::Back, PointerButton::Forward]
    } else {
        vec![middle]
    };
    area.pointer_buttons(buttons)
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
            pointer::drag(app, tx, &press, drag);
        })
        .on_pointer_move_local(move |app: &mut App, event: PointerEvent, tx: &mut Tx| {
            pointer::moved(app, tx, &move_, event);
        })
        .on_wheel(move |app: &mut App, event: WheelEvent, _: &mut Tx| {
            pointer::wheel(app, &wheel, &event)
        })
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            keyboard::key(app, tx, &down, event)
        })
        .on_key_up(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            keyboard::key_up(app, tx, &up, event)
        })
}

fn menu(app: &App, area: El, key: &Key) -> El {
    let selected = || {
        session::get(app, key).is_some_and(|session| session.shared.engine.lock().has_selection())
    };
    context_menu(app, &format!("{}:menu", key.element()), area, |menu| {
        let selected = selected();
        let act = |act: fn(&mut App, &mut Tx, &Key)| {
            let key = key.clone();
            move |app: &mut App, tx: &mut Tx| {
                act(app, tx, &key);
                tx.focus(key.element(), false);
            }
        };
        menu.item(
            MenuItem::new(t(app, "Add to chat", &[]))
                .disabled(!selected)
                .on_select(act(actions::add_to_chat)),
        )
        .separator()
        .item(MenuItem::new(t(app, "Copy", &[])).disabled(!selected).on_select(act(
            |app, tx, key| {
                actions::copy(app, tx, key);
            },
        )))
        .item(
            MenuItem::new(t(app, "Paste", &[]))
                .on_select(act(|_, tx, key| actions::paste(tx, key))),
        )
        .item(
            MenuItem::new(t(app, "Select all", &[]))
                .on_select(act(|app, _, key| actions::select_all(app, key))),
        )
        .separator()
        .item(
            MenuItem::new(t(app, "Jump to latest", &[]))
                .on_select(act(|app, _, key| actions::to_latest(app, key))),
        )
    })
}

fn scrollbar(
    app: &App,
    key: &Key,
    history: usize,
    offset: usize,
    height: f32,
    row_height: f32,
) -> Option<El> {
    if history == 0 || height <= 0.0 {
        return None;
    }
    let rows = (height - 2.0 * PADDING) / row_height;
    let track = height - 4.0;
    let thumb = (track * rows / (rows + history as f32)).clamp(24.0_f32.min(track), track);
    let travel = track - thumb;
    let top = 2.0 + travel * (1.0 - offset as f32 / history as f32);
    let element = key.element();
    let key = key.clone();
    let drag = move |app: &mut App, drag: &mut Drag, _: &mut Tx| {
        let Some(session) = session::get(app, &key) else { return };
        let mut engine = session.shared.engine.lock();
        if drag.phase == Phase::Down {
            drag.data = engine.offset() as f32;
        }
        let history = engine.term.history_size() as f32;
        let target = drag.data - drag.dy / travel.max(1.0) * history;
        let step = target.round() as i32 - engine.offset() as i32;
        engine.scroll(Scroll::Delta(step));
    };
    let thumb = el().absolute(3.0, 0.0).w(4.0).h(thumb).radius(2.0).fill(app.colors.text_faint);
    Some(
        el().key(format!("{element}:scrollbar"))
            .pin(None, Some(top), Some(0.0), None)
            .w(10.0)
            .h(track - travel)
            .hit()
            .cursor(Cursor::Default)
            .group_opacity(if offset > 0 { 0.6 } else { 0.0 }, 0.6)
            .on_drag(drag)
            .child(thumb),
    )
}

fn find_bar(app: &App, find: &find::Find) -> El {
    let c = &app.colors;
    let count = find.matches.len();
    let nothing = count == 0 && !app.get::<Terminals>().query.text.is_empty();
    let place = if count == 0 { 0 } else { find.current + 1 };
    let button = |icon, label: &str, press: fn(&mut App, &mut Tx)| {
        Button::icon(icon, t(app, label, &[]))
            .key(format!("terminal-find-{label}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(press)
            .build(app)
    };
    let query = &app.get::<Terminals>().query;
    let field = text_input(query, font::SMALL)
        .key(find::FIELD)
        .color(c.text)
        .label(t(app, "Find in terminal", &[]))
        .placeholder(t(app, "Find in terminal", &[]), c.text_faint)
        .caret_color(c.text)
        .single_line()
        .on_edit(|app: &mut App| &mut app.get_mut::<Terminals>().query)
        .on_input_change(|app: &mut App, _: &mut Tx| find::search(app, false))
        .w_full();
    row()
        .key("terminal-find")
        .pin(None, Some(6.0), Some(8.0), None)
        .h(36.0)
        .pl(12.0)
        .pr(6.0)
        .gap(2.0)
        .items_center()
        .radius(12.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .cursor(Cursor::Default)
        .hit()
        .transition(t3_core::motion::popup(1.0, 0.0))
        .on_key_preview(keyboard::find_key)
        .child(el().w(184.0).child(field))
        .child(
            row().min_w(44.0).px(4.0).justify_end().child(
                text(format!("{place}/{count}"))
                    .font(font::TINY.features("'tnum' 1"))
                    .color(if nothing { c.error } else { c.text_faint }),
            ),
        )
        .child(button(Icon::ChevronUp, "Previous match", |app, _| find::step(app, true)))
        .child(button(Icon::ChevronDown, "Next match", |app, _| find::step(app, false)))
        .child(button(Icon::X, "Close find", find::close))
}

/// A command's shortcut in brackets after its name, as the web app writes it.
pub fn with_shortcut(app: &App, label: &str, command: &str) -> String {
    match keys::label(app, command) {
        Some(shortcut) => {
            let pattern = format!("{label} ({{shortcut}})");
            t(app, &pattern, &[("shortcut", shortcut.as_str().into())])
        }
        None => t(app, label, &[]),
    }
}
