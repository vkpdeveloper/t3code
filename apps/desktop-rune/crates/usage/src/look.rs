//! Colours, marks and figures shared by the page, its dialogs and the small meter.

use rune::{Color, El, TextStyle, el, oklch, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{Icon, agent_icon, font, icon, motion, rgb};

use crate::pools::Pace;
use crate::wire::Provider;

pub const MEDIUM: TextStyle = font::BODY_MEDIUM;

pub fn tabular(style: TextStyle) -> TextStyle {
    style.features("'tnum' 1")
}

impl Provider {
    pub const ALL: [Self; 9] = [
        Self::Codex,
        Self::Claude,
        Self::Grok,
        Self::Cursor,
        Self::Opencode,
        Self::Antigravity,
        Self::Pi,
        Self::Copilot,
        Self::Muse,
    ];

    pub fn driver(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claudeAgent",
            Self::Grok => "grok",
            Self::Cursor => "cursor",
            Self::Opencode => "opencode",
            Self::Antigravity => "antigravity",
            Self::Pi => "pi",
            Self::Copilot => "githubCopilot",
            Self::Muse => "muse",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Grok => "Grok Build (legacy ACP)",
            Self::Cursor => "Grok Build",
            Self::Opencode => "OpenCode",
            Self::Antigravity => "Antigravity",
            Self::Pi => "Pi",
            Self::Copilot => "GitHub Copilot",
            Self::Muse => "Muse Code",
        }
    }

    pub fn color(self, app: &App) -> Color {
        match self {
            Self::Codex => app.colors.text,
            Self::Claude => rgb(0xd97757),
            Self::Grok => ink(app, 0.72),
            Self::Cursor => rgb(0x8b8b8b),
            Self::Opencode => rgb(0x5b9bbd),
            Self::Antigravity => rgb(0x8c7bd1),
            Self::Pi => rgb(0x4d9f8a),
            Self::Copilot => rgb(0xbe62bb),
            Self::Muse => rgb(0x0866ff),
        }
    }

    pub fn mark(self, app: &App, size: f32) -> El {
        agent_icon(app, self.driver(), size)
    }
}

/// Text mixed over the canvas, for a provider without a colour of its own.
fn ink(app: &App, share: f32) -> Color {
    app.colors.canvas.mix(app.colors.text, share)
}

/// Five steps of the accent, for parts of a whole that belong to no provider. The last stands out most.
pub fn shade(app: &App, step: usize) -> Color {
    let c = &app.colors;
    let (low, middle) = if c.is_dark() { (0.18, 0.45) } else { (0.35, 0.6) };
    match step {
        0 => c.canvas.mix(c.accent, low),
        1 => c.canvas.mix(c.accent, middle),
        2 => c.accent,
        3 => c.accent.mix(c.text, 0.35),
        _ => c.accent.mix(c.text, 0.7),
    }
}

pub fn driver_color(app: &App, driver: &str) -> Color {
    let known = Provider::ALL.into_iter().find(|provider| provider.driver() == driver);
    known.map_or(app.colors.text, |provider| provider.color(app))
}

/// The colour a person gave an account (`#rrggbb`), or its provider's.
pub fn accent(app: &App, own: Option<&str>, driver: &str) -> Color {
    let own = own.and_then(|own| own.strip_prefix('#')).filter(|hex| hex.len() == 6);
    let own = own.and_then(|hex| u32::from_str_radix(hex, 16).ok());
    own.map_or_else(|| driver_color(app, driver), rgb)
}

pub fn tokens(app: &App, tokens: f64) -> String {
    tr(app).tokens(tokens.max(0.0).round() as u64)
}

/// Figures still being read are dimmed until they settle.
pub fn figures(content: El, waiting: bool) -> El {
    content.opacity(if waiting { 0.4 } else { 1.0 })
}

pub fn heading(app: &App, label: impl Into<String>) -> El {
    text(label.into()).font(MEDIUM).color(app.colors.text).role("heading")
}

pub fn muted(app: &App, label: impl Into<String>) -> El {
    text(label.into()).font(font::SMALL).color(app.colors.text_muted)
}

/// Two letters on a hue of its own, for an account known only by its address.
pub fn chip(email: &str, size: f32) -> El {
    let hash = email
        .encode_utf16()
        .fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit.into()));
    let hue = (hash.unsigned_abs() % 360) as f32;
    let style = TextStyle::new(size * 0.44, 600.0).lh(size);
    row()
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(oklch(0.85, 0.08, hue))
        .child(text(initials(email)).font(style).color(oklch(0.35, 0.1, hue)))
        .a11y_hidden()
}

pub fn initials(email: &str) -> String {
    let (local, domain) = email.split_once('@').unwrap_or((email, ""));
    let first = |part: &str| part.chars().next().map(|c| c.to_uppercase().to_string());
    let letters: String = [first(local), first(domain)].into_iter().flatten().collect();
    if letters.is_empty() { "?".into() } else { letters }
}

pub fn pace_icon(app: &App, pace: Pace, size: f32) -> El {
    let c = &app.colors;
    let (glyph, color, help) = match pace {
        Pace::Ahead => (
            Icon::TrendingUp,
            c.text_muted,
            t!(app, "Ahead of pace: spending faster than the window elapses"),
        ),
        Pace::On => (Icon::Gauge, c.text_muted, t!(app, "On pace with the window")),
        Pace::Under => (
            Icon::TrendingDown,
            c.text_muted,
            t!(app, "Under pace: headroom left for the rest of the window"),
        ),
    };
    el().child(icon(glyph, size).color(color)).label(help.clone()).help(help)
}

/// Rolls to its next value.
pub fn figure(
    app: &App,
    key: impl Into<String>,
    value: String,
    style: TextStyle,
    color: Color,
) -> El {
    motion::number(app, key, value, style, color)
}
