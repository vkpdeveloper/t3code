use rune::{Color, El, row, text};
use t3_core::App;

use crate::font;
use crate::icons::{Icon, icon};

/// What a badge, mark or message means, which picks its colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Accent,
    Info,
    Success,
    Warning,
    Error,
}

impl Tone {
    pub fn color(self, app: &App) -> Color {
        let c = &app.colors;
        match self {
            Tone::Neutral => c.text_muted,
            Tone::Accent => c.accent,
            Tone::Info => c.link,
            Tone::Success => c.success,
            Tone::Warning => c.attention,
            Tone::Error => c.error,
        }
    }
}

/// A small tag, 18 high.
pub fn badge(app: &App, label: impl Into<String>, tone: Tone) -> El {
    let c = &app.colors;
    let (fill, ink) = match tone {
        Tone::Neutral => (c.row_highlight, c.text_muted),
        Tone::Accent => (c.accent, Color::WHITE),
        _ => (tone.color(app).alpha(0.14), tone.color(app)),
    };
    tag(label, ink).fill(fill)
}

/// A tag with only a border.
pub fn outline_badge(app: &App, label: impl Into<String>) -> El {
    tag(label, app.colors.text_muted).border(1.0, app.colors.overlay_border)
}

/// A tag in its own colour, such as an issue label.
pub fn label_badge(app: &App, label: impl Into<String>, color: Color) -> El {
    // Pale colours need more ink on a light page, and dark ones on a dark page.
    let light = color.luminance();
    let ink =
        if app.colors.is_dark() { 0.35 + (0.15 - light).max(0.0) * 2.0 } else { 0.4 + light * 0.6 };
    tag(label, color.mix(app.colors.text, ink)).fill(color.alpha(0.18))
}

/// A count on a tab or row. Three digits and up read "99+".
pub fn count_badge(app: &App, count: usize) -> El {
    let label = if count > 99 { "99+".to_owned() } else { count.to_string() };
    badge(app, label, Tone::Neutral)
}

fn tag(label: impl Into<String>, ink: Color) -> El {
    row()
        .h(18.0)
        .min_w(18.0)
        .px(5.0)
        .center()
        .radius(4.0)
        .child(text(label.into()).font(font::TINY_MEDIUM).color(ink).truncate().shrink())
}

/// A coloured dot for a state.
pub fn status_dot(color: Color, size: f32) -> El {
    rune::el().size(size, size).radius(size / 2.0).fill(color)
}

/// One keycap per key of a shortcut such as `"mod+shift+k"`.
pub fn keycaps(app: &App, keys: &str) -> El {
    let c = &app.colors;
    row().gap(4.0).center_y().children(split_keys(keys).into_iter().map(|key| {
        row()
            .h(18.0)
            .min_w(18.0)
            .px(4.0)
            .center()
            .radius(4.0)
            .border(1.0, c.text.alpha(0.1))
            .child(text(key).font(font::TINY_MEDIUM).color(c.text_muted))
    }))
}

/// The printed keys of a shortcut, in the way this system writes them.
pub fn split_keys(keys: &str) -> Vec<String> {
    let mac = cfg!(target_os = "macos");
    // A trailing plus is the plus key itself: "ctrl++".
    let (keys, plus) = match keys.strip_suffix("++") {
        Some(rest) => (rest, true),
        None => (keys, false),
    };
    let mut caps: Vec<String> = keys
        .split('+')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| {
            let cap = match key.to_ascii_lowercase().as_str() {
                "mod" if mac => "⌘",
                "mod" | "ctrl" | "control" if !mac => "Ctrl",
                "ctrl" | "control" => "⌃",
                "meta" | "cmd" | "super" => {
                    if mac {
                        "⌘"
                    } else {
                        "Super"
                    }
                }
                "shift" => {
                    if mac {
                        "⇧"
                    } else {
                        "Shift"
                    }
                }
                "alt" | "option" => {
                    if mac {
                        "⌥"
                    } else {
                        "Alt"
                    }
                }
                "enter" | "return" => "↵",
                "escape" | "esc" => "Esc",
                "backspace" => "⌫",
                "delete" => "Del",
                "arrowup" | "up" => "↑",
                "arrowdown" | "down" => "↓",
                "arrowleft" | "left" => "←",
                "arrowright" | "right" => "→",
                "space" => "Space",
                "tab" => "Tab",
                _ => "",
            };
            if !cap.is_empty() {
                return cap.to_owned();
            }
            let mut letters = key.chars();
            letters
                .next()
                .map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect();
    if plus {
        caps.push("+".to_owned());
    }
    caps
}

/// An icon and a short line of the same tone, such as "Synced" beside a check.
pub fn status_line(app: &App, mark: Icon, label: impl Into<String>, tone: Tone) -> El {
    let ink = tone.color(app);
    row()
        .gap(6.0)
        .center_y()
        .child(icon(mark, 14.0).color(ink))
        .child(text(label.into()).font(font::SMALL).color(ink).truncate().shrink())
}

#[cfg(test)]
mod tests {
    use super::split_keys;

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn shortcuts_split_into_printed_keys() {
        assert_eq!(split_keys("mod+shift+k"), ["Ctrl", "Shift", "K"]);
        assert_eq!(split_keys("ctrl++"), ["Ctrl", "+"]);
        assert_eq!(split_keys("alt+ArrowUp"), ["Alt", "↑"]);
        assert_eq!(split_keys("F5"), ["F5"]);
    }
}
