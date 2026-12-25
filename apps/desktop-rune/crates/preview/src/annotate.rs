//! Marking a part of the page and sending it to the chat with a comment.

use std::sync::Arc;

use rune::image::CropRect;
use rune::{Drag, El, Key, Phase, TextEdit, Tx, col, el, row};
use t3_core::{App, intent};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, text_area};

use crate::capture;
use crate::state::{browser, browser_mut, failed};
use crate::stream::Size;
use crate::surface::Placed;
use crate::web_tabs::{self, PictureFor};

pub const COMMENT: &str = "browser-annotation-comment";
/// A press that hardly moves marks nothing.
const LEAST: f32 = 6.0;
const CARD: f32 = 300.0;

/// In page points, so it stays on the same part of the page when the panel changes size.
#[derive(Default)]
pub struct Annotation {
    from: [f32; 2],
    to: [f32; 2],
    /// The page as it looked when the part was marked.
    frame: Option<Arc<[u8]>>,
    pub request: Option<t3_store::Id>,
    comment: TextEdit,
}

impl Annotation {
    /// Left, top, width and height.
    fn region(&self) -> [f32; 4] {
        let ([ax, ay], [bx, by]) = (self.from, self.to);
        [ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs()]
    }
}

pub fn toggle(app: &mut App, _: &mut Tx) {
    let browser = browser_mut(app);
    browser.annotation = match browser.annotation {
        Some(_) => None,
        None => Some(Annotation::default()),
    };
}

fn mark(app: &mut App, tx: &mut Tx, placed: Placed, page: Size, drag: &Drag) {
    let point = placed.to_page(page, drag.x, drag.y);
    let point = [point[0].clamp(0.0, page.width), point[1].clamp(0.0, page.height)];
    let frame = match drag.phase {
        Phase::Up => browser(app)
            .live
            .as_ref()
            .and_then(|live| live.painter.as_ref())
            .and_then(|painter| painter.sink.latest()),
        _ => None,
    };
    let Some(annotation) = &mut browser_mut(app).annotation else {
        return;
    };
    match drag.phase {
        Phase::Down => {
            (annotation.from, annotation.to, annotation.frame) = (point, point, None);
            annotation.request = None;
        }
        Phase::Move => annotation.to = point,
        Phase::Up => {
            annotation.to = point;
            let [_, _, width, height] = annotation.region();
            if width >= LEAST && height >= LEAST {
                if web_tabs::is_drawn(app) {
                    web_tabs::take_picture(app, PictureFor::Annotation);
                } else {
                    pictured(app, tx, frame);
                }
            }
        }
    }
}

pub fn mark_for_scene(app: &mut App, tx: &mut Tx, from: [f32; 2], to: [f32; 2]) {
    let annotation = Annotation { from, to, ..Annotation::default() };
    browser_mut(app).annotation = Some(annotation);
    if web_tabs::is_drawn(app) {
        web_tabs::take_picture(app, PictureFor::Annotation);
    } else {
        pictured(app, tx, None);
    }
}

pub fn picture_size(app: &App) -> Option<(u32, u32)> {
    let frame = browser(app).annotation.as_ref()?.frame.clone()?;
    crate::frames::decode(frame).ok().map(|(width, height, _)| (width, height))
}

/// The page as it looks with the part marked, which the comment waits for.
pub fn pictured(app: &mut App, tx: &mut Tx, frame: Option<Arc<[u8]>>) {
    if let Some(annotation) = &mut browser_mut(app).annotation {
        annotation.frame = frame;
        tx.focus_when_shown(COMMENT, false);
    }
}

fn submit(app: &mut App, _: &mut Tx) {
    let page = web_tabs::page_size(app)
        .or_else(|| browser(app).live.as_ref().and_then(|live| live.viewport));
    let (Some(thread), Some(page)) = (browser(app).shown.clone(), page) else {
        return;
    };
    let (address, title) = browser(app).tab().map_or((String::new(), None), |tab| {
        let url = crate::address::without_credentials(tab.url().unwrap_or_default());
        (url, tab.title().map(str::to_owned))
    });
    if browser(app).annotation.as_ref().is_none_or(|annotation| annotation.frame.is_none()) {
        return;
    }
    let Some(annotation) = browser_mut(app).annotation.take() else {
        return;
    };
    let Some(frame) = annotation.frame.clone() else {
        return;
    };
    let region = annotation.region();
    let id = format!("annotation-{}", t3_prefs::now_ms());
    let comment = annotation.comment.text.trim();
    let body = body(&id, &address, title.as_deref(), comment, region);
    let label = if comment.is_empty() {
        title.unwrap_or_else(|| crate::address::host(&address))
    } else {
        comment.lines().next().unwrap_or_default().chars().take(60).collect()
    };
    let Some(handle) = app.handle.clone() else {
        return;
    };
    std::thread::spawn(move || {
        let crop = crate::frames::decode(frame.clone())
            .map(|(width, height, _)| pixels(region, page, width, height));
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let crop = match crop {
                Ok(crop) => crop,
                Err(why) => return failed(app, tx, "Unable to capture screenshot", &why),
            };
            capture::save_png(app, frame, Some(crop), move |app, tx, saved| match saved {
                Ok(path) => {
                    let paths = vec![path];
                    app.emit(tx, intent::AttachFiles { thread: thread.clone(), paths });
                    app.emit(tx, intent::AddContext { thread, label, body });
                }
                Err(why) => failed(app, tx, "Unable to capture screenshot", &why.to_string()),
            });
        });
    });
}

/// The form `packages/shared/src/composerContextLegacy.ts` reads back.
fn body(id: &str, url: &str, title: Option<&str>, comment: &str, region: [f32; 4]) -> String {
    let page = title.map_or_else(|| url.to_owned(), |title| format!("{title} ({url})"));
    let [x, y, width, height] = region.map(f32::round);
    let comment = if comment.is_empty() { String::new() } else { format!("Comment: {comment}\n") };
    format!(
        "Preview annotation:\nId: {id}\nPage: {page}\n{comment}\
         Targets: 1 region at x={x} y={y}, {width}x{height} CSS pixels\n\
         The attached screenshot is the annotated preview crop."
    )
}

/// The marked part in the picture's own pixels, with a little of what is around it.
fn pixels([x, y, w, h]: [f32; 4], page: Size, width: u32, height: u32) -> CropRect {
    const AROUND: f32 = 16.0;
    let scale = [width as f32 / page.width.max(1.0), height as f32 / page.height.max(1.0)];
    let left = (((x - AROUND) * scale[0]).max(0.0) as u32).min(width.saturating_sub(1));
    let top = (((y - AROUND) * scale[1]).max(0.0) as u32).min(height.saturating_sub(1));
    let right = (((x + w + AROUND) * scale[0]).ceil() as u32).clamp(left + 1, width.max(left + 1));
    let bottom = (((y + h + AROUND) * scale[1]).ceil() as u32).clamp(top + 1, height.max(top + 1));
    CropRect::new(left, top, right - left, bottom - top)
}

/// Covers the page while marking, so the page gets none of the presses.
pub fn overlay(app: &App, annotation: &Annotation, placed: Placed, page: Size) -> El {
    let c = &app.colors;
    let room = browser(app).room;
    let cover = el()
        .key("browser-annotation")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .cursor(rune::Cursor::Crosshair)
        // A page in a web view gets the presses wherever nothing is drawn over it.
        .fill(c.canvas.alpha(0.01))
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
            mark(app, tx, placed, page, drag);
        });
    let region @ [_, _, width, height] = annotation.region();
    if width < 1.0 && height < 1.0 {
        return cover;
    }
    let [x, y] = placed.to_room(page, region[0], region[1]);
    let size = placed.scale(page);
    let (width, height) = (width * size[0], height * size[1]);
    let marked = el()
        .key("region")
        .absolute(x, y)
        .size(width, height)
        .radius(4.0)
        .border(2.0, c.accent)
        .fill(c.accent.alpha(0.1));
    let cover = cover.child(marked);
    if annotation.frame.is_none() {
        return cover;
    }
    let card_width = CARD.min(room[0] - 16.0);
    let below = y + height + 8.0;
    let top = if below + 96.0 > room[1] { (y - 104.0).max(8.0) } else { below };
    cover.child(
        card(app, annotation)
            .absolute(x.min(room[0] - card_width - 8.0).max(8.0), top)
            .w(card_width),
    )
}

fn card(app: &App, annotation: &Annotation) -> El {
    let c = &app.colors;
    let hint = t(app, "Describe the change…", &[]);
    let field = text_area(&annotation.comment, hint.clone(), 1, 4)
        .placeholder(hint)
        .on_edit_opt(|app: &mut App| {
            browser_mut(app).annotation.as_mut().map(|annotation| &mut annotation.comment)
        })
        .on_key_preview(|app: &mut App, event, tx| match event.key {
            Key::Enter if !event.mods.shift => {
                submit(app, tx);
                true
            }
            Key::Escape => {
                browser_mut(app).annotation = None;
                true
            }
            _ => false,
        })
        .build(&app.kit);
    let cancel = Button::new(t(app, "Cancel", &[]))
        .key("cancel")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .on_press(toggle)
        .build(app);
    let send = Button::new(t(app, "Attach to chat", &[]))
        .key("send")
        .lead(Icon::MessageSquarePlus)
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Xs)
        .on_press(submit)
        .build(app);
    col()
        .key("card")
        .padding(8.0)
        .gap(8.0)
        .radius(10.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .on_press(|_: &mut App, _: &mut Tx| {})
        .child(el().key(COMMENT).w_full().child(field))
        .child(row().gap(6.0).justify_end().child(cancel).child(send))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_scales_to_the_picture_and_stays_inside_it() {
        let page = Size { width: 400.0, height: 300.0 };
        let crop = pixels([100.0, 50.0, 40.0, 20.0], page, 800, 600);
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (168, 68, 144, 104));
        let edge = pixels([390.0, 290.0, 10.0, 10.0], page, 800, 600);
        assert_eq!((edge.x + edge.width, edge.y + edge.height), (800, 600));
    }
}
