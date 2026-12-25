//! Reads the theme files people have: this app's own, and VS Code's. The mapping follows
//! `packages/shared/src/vscodeThemeImport.ts`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::color::{BLACK, Oklch, Rgb, WHITE};
use crate::names::{free_id, humanized, truncated};
use crate::roles::Role;
use crate::theme::{self, Appearance, Problem, Theme, TokenStyle, fail};
use crate::vivid;

const READABLE: f64 = 4.5;

/// Any theme file this app can use.
pub fn parse_import(source: &str) -> Result<Theme, Problem> {
    let invalid = || Problem::new("That theme file is not valid JSON.");
    let value: Value = serde_json::from_str(&plain_json(source)).map_err(|_| invalid())?;
    if is_vscode(&value) {
        return from_vscode(&value);
    }
    // Comments and trailing commas are only for VS Code's files.
    Theme::from_file(&serde_json::from_str(source).map_err(|_| invalid())?)
}

/// JSON with VS Code's comments and trailing commas taken out.
pub(crate) fn plain_json(source: &str) -> String {
    let mut plain = String::with_capacity(source.len());
    // Where a comma was written that may turn out to be the last in its list.
    let mut comma = None;
    let mut chars = source.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                comma = None;
                plain.push(c);
                while let Some(c) = chars.next() {
                    plain.push(c);
                    match c {
                        '\\' => plain.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.next_if(|c| *c != '\n' && *c != '\r').is_some() {}
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                plain.push(' ');
            }
            ']' | '}' => {
                if let Some(at) = comma.take() {
                    plain.remove(at);
                }
                plain.push(c);
            }
            ',' => {
                comma = Some(plain.len());
                plain.push(c);
            }
            c => {
                if !c.is_whitespace() {
                    comma = None;
                }
                plain.push(c);
            }
        }
    }
    plain
}

pub(crate) fn is_vscode(value: &Value) -> bool {
    let Some(file) = value.as_object() else {
        return false;
    };
    if file.get("version").and_then(Value::as_f64) == Some(1.0) {
        return false;
    }
    let colors = file.get("colors").and_then(Value::as_object);
    colors.is_some_and(|colors| colors.keys().any(|key| key.contains('.')))
        || file.get("tokenColors").is_some_and(Value::is_array)
}

/// A colour before its transparency is resolved over the surface it sits on.
#[derive(Clone, Copy)]
struct Paint {
    rgb: Rgb,
    alpha: f64,
}

impl Paint {
    fn parse(value: Option<&Value>) -> Option<Self> {
        let text = value?.as_str()?.trim();
        if text.starts_with("color(") {
            let color = Oklch::parse(text)?;
            return Some(Self { rgb: color.rgb(), alpha: color.alpha });
        }
        let digits = text.strip_prefix('#').unwrap_or(text);
        let hex = matches!(digits.len(), 3 | 4 | 6 | 8)
            && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        if !hex {
            return None;
        }
        let wide = digits.len() >= 6;
        let channel = |at: usize| {
            let digits = if wide {
                digits.get(at * 2..at * 2 + 2)?.to_owned()
            } else {
                digits.get(at..at + 1)?.repeat(2)
            };
            u8::from_str_radix(&digits, 16).ok().map(f64::from)
        };
        let rgb = Rgb([channel(0)?, channel(1)?, channel(2)?]);
        Some(Self { rgb, alpha: channel(3).map_or(1.0, |alpha| alpha / 255.0) })
    }

    fn over(self, base: Rgb) -> Rgb {
        base.mix(self.rgb, self.alpha).rounded()
    }
}

struct Workbench<'a>(Option<&'a Map<String, Value>>);

impl Workbench<'_> {
    fn paint(&self, keys: &[&str]) -> Option<Paint> {
        let colors = self.0?;
        keys.iter().find_map(|key| Paint::parse(colors.get(*key)))
    }

    fn over(&self, base: Rgb, keys: &[&str]) -> Option<Rgb> {
        self.paint(keys).map(|paint| paint.over(base))
    }
}

fn stands_apart(a: Rgb, b: Rgb) -> bool {
    a.contrast(b) >= 1.1
}

pub(crate) fn from_vscode(value: &Value) -> Result<Theme, Problem> {
    let Some(file) = value.as_object() else {
        return fail("Theme files must contain a JSON object.");
    };
    let colors = Workbench(file.get("colors").and_then(Value::as_object));
    let Some(canvas) = colors.paint(&["editor.background", "editorPane.background"]) else {
        return fail(
            "That VS Code theme has no \"editor.background\" color, so there is nothing to build a palette from.",
        );
    };
    let canvas = canvas.rgb.rounded();
    let appearance = match file.get("type").and_then(Value::as_str).map(str::to_lowercase) {
        Some(kind) if kind == "light" || kind == "hc-light" => Appearance::Light,
        Some(kind) if kind == "dark" || kind == "hc-black" => Appearance::Dark,
        _ => Appearance::of(canvas.is_dark()),
    };
    let standard = |role: Role| theme::stock(appearance)[role].rgb();

    let raised = colors.over(canvas, &["editorWidget.background", "dropdown.background"]);
    let clear = |color: Rgb| {
        stands_apart(color, canvas) && raised.is_none_or(|raised| stands_apart(color, raised))
    };
    let accent_keys = [
        "focusBorder",
        "button.background",
        "textLink.foreground",
        "activityBarBadge.background",
        "progressBar.background",
        "badge.background",
    ];
    let found = accent_keys.iter().find_map(|key| {
        let paint = colors.paint(&[key])?;
        clear(paint.over(canvas)).then_some(paint)
    });
    let accent_paint = found.unwrap_or_else(|| {
        let stand_ins = [standard(Role::Accent), WHITE, BLACK];
        let rgb = stand_ins.into_iter().find(|color| clear(*color)).unwrap_or(stand_ins[0]);
        Paint { rgb, alpha: 1.0 }
    });
    let accent = accent_paint.over(canvas);

    let muted_accent = Paint { alpha: 0.2, ..accent_paint }.over(canvas);
    let exact = |color: Rgb| Oklch::parse(&color.hex()).unwrap_or(color.oklch());
    let derived = vivid::generate(appearance, exact(canvas), exact(muted_accent));
    let base = |role: Role| derived[role].rgb();

    // `None` keeps the derived colour.
    let readable_on = |surface: Rgb, fallback: Role, keys: &[&str]| -> Option<Rgb> {
        let readable = |color: &Rgb| color.contrast(surface) >= READABLE;
        if let Some(color) = colors.over(surface, keys).filter(readable) {
            return Some(color);
        }
        let extreme = if surface.is_dark() { WHITE } else { BLACK };
        (!readable(&base(fallback))).then_some(extreme)
    };
    // White text sits on these too, so a dim one is lightened along its hue, not replaced.
    let status = |fallback: Role, keys: &[&str]| {
        let own = colors.over(canvas, keys).filter(|color| stands_apart(*color, canvas));
        own.map_or(derived[fallback], exact).readable_on(canvas, READABLE)
    };

    let raised = raised.unwrap_or(base(Role::SurfaceRaised));
    let button = colors.over(canvas, &["button.background"]);
    let action = button
        .filter(|color| stands_apart(*color, canvas) && stands_apart(*color, raised))
        .unwrap_or(accent);
    let fits_input = |color: &Rgb| stands_apart(*color, canvas) && stands_apart(*color, action);
    let gray = Rgb([128.0; 3]);
    let input = ["input.background", "input.border"]
        .iter()
        .find_map(|key| colors.over(canvas, &[key]).filter(fits_input))
        .or_else(|| {
            let stand_ins = [
                base(Role::Input),
                base(Role::SurfaceRaised),
                standard(Role::Input),
                BLACK,
                WHITE,
                gray,
            ];
            stand_ins.into_iter().find(fits_input)
        })
        .unwrap_or(gray);
    let sidebar = colors.over(canvas, &["sideBar.background", "activityBar.background"]);
    let on_sidebar = sidebar.unwrap_or(base(Role::Sidebar));
    let terminal = colors.over(canvas, &["terminal.background", "panel.background"]);
    let on_terminal = terminal.unwrap_or(base(Role::TerminalBackground));
    let matched = colors.over(canvas, &["editor.findMatchHighlightBackground"]);
    let active_match = colors.over(canvas, &["editor.findMatchBackground"]);
    let action_text = readable_on(action, Role::MessageActionForeground, &["button.foreground"]);

    let mut palette = derived.clone();
    palette[Role::Error] = status(Role::Error, &["editorError.foreground", "errorForeground"]);
    palette[Role::Warning] = status(Role::Warning, &["editorWarning.foreground"]);
    let on = |surface: Rgb, keys: &[&str]| colors.over(surface, keys);
    let hover = action_hover(
        action,
        action_text.unwrap_or(base(Role::MessageActionForeground)),
        on(canvas, &["button.hoverBackground"]).filter(|color| {
            button == Some(action) && stands_apart(*color, canvas) && stands_apart(*color, raised)
        }),
    );
    let overrides = [
        (Role::Canvas, Some(canvas)),
        (Role::Text, readable_on(canvas, Role::Text, &["editor.foreground", "foreground"])),
        (
            Role::TextMuted,
            readable_on(canvas, Role::TextMuted, &["descriptionForeground", "disabledForeground"]),
        ),
        (Role::Surface, on(canvas, &["editorWidget.background"])),
        (Role::SurfaceRaised, Some(raised)),
        (
            Role::SurfaceOverlay,
            on(canvas, &["menu.background", "quickInput.background", "dropdown.background"]),
        ),
        (Role::Border, on(canvas, &["panel.border", "editorGroup.border", "contrastBorder"])),
        (Role::Input, Some(input)),
        (
            Role::Placeholder,
            readable_on(raised, Role::Placeholder, &["input.placeholderForeground"]),
        ),
        (
            Role::AccentSurface,
            on(canvas, &["list.activeSelectionBackground", "list.hoverBackground"]),
        ),
        (Role::CodeBackground, on(canvas, &["textCodeBlock.background"])),
        (Role::SearchMatchBackground, matched),
        (
            Role::SearchMatchForeground,
            readable_on(
                matched.unwrap_or(base(Role::SearchMatchBackground)),
                Role::SearchMatchForeground,
                &["editor.findMatchHighlightForeground", "editor.foreground", "foreground"],
            ),
        ),
        (Role::SearchMatchActiveBackground, active_match),
        (
            Role::SearchMatchActiveForeground,
            readable_on(
                active_match.unwrap_or(base(Role::SearchMatchActiveBackground)),
                Role::SearchMatchActiveForeground,
                &["editor.findMatchForeground", "editor.foreground", "foreground"],
            ),
        ),
        (Role::Sidebar, sidebar),
        (
            Role::SidebarForeground,
            readable_on(on_sidebar, Role::SidebarForeground, &["sideBar.foreground"]),
        ),
        (Role::SidebarBorder, on(on_sidebar, &["sideBar.border"])),
        (Role::SidebarRowHover, on(on_sidebar, &["list.hoverBackground"])),
        (
            Role::SidebarRowActive,
            on(on_sidebar, &["list.inactiveSelectionBackground", "list.hoverBackground"]),
        ),
        (Role::SidebarRowSelected, on(on_sidebar, &["list.activeSelectionBackground"])),
        (Role::TerminalBackground, terminal),
        (
            Role::TerminalForeground,
            readable_on(on_terminal, Role::TerminalForeground, &["terminal.foreground"]),
        ),
        (
            Role::TerminalCursor,
            on(on_terminal, &["terminalCursor.foreground", "editorCursor.foreground"]),
        ),
        (
            Role::TerminalSelection,
            on(on_terminal, &["terminal.selectionBackground", "editor.selectionBackground"]),
        ),
        (Role::TerminalScrollbar, on(on_terminal, &["scrollbarSlider.background"])),
        (Role::Accent, Some(accent)),
        (Role::Focus, Some(accent)),
        (Role::MessageAction, Some(action)),
        (Role::MessageActionForeground, action_text),
        (Role::MessageActionHover, Some(hover)),
        (
            Role::AccentForeground,
            readable_on(accent, Role::AccentForeground, &["button.foreground"]),
        ),
    ];
    for (role, color) in overrides {
        if let Some(color) = color {
            palette[role] = exact(color);
        }
    }

    let label = theme_name(file);
    let ink = colors.over(canvas, &["editor.foreground", "foreground"]);
    let tokens = token_colors(file.get("tokenColors"), canvas, ink);
    Ok(Theme {
        id: free_id(&label),
        label,
        appearance,
        colors: palette,
        variant: None,
        syntax: tokens.map(|styles| BTreeMap::from([(appearance, styles)])).unwrap_or_default(),
        collection: None,
        managed: false,
        css: None,
    })
}

/// A shade of the button its label is still readable on. Away from the label first; a black or
/// white button has no room there, so it goes the other way.
fn action_hover(action: Rgb, label: Rgb, own: Option<Rgb>) -> Rgb {
    let readable = |color: &Rgb| label.contrast(*color) >= READABLE;
    if let Some(own) = own.filter(readable) {
        return own;
    }
    let away = if label.luminance() > action.luminance() { [BLACK, WHITE] } else { [WHITE, BLACK] };
    let shades = away.map(|shade| action.mix(shade, 0.12).rounded());
    shades.into_iter().find(|shade| *shade != action && readable(shade)).unwrap_or(action)
}

fn theme_name(file: &Map<String, Value>) -> String {
    let names = ["displayName", "name"].into_iter();
    let mut names = names.filter_map(|key| file.get(key)?.as_str());
    names
        .find_map(|name| {
            let name = truncated(&humanized(name)).trim().to_owned();
            (!name.is_empty()).then_some(name)
        })
        .unwrap_or_else(|| "VS Code theme".to_owned())
}

/// Token types and the TextMate scopes that stand for them, tried in order.
const SCOPES: [(&str, &[&str]); 28] = [
    ("comment", &["comment"]),
    ("string", &["string"]),
    ("string.escape", &["constant.character.escape"]),
    ("string.regex", &["string.regexp"]),
    ("number", &["constant.numeric"]),
    ("boolean", &["constant.language.boolean", "constant.language"]),
    ("constant", &["variable.other.constant", "constant"]),
    ("keyword", &["keyword.control", "keyword", "storage"]),
    ("keyword.declaration", &["storage.type", "storage"]),
    ("keyword.import", &["keyword.control.import"]),
    ("operator", &["keyword.operator"]),
    ("function", &["entity.name.function", "support.function"]),
    ("type", &["entity.name.type", "entity.name.class", "support.type"]),
    ("variable", &["variable.other.readwrite", "variable"]),
    ("variable.parameter", &["variable.parameter"]),
    ("variable.special", &["variable.language"]),
    ("property", &["variable.other.property", "support.type.property-name"]),
    ("punctuation", &["punctuation"]),
    ("tag", &["entity.name.tag"]),
    ("attribute", &["entity.other.attribute-name"]),
    ("namespace", &["entity.name.namespace"]),
    ("title", &["markup.heading"]),
    ("emphasis", &["markup.italic"]),
    ("emphasis.strong", &["markup.bold"]),
    ("link_uri", &["markup.underline.link"]),
    ("text.literal", &["markup.inline.raw"]),
    ("diff.plus", &["markup.inserted"]),
    ("diff.minus", &["markup.deleted"]),
];

fn token_colors(
    rules: Option<&Value>,
    canvas: Rgb,
    ink: Option<Rgb>,
) -> Option<BTreeMap<String, TokenStyle>> {
    static SELECTOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w[\w.-]*$").unwrap());
    let rules: Vec<(Vec<&str>, &Map<String, Value>)> = rules?
        .as_array()?
        .iter()
        .filter_map(|rule| {
            let scopes: Vec<&str> = match rule.get("scope") {
                Some(Value::String(scopes)) => scopes.split(',').collect(),
                Some(Value::Array(scopes)) => scopes.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            // A selector with parents or exclusions needs more context than a token has here.
            let plain = scopes.into_iter().map(str::trim).filter(|scope| SELECTOR.is_match(scope));
            Some((plain.collect(), rule.get("settings")?.as_object()?))
        })
        .collect();
    // The longest matching selector wins, then the later rule.
    let lookup = |scope: &str, key: &str| {
        let mut found = None;
        let mut depth = 0;
        for (selectors, settings) in &rules {
            let Some(value) = settings.get(key) else {
                continue;
            };
            for selector in selectors {
                let rest = scope.strip_prefix(selector);
                let matches = rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
                let length = selector.split('.').count();
                if matches && length >= depth {
                    depth = length;
                    found = Some(value);
                }
            }
        }
        found
    };
    let style = |scope: &str| {
        let color = Paint::parse(lookup(scope, "foreground")).map(|paint| paint.over(canvas).hex());
        let font = lookup(scope, "fontStyle").and_then(Value::as_str);
        let plain = font == Some("");
        let has = |name: &str| font.is_some_and(|font| font.split_whitespace().any(|f| f == name));
        let slant = if has("italic") { Some("italic") } else { plain.then_some("normal") };
        let weight = if has("bold") { Some(700) } else { plain.then_some(400) };
        let style = TokenStyle { color, font_style: slant.map(str::to_owned), font_weight: weight };
        (style != TokenStyle::default()).then_some(style)
    };
    let mut styles: BTreeMap<String, TokenStyle> = SCOPES
        .iter()
        .filter_map(|(token, scopes)| {
            Some(((*token).to_owned(), scopes.iter().find_map(|scope| style(scope))?))
        })
        .collect();
    if styles.is_empty() {
        return None;
    }
    // Code no rule names has the editor's text colour.
    if let Some(ink) = ink {
        let style = TokenStyle { color: Some(ink.hex()), ..TokenStyle::default() };
        styles.insert("foreground".into(), style);
    }
    Some(styles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Made by `parseThemeImport` in the web app from the sources beside each.
    #[test]
    fn vscode_themes_import_as_they_do_on_the_web() {
        let cases: Value = serde_json::from_str(include_str!("vscode-reference.json")).unwrap();
        for case in cases.as_array().unwrap() {
            let theme = parse_import(case["source"].as_str().unwrap()).ok().unwrap();
            let web = &case["theme"];
            assert_eq!(theme.id, web["id"]);
            assert_eq!(theme.label, web["label"]);
            assert_eq!(json!(theme.appearance), web["appearance"]);
            for role in Role::ALL {
                let expected = web["colors"][role.name()].as_str().unwrap();
                let (ours, expected) =
                    (theme.colors[*role].rgb().0, Oklch::parse(expected).unwrap());
                // The browser's own rounding differs in the last place.
                let near = ours.iter().zip(expected.rgb().0).all(|(a, b)| (a - b).abs() <= 1.0);
                assert!(near, "{} {}: {ours:?}", theme.label, role.name());
            }
            let empty = json!({});
            assert_eq!(json!(theme.syntax), *web.get("syntax").unwrap_or(&empty));
        }
    }

    #[test]
    fn comments_and_trailing_commas_are_allowed_in_vscode_files() {
        let source = "{ // one\n \"a\": \"x // y, }\", /* two */ \"b\": [1, 2, ], }";
        let value: Value = serde_json::from_str(&plain_json(source)).unwrap();
        assert_eq!(value, json!({"a": "x // y, }", "b": [1, 2]}));
    }
}
