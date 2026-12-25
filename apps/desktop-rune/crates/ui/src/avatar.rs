use rune::{Color, El, Pixels, SurfaceFit, TextStyle, el, row, text};
use t3_core::App;

use crate::icons::{Icon, icon, lucide};
use crate::rgb;

/// A person's picture, or the first letter of their name while there is none.
pub fn avatar(app: &App, name: &str, picture: Option<&Pixels>, size: f32) -> El {
    let c = &app.colors;
    let tile = row().size(size, size).radius(size / 2.0).center().role("img").label(name);
    if let Some(picture) = picture {
        return tile.pixels_fit(picture, SurfaceFit::Fill);
    }
    let letter = name.trim().chars().next().unwrap_or('?').to_uppercase().to_string();
    let style = TextStyle::new((size * 0.45).max(8.0), 600.0);
    tile.fill(c.border).child(text(letter).font(style).color(c.text_muted))
}

/// How a project is drawn. The first three are what a person can pick; `Favicon` is the picture
/// found in the repository.
#[derive(Clone, Debug)]
pub enum ProjectMark {
    Monogram {
        text: String,
        color: Option<String>,
    },
    Emoji(String),
    /// A Lucide icon by its saved name.
    Icon {
        name: String,
        color: Option<String>,
    },
    Favicon(Pixels),
}

/// A project's icon. Without a mark it is a monogram and colour made from its name.
pub fn project_icon(app: &App, title: &str, mark: Option<&ProjectMark>, size: f32) -> El {
    let own = || project_color(title);
    let tint =
        |color: &Option<String>| color.as_deref().and_then(palette_color).unwrap_or_else(own);
    match mark {
        Some(ProjectMark::Favicon(picture)) => {
            el().size(size, size).radius(size * 0.25).pixels_fit(picture, SurfaceFit::Fit)
        }
        Some(ProjectMark::Emoji(emoji)) => {
            let style = TextStyle::new(size * 0.8, 400.0).lh(size);
            row().size(size, size).center().child(text(emoji.clone()).font(style))
        }
        Some(ProjectMark::Icon { name, color }) => match lucide(name) {
            Some(glyph) => rune::icon(glyph, size).color(tint(color)).a11y_hidden(),
            None => icon(Icon::FolderCode, size).color(app.colors.text_muted),
        },
        Some(ProjectMark::Monogram { text, color }) => monogram_tile(text, tint(color), size),
        None => monogram_tile(&monogram(title), own(), size),
    }
}

fn monogram_tile(letters: &str, color: Color, size: f32) -> El {
    let style = TextStyle::new(size * 8.25 / 16.0, 700.0).lh(size).mono();
    row()
        .size(size, size)
        .radius(size * 0.25)
        .center()
        .fill(color.alpha(0.14))
        .child(text(letters.to_owned()).font(style).color(color))
}

/// Names and hues in the order the web app picks from, so both give a project the same colour.
const PALETTE: [(&str, u32, u32); 18] = [
    ("gray", 0x99a1af, 0x6a7282),
    ("red", 0xff6467, 0xfb2c36),
    ("orange", 0xff8904, 0xff6900),
    ("amber", 0xffb900, 0xfe9a00),
    ("yellow", 0xfdc700, 0xf0b100),
    ("lime", 0x9ae600, 0x7ccf00),
    ("green", 0x05df72, 0x00c950),
    ("emerald", 0x00d492, 0x00bc7d),
    ("teal", 0x00d5be, 0x00bba7),
    ("cyan", 0x00d3f2, 0x00b8db),
    ("sky", 0x00bcff, 0x00a6f4),
    ("blue", 0x51a2ff, 0x2b7fff),
    ("indigo", 0x7c86ff, 0x615fff),
    ("violet", 0xa684ff, 0x8e51ff),
    ("purple", 0xc27aff, 0xad46ff),
    ("fuchsia", 0xed6aff, 0xe12afb),
    ("pink", 0xfb64b6, 0xf6339a),
    ("rose", 0xff637e, 0xff2056),
];

/// A saved colour name (`emerald`) as it is drawn on black.
pub fn palette_color(name: &str) -> Option<Color> {
    PALETTE.iter().find(|(known, ..)| *known == name).map(|(_, color, _)| rgb(*color))
}

/// Every colour a person can pick, as `(name, swatch)`.
pub fn palette() -> impl Iterator<Item = (&'static str, Color)> {
    PALETTE.iter().map(|(name, _, swatch)| (*name, rgb(*swatch)))
}

/// The colour a project gets from its name.
pub fn project_color(title: &str) -> Color {
    let name = title.trim().to_lowercase();
    let seed = if name.is_empty() { "project" } else { &name };
    let index = seed.chars().fold(0, |at, c| (at * 31 + c as usize) % PALETTE.len());
    rgb(PALETTE[index].1)
}

/// The one or two letters a project gets from its name.
pub fn monogram(title: &str) -> String {
    let words: Vec<&str> =
        title.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let Some(first) = words.first().and_then(|word| word.chars().next()) else {
        return "PR".into();
    };
    // Han, kana and hangul fill the tile alone.
    if matches!(first as u32, 0x1100..=0x11ff | 0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af)
    {
        return first.to_string();
    }
    let digit = words[0].chars().skip(1).find(char::is_ascii_digit);
    let second = digit
        .or_else(|| words.last().filter(|_| words.len() > 1).and_then(|word| word.chars().next()))
        .or_else(|| words[0].chars().last())
        .unwrap_or(first);
    [first, second].iter().flat_map(|c| c.to_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monograms_follow_the_web_app() {
        assert_eq!(monogram("t3code"), "T3");
        assert_eq!(monogram("Desktop Rune app"), "DA");
        assert_eq!(monogram("atom"), "AM");
        assert_eq!(monogram("  "), "PR");
        assert_eq!(monogram("日本"), "日");
    }
}
