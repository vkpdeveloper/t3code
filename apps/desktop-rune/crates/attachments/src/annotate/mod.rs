//! Drawing on an attached image: freehand, arrows, boxes and labels.

mod marks;
mod view;

use rune::{Drag, Key, KeyEvent, Phase, SubtreeCaptureOptions, TextEdit, Tx};
use t3_core::App;

use crate::image::{self, Picture};
use crate::intake;
use crate::model::Attachments;
use crate::viewer::{self, Content};
use marks::{Figure, Mark, Point, text_size};
pub use view::{canvas, toolbar};

/// The layer that is captured when the drawing is saved.
const MARKS: &str = "attachment-marks";
const LABEL_FIELD: &str = "attachment-label";
/// Sizes on screen; what is stored is scaled to the image.
const STROKE: f32 = 4.0;
const LABEL_SIZE: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Draw,
    Arrow,
    Frame,
    Text,
    Erase,
}

pub struct Sketch {
    tool: Tool,
    color: usize,
    marks: Vec<Mark>,
    /// What `marks` was before each change.
    undo: Vec<Vec<Mark>>,
    live: Option<Mark>,
    label: Option<Label>,
    saving: bool,
    failed: bool,
}

struct Label {
    at: Point,
    size: f32,
    /// The width of the image, which a long label moves left to stay on.
    room: f32,
    edit: TextEdit,
}

impl Sketch {
    fn new() -> Self {
        Self {
            tool: Tool::Draw,
            color: 0,
            marks: Vec::new(),
            undo: Vec::new(),
            live: None,
            label: None,
            saving: false,
            failed: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.saving || self.live.is_some() || self.label_mark().is_some() || !self.marks.is_empty()
    }

    fn commit(&mut self, marks: Vec<Mark>) {
        self.undo.push(std::mem::replace(&mut self.marks, marks));
        self.failed = false;
    }

    fn add(&mut self, mark: Mark) {
        if !mark.figure.is_stray() {
            let mut marks = self.marks.clone();
            marks.push(mark);
            self.commit(marks);
        }
    }

    fn label_mark(&self) -> Option<Mark> {
        let label = self.label.as_ref()?;
        let text = label.edit.text.trim().to_owned();
        let left = label.at[0].min(label.room - text_size(&text, label.size)[0]).max(0.0);
        let figure = Figure::Text { at: [left, label.at[1]], size: label.size, text };
        (!figure.is_stray()).then_some(Mark { color: self.color, figure })
    }

    fn finish_label(&mut self) {
        let mark = self.label_mark();
        self.label = None;
        if let Some(mark) = mark {
            self.add(mark);
        }
    }

    fn pick(&mut self, tool: Tool) {
        self.finish_label();
        self.tool = tool;
    }

    fn pick_color(&mut self, color: usize) {
        self.color = color;
        if self.tool == Tool::Erase {
            self.tool = Tool::Draw;
        }
    }

    fn can_undo(&self) -> bool {
        !self.saving && (self.label.is_some() || !self.undo.is_empty())
    }

    fn undo(&mut self) {
        if self.saving || self.label.take().is_some() {
            return;
        }
        if let Some(before) = self.undo.pop() {
            self.marks = before;
        }
    }

    fn erase(&mut self, p: Point) {
        if let Some(index) = self.marks.iter().rposition(|mark| mark.figure.is_at(p)) {
            let mut marks = self.marks.clone();
            marks.remove(index);
            self.commit(marks);
        }
    }

    /// `p` is in image pixels, `scale` is image pixels to a view point.
    fn press(&mut self, p: Point, scale: f32, image: (u32, u32)) {
        let width = STROKE * scale;
        let figure = match self.tool {
            Tool::Draw => Figure::Draw { points: vec![p], width },
            Tool::Arrow => Figure::Arrow { from: p, to: p, width },
            Tool::Frame => Figure::Frame { from: p, to: p, width },
            Tool::Erase => return self.erase(p),
            Tool::Text => {
                self.finish_label();
                let size = (LABEL_SIZE * scale).min(image.1 as f32 / marks::LINE);
                let top = (image.1 as f32 - size * marks::LINE).max(0.0);
                let at = [p[0], (p[1] - size * marks::LINE / 2.0).clamp(0.0, top)];
                self.label =
                    Some(Label { at, size, room: image.0 as f32, edit: TextEdit::new("") });
                return;
            }
        };
        self.live = Some(Mark { color: self.color, figure });
    }
}

fn sketch(app: &mut App) -> Option<&mut Sketch> {
    viewer::drawing(app)?.1.as_deref_mut()
}

/// The label being typed. The field asks for it even as it goes away.
fn label_text(app: &mut App) -> &mut TextEdit {
    let Attachments { viewer, no_label, .. } = app.get_mut::<Attachments>();
    match viewer.as_mut().map(|viewer| &mut viewer.content) {
        Some(Content::Image { sketch: Some(sketch), .. }) => {
            sketch.label.as_mut().map_or(no_label, |label| &mut label.edit)
        }
        _ => no_label,
    }
}

/// Turns the open image into something to draw on.
pub fn start(app: &mut App, tx: &mut Tx) {
    if let Some((_, sketch)) = viewer::drawing(app) {
        *sketch = Some(Box::new(Sketch::new()));
        tx.focus("viewer", false);
        tx.animated();
    }
}

/// Escape: gives up the label being typed, then the drawing. False when there is neither.
pub fn step_back(app: &mut App) -> bool {
    let Some((_, slot)) = viewer::drawing(app) else { return false };
    let Some(sketch) = slot else { return false };
    if !sketch.saving && sketch.label.take().is_none() {
        *slot = None;
    }
    true
}

fn pointer(app: &mut App, drag: &Drag, tx: &mut Tx) {
    let Some((pixels, Some(sketch))) = viewer::drawing(app) else { return };
    if sketch.saving {
        return;
    }
    let image = pixels.size();
    let scale = image.0 as f32 / drag.w.max(1.0);
    let inside = |value: f32, most: u32| (value * scale).clamp(0.0, most as f32);
    let p = [inside(drag.x, image.0), inside(drag.y, image.1)];
    match drag.phase {
        Phase::Down => {
            sketch.press(p, scale, image);
            if sketch.label.is_some() {
                tx.focus_when_shown(LABEL_FIELD, false);
            } else {
                tx.focus("viewer", false);
            }
        }
        Phase::Move => {
            if let Some(live) = &mut sketch.live {
                live.figure.extend(p);
            }
        }
        Phase::Up => {
            if let Some(mut live) = sketch.live.take()
                && !drag.cancelled()
            {
                live.figure.extend(p);
                sketch.add(live);
            }
        }
    }
    tx.animated();
}

pub fn on_key(app: &mut App, key: &KeyEvent, tx: &mut Tx, shown: f32) -> bool {
    let Some(sketch) = sketch(app) else { return false };
    if key.is_command('z') && !key.mods.shift {
        sketch.undo();
        tx.animated();
        return true;
    }
    if key.mods.cmd || key.mods.ctrl || key.mods.alt || sketch.label.is_some() {
        return false;
    }
    match &key.key {
        Key::Enter => save(app, tx, shown),
        Key::Text(typed) => {
            let tool = match typed.to_lowercase().as_str() {
                "d" => Tool::Draw,
                "a" => Tool::Arrow,
                "b" => Tool::Frame,
                "t" => Tool::Text,
                "e" => Tool::Erase,
                _ => return false,
            };
            sketch.pick(tool);
        }
        _ => return false,
    }
    tx.animated();
    true
}

/// Draws the marks into the image at its full size and uploads the result in its place. `shown`
/// is how wide the image is on screen.
fn save(app: &mut App, tx: &mut Tx, shown: f32) {
    let Some((pixels, slot)) = viewer::drawing(app) else { return };
    let width = pixels.size().0;
    let Some(sketch) = slot else { return };
    if sketch.saving {
        return;
    }
    sketch.finish_label();
    tx.animated();
    if sketch.marks.is_empty() {
        *slot = None;
        return;
    }
    sketch.saving = true;
    sketch.failed = false;
    let options = SubtreeCaptureOptions::new().scale(width as f32 / shown);
    tx.capture_subtree_with(
        MARKS,
        options,
        |app: &mut App, captured, tx: &mut Tx| match captured {
            Ok(marks) => flatten(app, tx, marks),
            Err(_) => failed(app, tx),
        },
    );
}

fn flatten(app: &mut App, tx: &mut Tx, marks: rune::Pixels) {
    let state = app.get::<Attachments>();
    let Some(viewer) = &state.viewer else { return };
    let Content::Image { pixels, .. } = &viewer.content else { return };
    let mime = state.item(&viewer.thread, viewer.key).map(|item| match item.mime.as_str() {
        image::JPEG => image::JPEG,
        image::WEBP => image::WEBP,
        _ => image::PNG,
    });
    let (Some(mime), Some(handle)) = (mime, app.handle.clone()) else { return failed(app, tx) };
    let (thread, key, under) = (viewer.thread.clone(), viewer.key, pixels.clone());
    let started = rune::task::spawn("attachments-draw", move || {
        let picture = |pixels: &rune::Pixels| {
            pixels.to_rgba().map(|(width, height, rgba)| Picture { width, height, rgba })
        };
        let drawn = picture(&under).zip(picture(&marks)).and_then(|(mut under, marks)| {
            image::compose(&mut under, &marks);
            let (bytes, mime) = image::encode(&under, mime)?;
            Some((bytes, mime, under.shrunk(256), under))
        });
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let Some((bytes, mime, thumb, picture)) = drawn else { return failed(app, tx) };
            if let Some(viewer) = &mut app.get_mut::<Attachments>().viewer
                && viewer.key == key
            {
                viewer.content = Content::Image { pixels: picture.pixels(), sketch: None };
            }
            intake::replace(app, tx, &thread, key, bytes.into(), mime, thumb);
            tx.animated();
        });
    });
    if started.is_err() {
        failed(app, tx);
    }
}

fn failed(app: &mut App, tx: &mut Tx) {
    if let Some(sketch) = sketch(app) {
        sketch.saving = false;
        sketch.failed = true;
        tx.animated();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: (u32, u32) = (1000, 500);

    fn arrow(sketch: &mut Sketch, y: f32) {
        sketch.pick(Tool::Arrow);
        sketch.press([10.0, y], 2.0, IMAGE);
        let mut live = sketch.live.take().unwrap();
        live.figure.extend([300.0, y]);
        sketch.add(live);
    }

    #[test]
    fn undo_steps_back_through_erasing_too() {
        let mut sketch = Sketch::new();
        arrow(&mut sketch, 50.0);
        arrow(&mut sketch, 200.0);
        sketch.pick(Tool::Erase);
        sketch.press([100.0, 52.0], 2.0, IMAGE);
        assert_eq!(sketch.marks.len(), 1);
        sketch.undo();
        assert_eq!(sketch.marks.len(), 2);
        sketch.undo();
        sketch.undo();
        assert!(sketch.marks.is_empty() && !sketch.can_undo() && !sketch.is_dirty());
    }

    #[test]
    fn a_label_is_kept_when_the_tool_changes_and_dropped_by_undo() {
        let mut sketch = Sketch::new();
        sketch.pick(Tool::Text);
        sketch.press([990.0, 499.0], 2.0, IMAGE);
        sketch.label.as_mut().unwrap().edit = TextEdit::new("Here");
        let mark = sketch.label_mark().unwrap();
        let Figure::Text { at, size, .. } = mark.figure else { panic!("not a label") };
        assert!(at[0] + text_size("Here", size)[0] <= 1000.0 && at[1] + size <= 500.0);
        sketch.pick(Tool::Draw);
        assert_eq!(sketch.marks.len(), 1);
        sketch.pick(Tool::Text);
        sketch.press([5.0, 5.0], 2.0, IMAGE);
        sketch.undo();
        assert_eq!((sketch.marks.len(), sketch.label.is_none()), (1, true));
    }
}
