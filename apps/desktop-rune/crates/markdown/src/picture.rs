//! A code block as a picture: all of its code on a card, in the app's theme, with room around it.

use rune::{Color, El, SubtreeCaptureOptions, Tx, col, el, row};
use rune_kit::markdown::Markdown;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Toast, take_picture, toast};

use crate::code::{HEADER, lead};
use crate::state::{Block, Mark, State, copied};
use crate::style::{BODY, CODE_FONT, CODE_PAD, RADIUS, code_fill, style};

const KEY: &str = "markdown-picture";
/// The room around the card.
const MARGIN: f32 = 40.0;
/// Lines longer than the most wrap. Around 130 letters.
const WIDTH: [f32; 2] = [320.0, 960.0];
const SCALE: f32 = 2.0;
/// Beyond this many pixels a picture gets less sharp, then is refused.
const PIXELS: f32 = 40_000_000.0;

/// What a block's button takes a picture of.
#[derive(Clone)]
pub struct Shot {
    pub code: String,
    pub language: Option<String>,
    pub title: Option<String>,
}

pub fn copy(app: &mut App, tx: &mut Tx, key: &str, mark: (Mark, Block), shot: Shot) {
    let state = app.get_mut::<State>();
    if state.picture.is_some() {
        return;
    }
    let [w, h] = size(&shot.code);
    let scale = (PIXELS / (w * h)).sqrt().min(SCALE);
    if scale < 1.0 {
        let why = t!(app, "This code is too long for one picture.");
        return failed(app, tx, why);
    }
    state.picture = Some(shot);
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
    let Some(image) = rune::ClipboardImage::from_png(png) else {
        let why = t!(app, "This code is too long for one picture.");
        return failed(app, tx, why);
    };
    let content = rune::ClipboardContent::default().with_image(image);
    tx.copy_rich_then(content, move |app: &mut App, result, tx: &mut Tx| match result {
        Ok(()) => copied(app, &key, mark),
        Err(error) => failed(app, tx, error.to_string()),
    });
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

/// About how large the picture gets, before its scale.
fn size(code: &str) -> [f32; 2] {
    let width = code_width(code);
    let rows =
        |line: &str| (rune::text::measure(line, &[], CODE_FONT, None).0 / width).ceil().max(1.0);
    let rows: f32 = code.lines().map(rows).sum();
    let around = 2.0 * MARGIN;
    [width + 2.0 * CODE_PAD + around, rows * CODE_FONT.line_height + HEADER + 20.0 + around]
}

/// Out of sight, for as long as the picture takes.
pub fn draw(app: &App, shot: &Shot) -> El {
    let c = &app.colors;
    let solid = |color: Color| {
        let [r, g, b, _] = color.premul_srgb(1.0).map(|part| (part * 255.0).round() as u8);
        Color::srgb_u8(r, g, b)
    };
    let width = code_width(&shot.code) + 2.0 * CODE_PAD;
    let head = row().w_full().h(HEADER).px(CODE_PAD).pt(4.0).items_center().child(lead(
        c,
        shot.title.as_deref(),
        shot.language.as_deref(),
    ));
    let code = Markdown::new(fenced(&shot.code, shot.language.as_deref()))
        .selectable(false)
        .code_wrap(|_, _| true)
        .style(style(app, BODY, c.text_prose).prose_width(width))
        .build(&app.kit);
    let card = col()
        .w(width)
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .fill(code_fill(c))
        .child(head)
        .child(col().w_full().pb(8.0).child(code));
    let picture = el().key(KEY).px(MARGIN).py(MARGIN).fill(solid(c.canvas)).child(card);
    el().absolute(-20_000.0, 0.0).a11y_hidden().child(picture)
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
