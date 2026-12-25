//! The colours programs ask for.

use alacritty_terminal::term::color::Colors as Overrides;
use alacritty_terminal::vte::ansi::{Color as Ansi, NamedColor, Rgb};
use rune::Color;

/// The same sixteen the web terminal uses.
const ANSI: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xe5e5e5, 0x666666,
    0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xe5e5e5,
];

const DIM: f32 = 0.5;

/// The theme's own colours, for cells that name none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub text: Color,
    pub background: Color,
    pub cursor: Color,
    pub selection: Color,
    pub found: Color,
    pub link: Color,
}

fn indexed(index: u8) -> u32 {
    let level = |step: u32| if step == 0 { 0 } else { 55 + step * 40 };
    match u32::from(index) {
        base @ 0..16 => ANSI[base as usize],
        cube @ 16..232 => {
            let cube = cube - 16;
            level(cube / 36) << 16 | level(cube / 6 % 6) << 8 | level(cube % 6)
        }
        grey => (8 + (grey - 232) * 10) * 0x010101,
    }
}

fn rgb(Rgb { r, g, b }: Rgb) -> Color {
    Color::srgb_u8(r, g, b)
}

impl Theme {
    pub fn resolve(&self, color: Ansi, overrides: &Overrides) -> Color {
        match color {
            Ansi::Spec(color) => rgb(color),
            Ansi::Indexed(index) => {
                overrides[usize::from(index)].map_or_else(|| Color::srgb(indexed(index)), rgb)
            }
            Ansi::Named(name) => {
                if let Some(color) = overrides[name] {
                    return rgb(color);
                }
                match name {
                    NamedColor::Background => self.background,
                    NamedColor::Cursor => self.cursor,
                    NamedColor::Foreground | NamedColor::BrightForeground => self.text,
                    NamedColor::DimForeground => self.text.alpha(DIM),
                    NamedColor::DimBlack
                    | NamedColor::DimRed
                    | NamedColor::DimGreen
                    | NamedColor::DimYellow
                    | NamedColor::DimBlue
                    | NamedColor::DimMagenta
                    | NamedColor::DimCyan
                    | NamedColor::DimWhite => {
                        let base = name as usize - NamedColor::DimBlack as usize;
                        Color::srgb(ANSI[base]).alpha(DIM)
                    }
                    name => Color::srgb(ANSI[name as usize]),
                }
            }
        }
    }

    pub fn dim(color: Color) -> Color {
        color.alpha(DIM)
    }

    /// What a program that asks for a colour (OSC 4, 10, 11 and 12) is told.
    pub fn answer(&self, index: usize, overrides: &Overrides) -> Rgb {
        if let Some(color) =
            (index < alacritty_terminal::term::color::COUNT).then(|| overrides[index]).flatten()
        {
            return color;
        }
        let own = |color: Color| {
            let [r, g, b, _] =
                color.premul_srgb(1.0).map(|channel| (channel * 255.0).round() as u8);
            Rgb { r, g, b }
        };
        match index {
            0..256 => {
                let [_, r, g, b] = indexed(index as u8).to_be_bytes();
                Rgb { r, g, b }
            }
            index if index == NamedColor::Background as usize => own(self.background),
            index if index == NamedColor::Cursor as usize => own(self.cursor),
            _ => own(self.text),
        }
    }
}
