//! The app's colours and fonts as a page reads them (`htmlRenderTheme` and `mcpAppStyleVariables`
//! in the web app).

use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::client;
use t3_settings_appearance::library;
use t3_settings_appearance::roles::Role;
use t3_settings_appearance::theme::{self, Appearance};

const SANS: &str = "-apple-system, BlinkMacSystemFont, \"Segoe UI\", system-ui, sans-serif";
const MONO: &str =
    "\"SF Mono\", \"SFMono-Regular\", Menlo, Consolas, \"Liberation Mono\", monospace";

/// A page's name for a colour and the theme's.
const COLORS: [(&str, Role); 26] = [
    ("--background", Role::Canvas),
    ("--foreground", Role::Text),
    ("--muted", Role::Muted),
    ("--muted-foreground", Role::MutedForeground),
    ("--card", Role::Surface),
    ("--card-foreground", Role::Text),
    ("--popover", Role::SurfaceOverlay),
    ("--popover-foreground", Role::Text),
    ("--secondary", Role::Secondary),
    ("--secondary-foreground", Role::SecondaryForeground),
    ("--border", Role::Border),
    ("--input", Role::Input),
    ("--ring", Role::Focus),
    ("--primary", Role::MessageAction),
    ("--primary-foreground", Role::MessageActionForeground),
    ("--accent-foreground", Role::AccentForeground),
    ("--accent-surface", Role::AccentSurface),
    ("--accent-surface-foreground", Role::AccentSurfaceForeground),
    ("--destructive", Role::Error),
    ("--destructive-foreground", Role::ErrorForeground),
    ("--destructive-surface", Role::ErrorSurface),
    ("--warning", Role::Warning),
    ("--warning-foreground", Role::WarningForeground),
    ("--warning-surface", Role::WarningSurface),
    ("--code-background", Role::CodeBackground),
    ("--code-foreground", Role::CodeForeground),
];

const FIXED_LIGHT: [(&str, &str); 9] = [
    ("--success", "#10b981"),
    ("--success-foreground", "#047857"),
    ("--info", "#3b82f6"),
    ("--info-foreground", "#1d4ed8"),
    ("--chart-2", "#0d9488"),
    ("--chart-3", "#d97706"),
    ("--chart-4", "#9333ea"),
    ("--chart-5", "#e11d48"),
    ("--chart-6", "#65a30d"),
];

const FIXED_DARK: [(&str, &str); 9] = [
    ("--success", "#10b981"),
    ("--success-foreground", "#34d399"),
    ("--info", "#3b82f6"),
    ("--info-foreground", "#60a5fa"),
    ("--chart-2", "#2dd4bf"),
    ("--chart-3", "#fbbf24"),
    ("--chart-4", "#c084fc"),
    ("--chart-5", "#fb7185"),
    ("--chart-6", "#a3e635"),
];

/// A tool app's name for a value and a page's.
const APP_NAMES: [(&str, &str); 22] = [
    ("--color-background-primary", "--background"),
    ("--color-background-secondary", "--card"),
    ("--color-background-tertiary", "--muted"),
    ("--color-background-inverse", "--foreground"),
    ("--color-background-info", "--info"),
    ("--color-background-danger", "--destructive-surface"),
    ("--color-background-warning", "--warning-surface"),
    ("--color-text-primary", "--foreground"),
    ("--color-text-secondary", "--muted-foreground"),
    ("--color-text-tertiary", "--muted-foreground"),
    ("--color-text-inverse", "--background"),
    ("--color-text-info", "--info-foreground"),
    ("--color-text-danger", "--destructive-foreground"),
    ("--color-text-success", "--success-foreground"),
    ("--color-text-warning", "--warning-foreground"),
    ("--color-border-primary", "--border"),
    ("--color-border-secondary", "--input"),
    ("--color-border-danger", "--destructive"),
    ("--color-ring-primary", "--ring"),
    ("--font-sans", "--font-sans"),
    ("--font-mono", "--font-mono"),
    ("--border-radius-md", "--radius"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct PageTheme {
    pub dark: bool,
    pub variables: Map<String, Value>,
}

impl PageTheme {
    pub fn now(app: &App) -> Self {
        let (shown, appearance) = library::current(app);
        let palette = shown.colors_for(appearance).unwrap_or(theme::fallback(appearance));
        let settings = client::settings(app);
        let dark = appearance == Appearance::Dark;
        let accent = readable(&palette[Role::Accent].hex(), &palette[Role::Canvas].hex());

        let mut variables = Map::new();
        let mut set = |name: &str, value: String| variables.insert(name.to_owned(), value.into());
        for (name, role) in COLORS {
            set(name, palette[role].hex());
        }
        for (name, value) in if dark { FIXED_DARK } else { FIXED_LIGHT } {
            set(name, value.to_owned());
        }
        set("--accent", accent.clone());
        set("--chart-1", accent);
        set("--radius", "0.625rem".to_owned());
        set("--font-sans", family(&settings.font_family_sans, SANS));
        set("--font-mono", family(&settings.font_family_code, MONO));
        Self { dark, variables }
    }

    pub fn appearance(&self) -> &'static str {
        if self.dark { "dark" } else { "light" }
    }

    /// What a page starts with, after its address.
    pub fn fragment(&self) -> String {
        let theme = json!({ "appearance": self.appearance(), "variables": self.variables });
        format!("#t3-theme={}", encoded(&theme.to_string()))
    }

    /// Tells a running page.
    pub fn message(&self) -> Value {
        json!({
            "jsonrpc": "2.0",
            "method": "ui/notifications/host-context-changed",
            "params": { "theme": self.appearance(), "styles": { "variables": self.variables } },
        })
    }

    pub fn app_variables(&self) -> Map<String, Value> {
        let named = APP_NAMES.iter().filter_map(|(name, ours)| {
            let value = self.variables.get(*ours).filter(|value| value.as_str() != Some(""))?;
            Some(((*name).to_owned(), value.clone()))
        });
        named.collect()
    }
}

/// A family someone typed in Settings, before the ones every system has.
fn family(chosen: &str, rest: &str) -> String {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return rest.to_owned();
    }
    // A quote or a semicolon would end the value early.
    let safe: String = chosen.chars().filter(|c| !"\"\\;{}<>".contains(*c)).collect();
    format!("\"{safe}\", {rest}")
}

/// `encodeURIComponent`.
pub fn encoded(text: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte);
    let escape =
        |byte| if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    text.bytes().map(escape).collect()
}

/// `color` moved towards white or black until lines drawn with it stand out from `ground`.
fn readable(color: &str, ground: &str) -> String {
    let (Some(ink), Some(paper)) = (rgb(color), rgb(ground)) else { return color.to_owned() };
    if contrast(ink, paper) >= 3.0 {
        return color.to_owned();
    }
    let lighter = contrast([255.0; 3], paper) >= contrast([0.0; 3], paper);
    let target = if lighter { 255.0 } else { 0.0 };
    let mut mixed = ink;
    for step in 1..=20 {
        mixed = ink.map(|part| (part + (target - part) * step as f32 / 20.0).round());
        if contrast(mixed, paper) >= 3.0 {
            break;
        }
    }
    let [r, g, b] = mixed.map(|part| part as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn rgb(color: &str) -> Option<[f32; 3]> {
    let digits = color.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    Some([number >> 16, number >> 8 & 255, number & 255].map(|part| part as f32))
}

fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
    let light = |color: [f32; 3]| {
        let [r, g, b] = color.map(|part| {
            let part = part / 255.0;
            if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_faint_accent_is_strengthened() {
        assert_eq!(readable("#2563eb", "#ffffff"), "#2563eb");
        let on_white = rgb(&readable("#fde68a", "#ffffff")).unwrap();
        assert!(contrast(on_white, [255.0; 3]) >= 3.0);
        let on_black = rgb(&readable("#1e1b4b", "#000000")).unwrap();
        assert!(contrast(on_black, [0.0; 3]) >= 3.0);
    }

    #[test]
    fn a_typed_font_cannot_leave_its_value() {
        assert_eq!(family(" ", SANS), SANS);
        assert_eq!(family("Inter\"; } body{", "x"), "\"Inter  body\", x");
    }
}
