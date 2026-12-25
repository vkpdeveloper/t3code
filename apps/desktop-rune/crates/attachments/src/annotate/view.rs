use rune::{Color, Cursor, Drag, El, Shape, TextStyle, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, FieldSize, Icon, font, input, rgb, vertical_separator};

use super::marks::{Figure, LINE, Mark};
use super::{LABEL_FIELD, MARKS, Sketch, Tool, label_text, pointer, save, sketch};

const FIELD_WIDTH: f32 = 192.0;
const FIELD_HEIGHT: f32 = 28.0;

const COLORS: [(&str, Option<u32>); 6] = [
    ("Theme color", None),
    ("Red", Some(0xef4444)),
    ("Orange", Some(0xf59e0b)),
    ("Green", Some(0x22c55e)),
    ("White", Some(0xffffff)),
    ("Black", Some(0x000000)),
];

const TOOLS: [(Tool, Icon, &str); 5] = [
    (Tool::Draw, Icon::Pencil, "Draw freehand (D)"),
    (Tool::Arrow, Icon::MoveUpRight, "Draw an arrow (A)"),
    (Tool::Frame, Icon::Square, "Draw a box (B)"),
    (Tool::Text, Icon::Type, "Add a text label (T)"),
    (Tool::Erase, Icon::Eraser, "Erase a stroke (E)"),
];

fn ink(app: &App, color: usize) -> Color {
    COLORS.get(color).and_then(|(_, hex)| *hex).map_or(app.colors.accent, rgb)
}

/// The edge that keeps a label readable on any picture.
fn outline(color: usize) -> Color {
    match COLORS.get(color) {
        Some((_, None | Some(0x000000))) => Color::WHITE.alpha(0.85),
        _ => Color::BLACK.alpha(0.6),
    }
}

/// The image with its marks, taking the pointer.
pub fn canvas(
    app: &App,
    picture: El,
    sketch: &Sketch,
    natural: (u32, u32),
    shown: (f32, f32),
) -> El {
    let scale = shown.0 / natural.0 as f32;
    let typed = sketch.label_mark();
    let marks = || sketch.marks.iter().chain(&sketch.live).chain(&typed);
    let shape = marks()
        .fold(Shape::new(), |shape, mark| mark.figure.paint(shape, scale, ink(app, mark.color)));
    let labels = marks().filter_map(|mark| label(app, mark, scale));
    let layer = el()
        .key(MARKS)
        .absolute(0.0, 0.0)
        .size(shown.0, shown.1)
        .clip_corners([0.0; 4])
        .shape(shape)
        .children(labels);
    let cursor = match sketch.tool {
        Tool::Draw | Tool::Arrow | Tool::Frame => Cursor::Crosshair,
        Tool::Text => Cursor::Text,
        Tool::Erase => Cursor::Pointer,
    };
    let field = sketch.label.as_ref().map(|label| {
        let height = FIELD_HEIGHT;
        let below = (label.at[1] + label.size * LINE) * scale + 6.0;
        let above = label.at[1] * scale - height - 6.0;
        let y = if below + height <= shown.1 { below } else { above.max(0.0) };
        let x = (label.at[0] * scale).min(shown.0 - FIELD_WIDTH).max(0.0);
        let name = t(app, "Text label", &[]);
        let field = input(&label.edit, name.clone(), FieldSize::Compact)
            .placeholder(name)
            .on_edit(|app: &mut App| label_text(app))
            .on_submit(|app: &mut App, tx: &mut Tx| {
                if let Some(sketch) = self::sketch(app) {
                    sketch.finish_label();
                }
                tx.focus("viewer", false);
                tx.animated();
            })
            .build(&app.kit)
            .key(LABEL_FIELD);
        el().absolute(x, y).w(FIELD_WIDTH).radius(6.0).fill(app.colors.overlay).child(field)
    });
    let pad = el()
        .key("attachment-canvas")
        .absolute(0.0, 0.0)
        .size(shown.0, shown.1)
        .cursor(cursor)
        .on_drag(|app: &mut App, drag: &mut Drag, tx: &mut Tx| pointer(app, drag, tx));
    picture.child(layer).child(pad).children(field)
}

fn label(app: &App, mark: &Mark, scale: f32) -> Option<El> {
    let Figure::Text { at, size, text: words } = &mark.figure else { return None };
    let size = size * scale;
    let edge = size / 14.0;
    let color = outline(mark.color);
    let around = (0..8).map(|step| {
        let turn = step as f32 * std::f32::consts::FRAC_PI_4;
        rune::TextShadow { x: turn.cos() * edge, y: turn.sin() * edge, blur: 0.0, color }
    });
    Some(
        text(words)
            .font(TextStyle::new(size, 600.0).lh(size * LINE))
            .color(ink(app, mark.color))
            .text_shadows(around)
            .absolute(at[0] * scale, at[1] * scale),
    )
}

/// `shown` is how wide the image is on screen.
pub fn toolbar(app: &App, sketch: &Sketch, shown: f32) -> El {
    let c = &app.colors;
    let tools = TOOLS.map(|(tool, icon, label)| {
        let label = t(app, label, &[]);
        Button::icon(icon, label.clone())
            .key(format!("tool-{tool:?}"))
            .size(ButtonSize::Sm)
            .tooltip(label)
            .pressed(sketch.tool == tool)
            .disabled(sketch.saving)
            .on_press(move |app, tx| {
                if let Some(sketch) = self::sketch(app) {
                    sketch.pick(tool);
                }
                tx.focus("viewer", false);
            })
            .build(app)
    });
    let swatches = COLORS.iter().enumerate().map(|(index, (name, hex))| {
        let on = sketch.color == index;
        let name =
            if hex.is_some() { t_in(app, "stroke color", name, &[]) } else { t(app, name, &[]) };
        row()
            .key(format!("color-{index}"))
            .size(24.0, 28.0)
            .center()
            .radius(6.0)
            .fill(if on { c.row_highlight } else { Color::TRANSPARENT })
            .hover_fill(c.row_highlight)
            .role("radio")
            .label(name)
            .checked(on)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 0.0, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Some(sketch) = self::sketch(app) {
                    sketch.pick_color(index);
                }
                tx.animated();
            })
            .child(
                el().size(14.0, 14.0)
                    .radius(7.0)
                    .fill(ink(app, index))
                    .border(1.0, c.text.alpha(0.25)),
            )
    });
    let undo = t(app, "Undo", &[]);
    let undo = Button::icon(Icon::Undo2, undo.clone())
        .key("undo")
        .size(ButtonSize::Sm)
        .tooltip(undo)
        .disabled(!sketch.can_undo())
        .on_press(|app, tx| {
            if let Some(sketch) = self::sketch(app) {
                sketch.undo();
            }
            tx.focus("viewer", false);
        })
        .build(app);
    let cancel = Button::icon(Icon::X, t(app, "Cancel drawing", &[]))
        .key("cancel")
        .size(ButtonSize::Sm)
        .disabled(sketch.saving)
        .on_press(|app, tx| {
            if let Some((_, slot)) = crate::viewer::drawing(app) {
                *slot = None;
            }
            tx.focus("viewer", false);
            tx.animated();
        })
        .build(app);
    let done = Button::new(t(app, "Done", &[]))
        .key("done")
        .primary()
        .size(ButtonSize::Sm)
        .busy(sketch.saving)
        .on_press(move |app, tx| save(app, tx, shown))
        .build(app);
    let bar = row()
        .key("tools")
        .role("toolbar")
        .label(t(app, "Drawing tool", &[]))
        .padding(4.0)
        .gap(2.0)
        .items_center()
        .radius(10.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        // A press between two buttons is not a press on the empty window.
        .on_press(|_: &mut App, _: &mut Tx| {})
        .children(tools)
        .child(row().px(4.0).child(vertical_separator(app, 16.0)))
        .children(swatches)
        .child(row().px(4.0).child(vertical_separator(app, 16.0)))
        .child(undo)
        .child(cancel)
        .child(row().pl(4.0).child(done));
    let failed = sketch.failed.then(|| {
        text(t(app, "The drawing could not be saved. Try again or cancel.", &[]))
            .font(font::SMALL)
            .color(c.error)
            .px(10.0)
            .py(6.0)
            .radius(8.0)
            .fill(c.overlay)
            .border(1.0, c.overlay_border)
            .absolute(0.0, 48.0)
    });
    row().key("bar").w_full().h(56.0).center().child(col().child(bar).children(failed))
}
