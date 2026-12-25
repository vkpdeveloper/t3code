//! The accent colour of an account.

use std::rc::Rc;

use rune::{Color, Drag, El, Phase, TextEdit, Tx, col, el, row};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, FieldSize, Placement, Popover, close, font, input, rgb};

/// The colour being picked, from opening the picker until it closes.
#[derive(Default)]
pub struct Picking {
    key: String,
    hue: f32,
    saturation: f32,
    value: f32,
    hex: TextEdit,
}

impl Picking {
    fn of(key: &str, hex: Option<&str>) -> Self {
        let (hue, saturation, value) = to_hsv(hex.and_then(parse).unwrap_or(0x3B82F6));
        let hex = TextEdit::new(hex.unwrap_or_default());
        Self { key: key.into(), hue, saturation, value, hex }
    }

    fn color(&self) -> u32 {
        from_hsv(self.hue, self.saturation, self.value)
    }

    fn retype(&mut self) {
        self.hex = TextEdit::new(format!("#{:06x}", self.color()));
    }
}

/// `#rrggbb`, or nothing for anything else.
pub fn parse(hex: &str) -> Option<u32> {
    let digits = hex.trim().strip_prefix('#')?;
    (digits.len() == 6).then(|| u32::from_str_radix(digits, 16).ok()).flatten()
}

fn from_hsv(hue: f32, saturation: f32, value: f32) -> u32 {
    let channel = |offset: f32| {
        let k = (offset + hue / 60.0) % 6.0;
        let level = value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0);
        (level * 255.0).round() as u32
    };
    channel(5.0) << 16 | channel(3.0) << 8 | channel(1.0)
}

fn to_hsv(color: u32) -> (f32, f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32 / 255.0);
    let high = r.max(g).max(b);
    let span = high - r.min(g).min(b);
    let hue = match span {
        0.0 => 0.0,
        _ if high == r => 60.0 * ((g - b) / span).rem_euclid(6.0),
        _ if high == g => 60.0 * ((b - r) / span + 2.0),
        _ => 60.0 * ((r - g) / span + 4.0),
    };
    (hue, if high == 0.0 { 0.0 } else { span / high }, high)
}

type Save = Rc<dyn Fn(&mut App, &mut Tx, Option<String>)>;

/// The swatch that opens the picker. `save` gets `None` when the colour is cleared.
pub fn picker(
    app: &App,
    key: &str,
    current: Option<&str>,
    save: impl Fn(&mut App, &mut Tx, Option<String>) + 'static,
) -> El {
    let c = &app.colors;
    let save: Save = Rc::new(save);
    let shown = current.and_then(parse).map(rgb);
    let swatch = el().w(16.0).h(16.0).radius(5.0);
    let swatch = match shown {
        Some(color) => swatch.fill(color),
        None => swatch.border(1.0, c.border),
    };
    let label = t!(app, if shown.is_some() { "Accent color" } else { "Add color" });
    let trigger = row()
        .w(32.0)
        .h(32.0)
        .center()
        .radius(8.0)
        .hover_fill(c.row_hover)
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(label.clone())
        .help(label.clone())
        .child(swatch);
    let (id, start) = (key.to_owned(), current.map(str::to_owned));
    let begin = move |app: &mut App, _: &mut Tx| {
        *app.get_mut::<Picking>() = Picking::of(&id, start.as_deref());
    };
    Popover::new(key)
        .label(label)
        .placement(Placement::BottomStart)
        .padding(12.0)
        .width(232.0)
        .build(app, trigger, || {
            let picking = app.get::<Picking>();
            let before = Picking::of(key, current);
            let picking = if picking.key == key { picking } else { &before };
            col().w_full().on_mount(begin).child(panel(app, key, picking, shown.is_some(), save))
        })
}

fn panel(app: &App, key: &str, picking: &Picking, is_set: bool, save: Save) -> El {
    let knob = |x: f32, y: f32| {
        el().absolute(x - 6.0, y - 6.0).w(12.0).h(12.0).radius(6.0).border(2.0, Color::WHITE)
    };
    let (width, height) = (208.0, 128.0);
    let plane = el()
        .key("plane")
        .w(width)
        .h(height)
        .radius(8.0)
        .fill(rgb(from_hsv(picking.hue, 1.0, 1.0)))
        .role("slider")
        .label(t!(app, "Saturation and brightness"))
        .child(el().absolute(0.0, 0.0).w(width).h(height).radius(8.0).linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [(0.0, Color::WHITE), (1.0, Color::WHITE.alpha(0.0))],
        ))
        .child(
            el().absolute(0.0, 0.0)
                .w(width)
                .h(height)
                .radius(8.0)
                .gradient(Color::BLACK.alpha(0.0), Color::BLACK),
        )
        .child(knob(picking.saturation * width, (1.0 - picking.value) * height));
    let plane = dragged(plane, save.clone(), |picking, drag| {
        picking.saturation = (drag.x / drag.w).clamp(0.0, 1.0);
        picking.value = 1.0 - (drag.y / drag.h).clamp(0.0, 1.0);
    });
    let stops: Vec<(f32, Color)> = (0..=6)
        .map(|i| (i as f32 / 6.0, rgb(from_hsv(i as f32 * 60.0 % 360.0, 1.0, 1.0))))
        .collect();
    let hue = el()
        .key("hue")
        .w(width)
        .h(12.0)
        .radius(6.0)
        .linear_gradient(std::f32::consts::FRAC_PI_2, stops)
        .role("slider")
        .label(t!(app, "Hue"))
        .child(knob(picking.hue / 360.0 * width, 6.0));
    let hue = dragged(hue, save.clone(), |picking, drag| {
        picking.hue = (drag.x / drag.w).clamp(0.0, 1.0) * 359.9;
    });
    let commit = {
        let save = save.clone();
        move |app: &mut App, tx: &mut Tx| {
            let typed = app.get::<Picking>().hex.text.trim().to_lowercase();
            let hex = if typed.starts_with('#') { typed } else { format!("#{typed}") };
            if let Some(color) = parse(&hex) {
                let picking = app.get_mut::<Picking>();
                if picking.color() != color {
                    (picking.hue, picking.saturation, picking.value) = to_hsv(color);
                    save(app, tx, Some(hex));
                }
            }
        }
    };
    let valid = picking.hex.text.is_empty() || parse(&picking.hex.text).is_some();
    let hex = input(&picking.hex, t!(app, "Hex color"), FieldSize::Sm)
        .placeholder("#3b82f6")
        .text_style(font::MONO)
        .invalid(!valid && !picking.hex.focused)
        .on_edit(|app: &mut App| &mut app.get_mut::<Picking>().hex)
        .on_submit(commit.clone())
        .on_blur(commit)
        .build(&app.kit);
    let clear = is_set.then(|| {
        let key = key.to_owned();
        Button::new(t!(app, "Clear color"))
            .size(ButtonSize::Sm)
            .ghost()
            .on_press(move |app, tx| {
                close(app, tx, &key);
                save(app, tx, None);
            })
            .build(app)
    });
    let line = row().w_full().gap(8.0).items_center().child(hex.grow(1.0).w(0.0)).children(clear);
    col().w_full().gap(12.0).child(plane).child(hue).child(line)
}

fn dragged(area: El, save: Save, pick: fn(&mut Picking, &Drag)) -> El {
    area.on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
        let picking = app.get_mut::<Picking>();
        pick(picking, drag);
        picking.retype();
        tx.instant();
        if drag.phase == Phase::Up {
            let hex = format!("#{:06x}", picking.color());
            save(app, tx, Some(hex));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_trip() {
        for color in [0x3B82F6, 0x000000, 0xFFFFFF, 0xFF0000, 0x12AB34, 0x7F007F] {
            let (hue, saturation, value) = to_hsv(color);
            assert_eq!(from_hsv(hue, saturation, value), color, "{color:06x}");
        }
        assert_eq!(parse("#12AB34"), Some(0x12AB34));
        assert_eq!(parse("12AB34"), None);
    }
}
