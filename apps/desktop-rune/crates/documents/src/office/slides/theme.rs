//! Colours and fills, most of which name a place in the deck's theme.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};

use rune::Color;

use super::Fill;
use crate::office::xml::Element;

/// Angles are written in sixty thousandths of a degree.
pub fn turn(angle: f32) -> f32 {
    angle / 60_000.0 * PI / 180.0
}

#[derive(Clone, Default)]
pub struct Theme {
    scheme: HashMap<String, [u8; 3]>,
    /// What a master calls the scheme's colours.
    map: HashMap<String, String>,
}

fn hex(value: &str) -> Option<[u8; 3]> {
    let bits = u32::from_str_radix(value, 16).ok().filter(|_| value.len() == 6)?;
    let [_, r, g, b] = bits.to_be_bytes();
    Some([r, g, b])
}

const NAMES: [&str; 12] = [
    "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

impl Theme {
    pub fn read(root: &Element<'_>) -> Self {
        let scheme = root.find("clrScheme").into_iter().flat_map(Element::elements);
        let scheme = scheme.filter_map(|it| {
            let own = it.elements().next()?;
            let value = own.get("lastClr").or_else(|| own.get("val"))?;
            Some((it.name.to_string(), hex(value)?))
        });
        Self { scheme: scheme.collect(), map: HashMap::new() }
    }

    /// Takes the names a master, or a slide of its own mind, gives the scheme.
    pub fn map(&mut self, map: &Element<'_>) {
        for name in NAMES {
            if let Some(to) = map.get(name) {
                self.map.insert(name.to_owned(), to.to_owned());
            }
        }
    }

    pub fn scheme(&self, name: &str) -> Option<[u8; 3]> {
        let plain = match name {
            "bg1" => "lt1",
            "tx1" => "dk1",
            "bg2" => "lt2",
            "tx2" => "dk2",
            name => name,
        };
        self.scheme.get(self.map.get(name).map_or(plain, String::as_str)).copied()
    }

    /// The colour written inside `parent`. `own` stands in for the shape's own colour.
    pub fn colour(&self, parent: &Element<'_>, own: Option<Color>) -> Option<Color> {
        let it = parent.elements().find(|it| it.name.ends_with("Clr"))?;
        let value = it.get("val");
        let rgb = match &*it.name {
            "srgbClr" => hex(value?)?,
            "sysClr" => hex(it.get("lastClr")?)?,
            "schemeClr" if value == Some("phClr") => return own,
            "schemeClr" => self.scheme(value?)?,
            "scrgbClr" => {
                let part = |name| it.number(name).map(|part| (part / 100_000.0).clamp(0.0, 1.0));
                let part = |name| part(name).map(|part| (part.powf(1.0 / 2.2) * 255.0) as u8);
                [part("r")?, part("g")?, part("b")?]
            }
            "prstClr" => match value? {
                "white" => [255; 3],
                "red" => [255, 0, 0],
                "green" => [0, 128, 0],
                "blue" => [0, 0, 255],
                "yellow" => [255, 255, 0],
                "gray" | "grey" => [128; 3],
                _ => [0; 3],
            },
            _ => return None,
        };
        let mut rgb = rgb.map(|part| f32::from(part) / 255.0);
        let mut alpha = 1.0;
        for change in it.elements() {
            let by = change.number("val").unwrap_or(100_000.0) / 100_000.0;
            match &*change.name {
                "alpha" => alpha = by.clamp(0.0, 1.0),
                "tint" => rgb = light(rgb, |part| part * by + 1.0 - by),
                "shade" => rgb = light(rgb, |part| part * by),
                "lumMod" => rgb = lightness(rgb, |light| light * by),
                "lumOff" => rgb = lightness(rgb, |light| light + by),
                _ => {}
            }
        }
        let [r, g, b] = rgb.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(Color::srgb_u8(r, g, b).alpha(alpha))
    }

    /// The plain fill among a shape's properties, and `None` when they do not say.
    pub fn fill(&self, properties: &Element<'_>, own: Option<Color>) -> Option<Fill> {
        properties.elements().find_map(|it| match &*it.name {
            "noFill" => Some(Fill::None),
            "solidFill" => Some(self.colour(it, own).map_or(Fill::None, Fill::Solid)),
            "pattFill" => {
                let ground = it.child("fgClr").and_then(|it| self.colour(it, own));
                Some(ground.map_or(Fill::None, Fill::Solid))
            }
            "gradFill" => {
                let stops = it.child("gsLst")?.all("gs").filter_map(|stop| {
                    Some((stop.number("pos")? / 100_000.0, self.colour(stop, own)?))
                });
                let mut stops: Vec<_> = stops.take(16).collect();
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let angle =
                    it.child("lin").and_then(|lin| lin.number("ang")).unwrap_or(5_400_000.0);
                Some(Fill::Gradient(turn(angle) + FRAC_PI_2, stops))
            }
            _ => None,
        })
    }
}

/// Mixes a colour as light mixes, not as the numbers that store it do.
fn light(rgb: [f32; 3], change: impl Fn(f32) -> f32) -> [f32; 3] {
    rgb.map(|part| change(part.powf(2.2)).max(0.0).powf(1.0 / 2.2))
}

/// Changes how light a colour is and keeps its hue.
fn lightness([r, g, b]: [f32; 3], change: impl Fn(f32) -> f32) -> [f32; 3] {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let light = (high + low) / 2.0;
    let spread = high - low;
    let to = change(light).clamp(0.0, 1.0);
    if spread < 1e-5 {
        return [to; 3];
    }
    let strength = spread / (1.0 - (2.0 * light - 1.0).abs()).max(1e-5);
    let next = (1.0 - (2.0 * to - 1.0).abs()) * strength;
    [r, g, b].map(|part| to + (part - light) * next / spread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::xml;

    #[test]
    fn follows_the_theme_and_its_changes() {
        let theme = r#"<theme><clrScheme><dk1><sysClr lastClr="000000"/></dk1>
            <accent1><srgbClr val="4472C4"/></accent1></clrScheme></theme>"#;
        let theme = Theme::read(&xml::parse(theme).unwrap());
        let read = |inner: &str| {
            let source = format!("<fill>{inner}</fill>");
            theme.colour(&xml::parse(&source).unwrap(), None).unwrap()
        };
        assert_eq!(read(r#"<schemeClr val="tx1"/>"#), Color::srgb(0x000000));
        let lighter =
            r#"<schemeClr val="accent1"><lumMod val="40000"/><lumOff val="60000"/></schemeClr>"#;
        // What PowerPoint calls "Accent 1, Lighter 60%".
        assert_eq!(read(lighter), Color::srgb(0xb4c7e7));
    }
}
