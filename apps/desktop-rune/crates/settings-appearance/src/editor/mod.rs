//! The theme editor: a panel over the app, which is painted with the theme while it is open.

mod draft;
mod fields;

use std::collections::HashMap;

use rune::{Cursor, Cx, Drag, El, Phase, TextEdit, Tx, col, el, row, text};
use t3_core::{App, Slot, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, Segmented, font, input};

use crate::library;
use crate::roles::Role;
use crate::theme::{Appearance, Problem};
use draft::{Colors, Draft};

const PANEL: &str = "theme-editor";
const NAME: &str = "theme-editor-name";
const WIDTH: f32 = 416.0;
const HEIGHT: f32 = 672.0;
const SMALLEST: [f32; 2] = [280.0, 220.0];
/// Kept between the panel and the window's edges when it is moved.
const MARGIN: f32 = 8.0;
const HEADER: f32 = 40.0;

/// What to open the editor with.
#[derive(Clone, Debug, Default)]
pub struct Session {
    /// The id of the custom theme to change. Without it a new theme is made.
    pub editing: Option<String>,
    /// The id of the theme a new one starts from.
    pub seed: Option<String>,
    /// The name a new one starts with.
    pub name: Option<String>,
    /// The appearance to start on. The one on screen unless set.
    pub appearance: Option<Appearance>,
}

#[derive(Default)]
struct Editor(Option<Open>);

struct Open {
    draft: Draft,
    name: TextEdit,
    filter: TextEdit,
    hex: HashMap<Role, TextEdit>,
    picker: Option<Picker>,
    problem: Option<Problem>,
    minimized: bool,
    /// Where the person moved it. In the corner until then.
    place: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
}

struct Picker {
    role: Role,
    label: String,
    hsv: rune_kit::Hsv,
    /// The colours to go back to when it is cancelled.
    before: Colors,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Editor::default());
    app.insert(fields::Inputs::default());
    app.fill(Slot::Overlay(PANEL), view);
    app.command("themeEditor.toggle", toggle);
}

pub fn is_open(app: &App) -> bool {
    app.get::<Editor>().0.is_some()
}

fn state(app: &App) -> &Open {
    app.get::<Editor>().0.as_ref().expect("drawn only while open")
}

/// For handlers, which can still run once after the editor closed.
fn change(app: &mut App, change: impl FnOnce(&mut Open)) {
    if let Some(open) = &mut app.get_mut::<Editor>().0 {
        change(open);
    }
}

pub fn open(app: &mut App, tx: &mut Tx, session: Session) {
    let find = |id: Option<String>| id.and_then(|id| library::find(app, &id));
    let editing = find(session.editing);
    let name = editing.as_ref().map(|theme| theme.label.clone()).or(session.name);
    let appearance = session.appearance.unwrap_or_else(|| library::appearance(app));
    let mut draft = Draft::new(editing, find(session.seed), appearance);
    let name = TextEdit::new(name.unwrap_or_default());
    let namesake = draft.namesake(app, &name.text);
    draft.follow_namesake(namesake.as_deref());
    let before = app.get_mut::<Editor>().0.take();
    let (place, size) = before.map_or((None, None), |open| (open.place, open.size));
    let families = draft::GROUPS.iter().flat_map(|group| group.families);
    let hex = families.map(|family| (family.role, TextEdit::default())).collect();
    app.get_mut::<Editor>().0 = Some(Open {
        draft,
        name,
        filter: TextEdit::default(),
        hex,
        picker: None,
        problem: None,
        minimized: false,
        place,
        size,
    });
    repaint(app, tx, true);
    tx.motion(motion::OVERLAY.enter);
    tx.focus_when_shown(NAME, false);
}

pub fn close(app: &mut App, tx: &mut Tx) {
    if app.get_mut::<Editor>().0.take().is_some() {
        t3_ui::close(app, tx, fields::PICKER);
        library::preview(app, tx, None, true);
        tx.motion(motion::OVERLAY.exit);
    }
}

/// Closes the editor, or opens it on a new theme that starts as the one on screen.
pub fn toggle(app: &mut App, tx: &mut Tx) {
    if is_open(app) {
        close(app, tx);
        return;
    }
    let (theme, _) = library::current(app);
    let seed = (theme.id != crate::theme::STOCK).then(|| theme.id.clone());
    open(app, tx, Session { seed, ..Session::default() });
}

/// Paints the app with the draft and writes its colours into the fields.
fn repaint(app: &mut App, tx: &mut Tx, fade: bool) {
    let Some(open) = &mut app.get_mut::<Editor>().0 else {
        return;
    };
    let colors = open.draft.palette();
    for (role, edit) in &mut open.hex {
        let hex = colors[*role].hex();
        // A derived colour must not replace what is being typed.
        if !edit.focused && edit.text != hex {
            edit.replace_text(hex);
        }
    }
    let shown = (open.draft.shown(), open.draft.appearance);
    library::preview(app, tx, Some(shown), fade);
}

fn save(app: &mut App, tx: &mut Tx) {
    let Editor(Some(open)) = app.get::<Editor>() else {
        return;
    };
    let (draft, name) = (open.draft.clone(), open.name.text.clone());
    match draft.save(app, tx, &name) {
        Ok(()) => close(app, tx),
        Err(problem) => {
            change(app, |open| open.problem = Some(problem));
            tx.animated();
        }
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Editor(Some(open)) = app.get::<Editor>() else {
        return el().absolute(0.0, 0.0).size(0.0, 0.0);
    };
    let c = &app.colors;
    let window = cx.window_size();
    let widest = (window.0 - 2.0 * MARGIN).max(SMALLEST[0]);
    let tallest = (window.1 - 2.0 * MARGIN).max(SMALLEST[1]);
    let width = open.size.map_or(WIDTH.min(window.0 - 32.0), |size| size[0].min(widest));
    let mut panel = col()
        .key(PANEL)
        .w(width)
        .role("dialog")
        .label(title(app))
        .radius(12.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shadow(8.0, 24.0, rune::Color::BLACK.alpha(0.5))
        .clip_rounded(12.0)
        .transition(motion::popup(1.0, 1.0))
        .on_escape(close);
    panel = match open.place {
        None => panel.pin(None, None, Some(16.0), Some(16.0)),
        Some([x, y]) => {
            let x = x.clamp(MARGIN, (window.0 - width - MARGIN).max(MARGIN));
            panel.absolute(x, y.clamp(MARGIN, (window.1 - 48.0).max(MARGIN)))
        }
    };
    panel = panel.child(header(app, open));
    if open.minimized {
        return panel;
    }
    panel = match open.size {
        Some(size) => panel.h(size[1].min(tallest)),
        None => panel.max_h(HEIGHT.min(window.1 - 96.0)),
    };
    let body = col()
        .w_full()
        .px(12.0)
        .py(12.0)
        .gap(12.0)
        .child(name_field(app, open))
        .children(open.problem.as_ref().map(|problem| {
            text(problem.text(app))
                .font(font::BODY)
                .color(c.error)
                .wrap()
                .live_region(rune::LiveRegion::Polite)
        }))
        .child(appearances(app, open))
        .child(fields::colors(app, open));
    let scroller = col().w_full().min_h(0.0).shrink().scroll(Default::default()).child(body);
    let scroller = if open.size.is_some() { scroller.grow(1.0) } else { scroller };
    panel.child(scroller).child(footer(app, open)).child(corner(app, cx))
}

fn title(app: &App) -> String {
    match state(app).draft.editing {
        Some(_) => t(app, "Edit theme", &[]),
        None => t(app, "Create theme", &[]),
    }
}

/// Its bar, which moves it.
fn header(app: &App, open: &Open) -> El {
    let c = &app.colors;
    let button = |icon: Icon, label: &str, key: &str| {
        Button::icon(icon, t(app, label, &[])).key(key).size(ButtonSize::Xs)
    };
    let fold = if open.minimized {
        button(Icon::ChevronUp, "Expand the theme editor", "theme-editor-fold")
    } else {
        button(Icon::ChevronDown, "Minimize the theme editor", "theme-editor-fold")
    };
    let fold = fold.on_press(|app, tx| {
        change(app, |open| open.minimized = !open.minimized);
        tx.motion(motion::LAYOUT);
    });
    let shut = button(Icon::X, "Close the theme editor", "theme-editor-close").on_press(close);
    let bar = row()
        .key("theme-editor-header")
        .w_full()
        .h(HEADER)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .cursor(Cursor::Grab)
        .on_drag(|app: &mut App, drag: &mut Drag, _| {
            if drag.phase == Phase::Down {
                drag.data_xy = [drag.x, drag.y];
            }
            let ([x, y], [left, top]) = (drag.window, drag.data_xy);
            if drag.phase == Phase::Move {
                change(app, |open| open.place = Some([x - left, y - top]));
            }
        })
        .child(text(title(app)).font(font::BODY_MEDIUM).color(c.text).truncate().grow(1.0))
        .child(fold.build(app))
        .child(shut.build(app));
    if open.minimized { bar } else { bar.border_sides([0.0, 0.0, 1.0, 0.0], c.hairline) }
}

/// A label on the left third and a control on the rest.
fn line(app: &App, label: &str, control: El) -> El {
    let label = text(t(app, label, &[])).font(font::BODY_MEDIUM).color(app.colors.text);
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(el().w(0.0).grow(1.0).child(label.truncate()))
        .child(row().w(0.0).grow(2.0).items_center().child(control))
}

fn name_field(app: &App, open: &Open) -> El {
    let hint = if open.draft.editing.is_some() { "Theme name" } else { "e.g. Rosewood" };
    let field = input(&open.name, t(app, "Theme name", &[]), FieldSize::Sm)
        .placeholder(t(app, hint, &[]))
        .on_edit_opt(|app: &mut App| app.get_mut::<Editor>().0.as_mut().map(|open| &mut open.name))
        .on_change(|app: &mut App, tx: &mut Tx| {
            let Editor(Some(open)) = app.get::<Editor>() else {
                return;
            };
            let namesake = open.draft.namesake(app, &open.name.text);
            let shown = open.draft.appearance;
            change(app, |open| {
                open.problem = None;
                open.draft.follow_namesake(namesake.as_deref());
            });
            if state(app).draft.appearance != shown {
                repaint(app, tx, true);
            }
        });
    line(app, "Theme name", field.build(&app.kit).key(NAME).w_full())
}

fn appearances(app: &App, open: &Open) -> El {
    let namesake = open.draft.namesake(app, &open.name.text);
    let labels = [t(app, "Light", &[]), t(app, "Dark", &[])];
    let selected = usize::from(open.draft.appearance.is_dark());
    let mut control = Segmented::new("theme-editor-appearance", &labels, selected).fill_width();
    for (index, appearance) in Appearance::BOTH.into_iter().enumerate() {
        if let Some(locked) = open.draft.lock(namesake.as_deref(), appearance) {
            control = control.tooltip(index, locked.text(app));
        }
    }
    let control = control.on_change(|app, index, tx| {
        let appearance = Appearance::BOTH[index];
        let Editor(Some(open)) = app.get::<Editor>() else {
            return;
        };
        let namesake = open.draft.namesake(app, &open.name.text);
        if open.draft.lock(namesake.as_deref(), appearance).is_none() {
            change(app, |open| open.draft.appearance = appearance);
            tx.motion(motion::CONTROL);
            repaint(app, tx, true);
        }
    });
    let control = control.build(app).w_full().label(t(app, "Theme appearance", &[]));
    line(app, "Appearance", control)
}

fn footer(app: &App, open: &Open) -> El {
    let namesake = open.draft.namesake(app, &open.name.text);
    let button = match (&open.draft.editing, namesake) {
        (Some(_), Some(theme)) => {
            let label = [("label", theme.label.as_str().into())];
            Button::new(t(app, "Merge into “{label}”", &label))
        }
        (Some(_), None) => Button::new(t(app, "Save changes", &[])),
        (None, Some(_)) => {
            let label = match open.draft.appearance {
                Appearance::Light => "Add light palette",
                Appearance::Dark => "Add dark palette",
            };
            Button::new(t(app, label, &[])).lead(Icon::Plus)
        }
        (None, None) => Button::new(t(app, "Create theme", &[])).lead(Icon::Paintbrush),
    };
    let button = button
        .key("theme-editor-save")
        .primary()
        .size(ButtonSize::Sm)
        .disabled(open.name.text.trim().is_empty())
        .on_press(save);
    let cancel = Button::new(t(app, "Cancel", &[])).key("theme-editor-cancel").ghost();
    row()
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .justify_end()
        .border_sides([1.0, 0.0, 0.0, 0.0], app.colors.hairline)
        .child(cancel.size(ButtonSize::Sm).on_press(close).build(app))
        .child(button.build(app))
}

/// The corner that resizes it, from where it is drawn.
fn corner(app: &App, cx: &Cx<App>) -> El {
    let rect = cx.window_layout(PANEL).unwrap_or_default();
    let window = cx.window_size();
    let tick = |left: f32, top: f32, length: f32| {
        el().absolute(left, top)
            .size(length, 1.2)
            .radius(0.6)
            .fill(app.colors.text_faint)
            .rotate(-std::f32::consts::FRAC_PI_4)
    };
    el().key("theme-editor-corner")
        .pin(None, None, Some(0.0), Some(0.0))
        .size(20.0, 20.0)
        .cursor(Cursor::ResizeNwse)
        .a11y_hidden()
        .child(tick(5.0, 10.0, 11.0))
        .child(tick(10.0, 12.5, 5.0))
        .on_drag(move |app: &mut App, drag: &mut Drag, _| {
            if drag.phase == Phase::Down {
                drag.data_rect = rect;
            }
            let [left, top, width, height] = drag.data_rect;
            let widest = (window.0 - MARGIN - left).max(SMALLEST[0]);
            let tallest = (window.1 - MARGIN - top).max(SMALLEST[1]);
            change(app, |open| {
                open.place = Some([left, top]);
                open.size = Some([
                    (width + drag.dx).clamp(SMALLEST[0], widest),
                    (height + drag.dy).clamp(SMALLEST[1], tallest),
                ]);
            });
        })
}
