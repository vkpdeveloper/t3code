//! A code block or a table as a picture: all of it, in the app's theme, with room around it.

use std::rc::Rc;

use rune::{Color, El, SubtreeCaptureOptions, Tx, col, el, row};
use rune_kit::markdown::Markdown;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Toast, take_picture, toast};

use crate::code::{HEADER, lead};
use crate::state::{Block, Mark, State, copied};
use crate::style::{BODY, CODE_FONT, CODE_PAD, RADIUS, code_fill, style};
use crate::view::{Look, dress};

const KEY: &str = "markdown-picture";
/// The room around it.
const MARGIN: f32 = 40.0;
/// Lines longer than the most wrap. Around 130 letters.
const WIDTH: [f32; 2] = [320.0, 960.0];
/// A table with many columns may be wider than [`WIDTH`], as its columns do not get narrower than this.
const COLUMN: f32 = 144.0;
const SCALE: f32 = 2.0;
/// Beyond this many pixels a picture gets less sharp, then is refused.
const PIXELS: f32 = 40_000_000.0;
/// The longest side a picture can have.
const SIDE: f32 = 16_000.0;

/// What a button takes a picture of.
#[derive(Clone)]
pub enum Shot {
    Code { code: String, language: Option<String>, title: Option<String> },
    Table { source: String, look: Rc<Look> },
}

pub fn copy(app: &mut App, tx: &mut Tx, key: &str, mark: (Mark, Block), shot: Shot) {
    if app.get::<State>().picture.is_some() {
        return;
    }
    let [w, h] = match &shot {
        Shot::Code { code, .. } => code_size(code),
        Shot::Table { source, look } => table_size(app, source, look),
    };
    let [w, h] = [w + 2.0 * MARGIN, h + 2.0 * MARGIN];
    let scale = (PIXELS / (w * h)).sqrt().min(SIDE / w.max(h)).min(SCALE);
    if scale < 1.0 {
        return too_long(app, tx);
    }
    app.get_mut::<State>().picture = Some(shot);
    let key = key.to_owned();
    // Taken from the next frame, the first that holds the card.
    let options = SubtreeCaptureOptions::new().scale(scale);
    take_picture(app, tx, KEY, options, move |app, taken, tx| {
        app.get_mut::<State>().picture = None;
        match (taken, app.handle.clone()) {
            (Ok(pixels), Some(handle)) => {
                let started = rune::task::spawn("markdown-picture", move || {
                    let png = pixels.to_png().map_err(|error| error.to_string());
                    handle.update(move |app: &mut App, tx: &mut Tx| match png {
                        Ok(png) => put(app, tx, png, key, mark),
                        Err(why) => failed(app, tx, why),
                    });
                });
                if let Err(error) = started {
                    failed(app, tx, error.to_string());
                }
            }
            (Err(why), _) => failed(app, tx, why),
            (_, None) => {}
        }
    });
}

fn put(app: &mut App, tx: &mut Tx, png: Vec<u8>, key: String, mark: (Mark, Block)) {
    let Some(image) = rune::ClipboardImage::from_png(png) else { return too_long(app, tx) };
    let content = rune::ClipboardContent::default().with_image(image);
    tx.copy_rich_then(content, move |app: &mut App, result, tx: &mut Tx| match result {
        Ok(()) => copied(app, &key, mark),
        Err(error) => failed(app, tx, error.to_string()),
    });
}

fn too_long(app: &mut App, tx: &mut Tx) {
    let why = t!(app, "This is too long for one picture.");
    failed(app, tx, why);
}

fn failed(app: &mut App, tx: &mut Tx, why: String) {
    let title = t!(app, "Could not copy image");
    toast(app, tx, Toast::error(title).description(why));
}

/// The width of the code itself.
fn code_width(code: &str) -> f32 {
    let line = |line: &str| rune::text::measure(line, &[], CODE_FONT, None).0;
    let widest = code.lines().map(line).fold(0.0, f32::max);
    (widest.ceil() + 1.0).clamp(WIDTH[0], WIDTH[1])
}

/// About how large the card gets.
fn code_size(code: &str) -> [f32; 2] {
    let width = code_width(code);
    let rows =
        |line: &str| (rune::text::measure(line, &[], CODE_FONT, None).0 / width).ceil().max(1.0);
    let rows: f32 = code.lines().map(rows).sum();
    [width + 2.0 * CODE_PAD, rows * CODE_FONT.line_height + HEADER + 20.0]
}

/// Has no cache key on purpose: a picture is drawn once, and nothing should be kept of it.
fn table(source: &str, look: &Rc<Look>) -> Markdown {
    dress(Markdown::new(source), look).selectable(false).wrap_anywhere(true)
}

/// Every column on one line where there is room for that, and about how tall that makes it.
fn table_size(app: &App, source: &str, look: &Rc<Look>) -> [f32; 2] {
    let style = style(app, BODY, app.colors.text_prose);
    let Some(plan) = table(source, look).table_plan(0, &style) else { return WIDTH };
    let most = WIDTH[1].max(plan.column_widths().len() as f32 * COLUMN);
    let width = plan.content_width().ceil().clamp(WIDTH[0], most);
    let rows = (0..plan.body_row_count()).map(|row| plan.estimate_row_height(row, width));
    [width, HEADER + rows.sum::<f32>()]
}

/// Out of sight, for as long as the picture takes.
pub fn draw(app: &App, shot: &Shot) -> El {
    let solid = |color: Color| {
        let [r, g, b, _] = color.premul_srgb(1.0).map(|part| (part * 255.0).round() as u8);
        Color::srgb_u8(r, g, b)
    };
    let shown = match shot {
        Shot::Code { code, language, title } => {
            code_card(app, code, language.as_deref(), title.as_deref())
        }
        Shot::Table { source, look } => {
            let [width, _] = table_size(app, source, look);
            let style = style(app, BODY, app.colors.text_prose).prose_width(width);
            col().w(width).child(table(source, look).style(style).build(&app.kit))
        }
    };
    let picture = el().key(KEY).px(MARGIN).py(MARGIN).fill(solid(app.colors.canvas)).child(shown);
    // Without a key of its own it would take over from the menu that is fading out, half gone.
    el().key("markdown-pictured").absolute(-20_000.0, 0.0).a11y_hidden().child(picture)
}

fn code_card(app: &App, code: &str, language: Option<&str>, title: Option<&str>) -> El {
    let c = &app.colors;
    let width = code_width(code) + 2.0 * CODE_PAD;
    let head = row().w_full().h(HEADER).px(CODE_PAD).pt(4.0).items_center();
    let code = Markdown::new(fenced(code, language))
        .selectable(false)
        .code_wrap(|_, _| true)
        .style(style(app, BODY, c.text_prose).prose_width(width))
        .build(&app.kit);
    col()
        .w(width)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(code_fill(c))
        .child(head.child(lead(c, title, language)))
        .child(col().w_full().pb(8.0).child(code))
}

/// The code between fences longer than any it holds.
fn fenced(code: &str, language: Option<&str>) -> String {
    let longest = code.split(|letter| letter != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{}\n{}\n{fence}", language.unwrap_or_default(), code.trim_end_matches('\n'))
}

#[cfg(test)]
mod tests {
    use super::fenced;

    #[test]
    fn code_with_fences_of_its_own_stays_one_block() {
        assert_eq!(fenced("a\n", Some("rust")), "```rust\na\n```");
        assert_eq!(fenced("```js\nb\n```", None), "````\n```js\nb\n```\n````");
    }
}
