//! Themes: the ones the app ships, and the JSON file format they are shared in.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use rune_kit::syntax::{Syntax, SyntaxTheme};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use t3_core::App;

use crate::color::Oklch;
use crate::roles::{Palette, Role};
use crate::vivid;

/// The page of pure black from `t3_core::theme`, and what a new install shows.
pub const MIDNIGHT: &str = "midnight";
/// The app's own look, which has no theme id of its own in preferences.
pub const STOCK: &str = "t3-code";
/// Themes the app ships, in the order the page shows them.
pub const BUILT_IN: [&str; 6] = [MIDNIGHT, "t3-chat", "grove", "ocean", "ember", "iris"];
const RESERVED: [&str; 14] = [
    "system",
    "light",
    "dark",
    MIDNIGHT,
    "t3-chat",
    "grove",
    "ocean",
    "ember",
    "iris",
    "t3-chat-dark",
    "t3-grove",
    "t3-ocean",
    "t3-ember",
    "t3-iris",
];
const NAME_MAX: usize = 48;
const CSS_MAX: usize = 100_000;

/// A message for the person, translated when it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    text: &'static str,
    args: Vec<(&'static str, String)>,
}

impl Problem {
    pub fn new(text: &'static str) -> Self {
        Self { text, args: Vec::new() }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.args.push((name, value.into()));
        self
    }

    pub fn text(&self, app: &App) -> String {
        let args = self.args.iter().map(|(name, value)| (*name, value.as_str().into()));
        t3_prefs::t(app, self.text, &args.collect::<Vec<_>>())
    }
}

pub(crate) fn fail<T>(text: &'static str) -> Result<T, Problem> {
    Err(Problem::new(text))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub const BOTH: [Appearance; 2] = [Appearance::Light, Appearance::Dark];

    pub fn of(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }

    pub fn other(self) -> Self {
        Self::of(self == Self::Light)
    }

    pub fn is_dark(self) -> bool {
        self == Self::Dark
    }

    pub fn name(self) -> &'static str {
        if self.is_dark() { "dark" } else { "light" }
    }

    pub(crate) fn parse(value: &Value) -> Option<Self> {
        Self::deserialize(value).ok()
    }
}

/// How one kind of code token is drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TokenStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_weight: Option<u16>,
}

/// Code colours by token type (`keyword`, `string.escape`), for each appearance that has them.
pub type SyntaxStyles = BTreeMap<Appearance, BTreeMap<String, TokenStyle>>;

impl PartialOrd for Appearance {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Appearance {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.is_dark().cmp(&other.is_dark())
    }
}

/// Themes installed together, such as the variants of one extension.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Collection {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub label: String,
    /// The appearance `colors` is for.
    pub appearance: Appearance,
    pub colors: Palette,
    /// The other appearance's colours, when it has both.
    pub variant: Option<Palette>,
    pub syntax: SyntaxStyles,
    pub collection: Option<Collection>,
    /// Made by the simple editor from a background and an accent.
    pub managed: bool,
    /// Styles for the web and Electron apps. Kept through edits and exports; not used here.
    pub css: Option<String>,
}

impl Theme {
    pub fn colors_for(&self, appearance: Appearance) -> Option<&Palette> {
        if appearance == self.appearance { Some(&self.colors) } else { self.variant.as_ref() }
    }

    /// The one appearance this theme has, or `None` when it has both.
    pub fn only_appearance(&self) -> Option<Appearance> {
        self.variant.is_none().then_some(self.appearance)
    }

    pub fn is_built_in(&self) -> bool {
        is_reserved(&self.id)
    }

    /// The theme as the JSON file other installs read.
    pub fn to_file(&self) -> String {
        #[derive(Serialize)]
        struct File<'a> {
            version: u8,
            id: &'a str,
            name: &'a str,
            appearance: Appearance,
            colors: &'a Palette,
            #[serde(skip_serializing_if = "Option::is_none")]
            variants: Option<BTreeMap<Appearance, &'a Palette>>,
            #[serde(skip_serializing_if = "Option::is_none")]
            collection: Option<&'a Collection>,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            managed: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            css: Option<&'a str>,
            #[serde(skip_serializing_if = "BTreeMap::is_empty")]
            syntax: &'a SyntaxStyles,
        }
        let other = self.appearance.other();
        let file = File {
            version: 1,
            id: &self.id,
            name: &self.label,
            appearance: self.appearance,
            colors: &self.colors,
            variants: self.variant.as_ref().map(|colors| BTreeMap::from([(other, colors)])),
            collection: self.collection.as_ref(),
            managed: self.managed,
            css: self.css.as_deref(),
            syntax: &self.syntax,
        };
        let json = serde_json::to_string_pretty(&file).unwrap_or_default();
        format!("{json}\n")
    }

    /// Reads a theme file, or says what is wrong with it.
    pub fn from_file(value: &Value) -> Result<Self, Problem> {
        let Some(file) = value.as_object() else {
            return fail("Theme files must contain a JSON object.");
        };
        if file.get("version").and_then(Value::as_f64) != Some(1.0) {
            let text = "This theme file uses an unsupported version. Expected {version}.";
            return Err(Problem::new(text).with("version", "1"));
        }
        let Some(label) = file.get("name").and_then(label) else {
            return fail("Theme files need a name (48 characters or fewer).");
        };
        let Some(appearance) = file.get("appearance").and_then(Appearance::parse) else {
            return fail("Theme files need an appearance of \"light\" or \"dark\".");
        };
        let Some(colors) = file.get("colors").and_then(Value::as_object) else {
            return fail("Theme files need a colors object.");
        };
        let id = match file.get("id") {
            None => id_from_name(&label),
            Some(Value::String(id)) if is_id(id) => id.clone(),
            Some(_) => {
                return fail("Theme ids may only contain lowercase letters, numbers, and hyphens.");
            }
        };
        if is_reserved(&id) {
            return Err(Problem::new("The theme id \"{id}\" is reserved.").with("id", id));
        }
        check_overrides(colors)?;
        let collection = file.get("collection").map(collection);
        if collection == Some(None) {
            return fail("Theme collections need a valid id and label.");
        }
        let css = match file.get("css") {
            None => None,
            Some(Value::String(css)) if css.encode_utf16().count() <= CSS_MAX => Some(css),
            Some(_) => {
                let text = "Theme CSS must be text of {max} characters or fewer.";
                return Err(Problem::new(text).with("max", CSS_MAX.to_string()));
            }
        };
        let base = match (file.get("canvas"), file.get("accent")) {
            (Some(canvas), Some(accent)) => {
                let seed = |name: &str, value: &Value| {
                    value.as_str().and_then(Oklch::parse).ok_or_else(|| {
                        Problem::new("The theme's \"{name}\" must be a literal CSS color.")
                            .with("name", name)
                    })
                };
                vivid::generate(appearance, seed("canvas", canvas)?, seed("accent", accent)?)
            }
            _ => fallback(appearance).clone(),
        };
        let mut variant = None;
        if let Some(variants) = file.get("variants") {
            let Some(variants) = variants.as_object() else {
                return fail("Theme variants must be an object.");
            };
            for (name, colors) in variants {
                let Some(of) = Appearance::parse(&json!(name)) else {
                    return fail("Theme variants may only be named \"light\" or \"dark\".");
                };
                if of == appearance {
                    let text =
                        "Theme variants must not repeat the base appearance \"{appearance}\".";
                    return Err(Problem::new(text).with("appearance", appearance.name()));
                }
                let Some(colors) = colors.as_object() else {
                    return fail("Theme colors must be objects.");
                };
                check_overrides(colors)?;
                variant = Some(fallback(of).clone().with_valid(colors));
            }
        }
        Ok(Self {
            id,
            label,
            appearance,
            colors: base.with_valid(colors),
            variant,
            syntax: syntax(file.get("syntax")),
            collection: collection.flatten(),
            managed: file.get("managed") == Some(&Value::Bool(true)),
            css: css.filter(|css| !css.is_empty()).cloned(),
        })
    }

    /// Reads a theme this app stored, forgiving parts a newer version wrote differently.
    pub(crate) fn from_stored(value: &Value) -> Option<Self> {
        let file = value.as_object()?;
        let id = file.get("id")?.as_str().filter(|id| is_id(id) && !is_reserved(id))?;
        let appearance = Appearance::parse(file.get("appearance")?)?;
        let read = |of: Appearance, value: &Value| {
            Some(fallback(of).clone().with_valid(value.as_object()?))
        };
        let other = appearance.other();
        let variant = file.get("variants").and_then(|variants| variants.get(other.name()));
        Some(Self {
            id: id.to_owned(),
            label: label(file.get("name")?)?,
            appearance,
            colors: read(appearance, file.get("colors")?)?,
            variant: variant.and_then(|colors| read(other, colors)),
            syntax: syntax(file.get("syntax")),
            collection: file.get("collection").and_then(collection),
            managed: file.get("managed") == Some(&Value::Bool(true)),
            css: file.get("css").and_then(Value::as_str).map(str::to_owned),
        })
    }

    /// A copy under another name, with the id that name gives. It leaves the collection.
    pub fn renamed(&self, name: &str) -> Result<Self, Problem> {
        let Some(label) = label(&json!(name)) else {
            return fail("Theme files need a name (48 characters or fewer).");
        };
        let id = id_from_name(&label);
        if is_reserved(&id) {
            return Err(Problem::new("The theme id \"{id}\" is reserved.").with("id", id));
        }
        Ok(Self { id, label, collection: None, ..self.clone() })
    }

    /// Code colours for the kit: `base` with what this theme sets for `appearance`.
    pub fn code_colors(&self, base: SyntaxTheme, appearance: Appearance) -> SyntaxTheme {
        const TYPES: [(&str, Syntax); 17] = [
            ("foreground", Syntax::Variable),
            ("variable", Syntax::Variable),
            ("keyword", Syntax::Keyword),
            ("string", Syntax::String),
            ("number", Syntax::Number),
            ("comment", Syntax::Comment),
            ("type", Syntax::Type),
            ("function", Syntax::Function),
            ("property", Syntax::Property),
            ("punctuation", Syntax::Punctuation),
            ("diff.plus", Syntax::Inserted),
            ("diff.minus", Syntax::Deleted),
            ("title", Syntax::Heading),
            ("link_uri", Syntax::Link),
            ("operator", Syntax::Operator),
            ("string.regex", Syntax::Regex),
            ("attribute", Syntax::Attribute),
        ];
        let Some(styles) = self.syntax.get(&appearance) else {
            return base;
        };
        TYPES.iter().fold(base, |mut theme, (name, kind)| {
            // `string.regex` without a style of its own takes the one for `string`.
            let parent = name.split('.').next().unwrap_or(name);
            let Some(style) = styles.get(*name).or_else(|| styles.get(parent)) else {
                return theme;
            };
            if let Some(color) = style.color.as_deref().and_then(Oklch::parse) {
                theme = theme.with(*kind, color.paint());
            }
            match style.font_weight {
                Some(weight) => theme.with_weight(*kind, f32::from(weight)),
                None => theme,
            }
        })
    }
}

fn shipped() -> &'static BTreeMap<String, BTreeMap<Appearance, Palette>> {
    static ALL: OnceLock<BTreeMap<String, BTreeMap<Appearance, Palette>>> = OnceLock::new();
    ALL.get_or_init(|| {
        type File = BTreeMap<String, BTreeMap<Appearance, Map<String, Value>>>;
        let file: File =
            serde_json::from_str(include_str!("palettes.json")).expect("palettes.json");
        let read = |(id, halves): (String, BTreeMap<Appearance, Map<String, Value>>)| {
            let halves = halves.into_iter().map(|(appearance, colors)| {
                (appearance, Palette::complete(&colors).expect("palettes.json sets every role"))
            });
            (id, halves.collect())
        };
        file.into_iter().map(read).collect()
    })
}

/// What roles a file leaves out look like: T3 Chat's colours.
pub fn fallback(appearance: Appearance) -> &'static Palette {
    &shipped()["t3-chat"][&appearance]
}

/// The app's own look with no theme chosen.
pub fn stock(appearance: Appearance) -> &'static Palette {
    &shipped()["t3-code"][&appearance]
}

/// [`stock`] as a theme, for cards and painting. Preferences name it by having no theme.
pub fn stock_theme() -> &'static Arc<Theme> {
    static THEME: OnceLock<Arc<Theme>> = OnceLock::new();
    THEME.get_or_init(|| {
        Arc::new(Theme {
            id: STOCK.to_owned(),
            label: "T3 Code".to_owned(),
            appearance: Appearance::Light,
            colors: stock(Appearance::Light).clone(),
            variant: Some(stock(Appearance::Dark).clone()),
            syntax: SyntaxStyles::new(),
            collection: None,
            managed: false,
            css: None,
        })
    })
}

/// Midnight, T3 Chat, Grove, Ocean, Ember and Iris.
pub fn built_in() -> &'static [Arc<Theme>] {
    static THEMES: OnceLock<Vec<Arc<Theme>>> = OnceLock::new();
    THEMES.get_or_init(|| {
        let labels = ["Midnight", "T3 Chat", "Grove", "Ocean", "Ember", "Iris"];
        let themes = BUILT_IN.iter().zip(labels).map(|(id, label)| {
            let halves = &shipped()[*id];
            let light = halves.get(&Appearance::Light);
            let dark = &halves[&Appearance::Dark];
            Arc::new(Theme {
                id: (*id).to_owned(),
                label: label.to_owned(),
                appearance: Appearance::of(light.is_none()),
                colors: light.unwrap_or(dark).clone(),
                variant: light.map(|_| dark.clone()),
                syntax: SyntaxStyles::new(),
                collection: None,
                managed: false,
                css: None,
            })
        });
        themes.collect()
    })
}

pub fn is_id(id: &str) -> bool {
    let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-';
    (1..=NAME_MAX).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(valid)
}

/// Whether an id belongs to the app, so no custom theme may take it.
pub fn is_reserved(id: &str) -> bool {
    RESERVED.contains(&id)
}

/// A theme's name in UTF-16 units, as the web counts it.
pub(crate) fn name_length(name: &str) -> usize {
    name.encode_utf16().count()
}

pub(crate) fn label(value: &Value) -> Option<String> {
    let name = value.as_str()?.trim();
    (1..=NAME_MAX).contains(&name_length(name)).then(|| name.to_owned())
}

pub(crate) fn collection(value: &Value) -> Option<Collection> {
    let id = value.get("id")?.as_str()?;
    let starts = id.starts_with(|c: char| c.is_ascii_alphanumeric());
    let valid = |c: u8| c.is_ascii_alphanumeric() || b".:-".contains(&c);
    (starts && id.len() <= 128 && id.bytes().all(valid))
        .then(|| Some(Collection { id: id.to_owned(), label: label(value.get("label")?)? }))?
}

fn check_overrides(colors: &Map<String, Value>) -> Result<(), Problem> {
    for (role, color) in colors {
        if Role::from_name(role).is_none() {
            let text = "\"{role}\" is not a supported theme color role.";
            return Err(Problem::new(text).with("role", role));
        }
        if color.as_str().and_then(Oklch::parse).is_none() {
            let text =
                "The color for \"{role}\" must be a literal CSS color such as oklch(0.62 0.2 280).";
            return Err(Problem::new(text).with("role", role));
        }
    }
    if colors.is_empty() {
        return fail("Add at least one color role to the theme file.");
    }
    Ok(())
}

fn syntax(value: Option<&Value>) -> SyntaxStyles {
    let style = |value: &Value| {
        let hex = |text: &&str| {
            let digits = text.strip_prefix('#').unwrap_or("");
            matches!(digits.len(), 6 | 8) && digits.bytes().all(|c| c.is_ascii_hexdigit())
        };
        let style = TokenStyle {
            color: value["color"].as_str().filter(hex).map(str::to_owned),
            font_style: value["font_style"]
                .as_str()
                .filter(|style| matches!(*style, "italic" | "normal"))
                .map(str::to_owned),
            font_weight: value["font_weight"]
                .as_u64()
                .filter(|weight| matches!(weight, 400 | 700))
                .map(|weight| weight as u16),
        };
        (style != TokenStyle::default()).then_some(style)
    };
    let read = |appearance: Appearance| {
        let styles = value?.get(appearance.name())?.as_object()?;
        let styles: BTreeMap<_, _> =
            styles.iter().filter_map(|(name, v)| Some((name.clone(), style(v)?))).collect();
        (!styles.is_empty()).then_some((appearance, styles))
    };
    Appearance::BOTH.into_iter().filter_map(read).collect()
}

fn normal_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.truncate(slug.trim_end_matches('-').len());
    slug
}

fn is_latin(c: char) -> bool {
    matches!(c, 'a'..='z' | 'A'..='Z' | 'ª' | 'º' | 'À'..='Ö' | 'Ø'..='ö' | 'ø'..='\u{2b8}'
        | '\u{1e00}'..='\u{1eff}' | '\u{2c60}'..='\u{2c7f}' | '\u{a722}'..='\u{a7ff}'
        | '\u{fb00}'..='\u{fb06}' | '\u{ff21}'..='\u{ff3a}' | '\u{ff41}'..='\u{ff5a}')
}

/// The id a theme's name gives it.
pub fn id_from_name(name: &str) -> String {
    let name = normal_name(name);
    if name.is_empty() {
        return "custom-theme".into();
    }
    let slug = slug(&name);
    let other_script = |c: char| c.is_alphanumeric() && !c.is_ascii_digit() && !is_latin(c);
    if !slug.is_empty() && !name.contains(other_script) {
        return slug[..slug.len().min(NAME_MAX)].to_owned();
    }
    // The slug drops other scripts, so these names hash to stay apart. The slug's end survives
    // the length cut because numbered copies are told apart by it.
    let hash = name
        .encode_utf16()
        .fold(2_166_136_261_u32, |hash, unit| (hash ^ u32::from(unit)).wrapping_mul(16_777_619));
    let hashed = format!("theme-{}", base36(hash));
    let start = slug.len().saturating_sub(NAME_MAX - hashed.len() - 1);
    match slug[start..].trim_start_matches('-') {
        "" => hashed,
        tail => format!("{hashed}-{tail}"),
    }
}

fn base36(mut value: u32) -> String {
    let mut digits = Vec::new();
    while value > 0 || digits.is_empty() {
        digits.push(char::from_digit(value % 36, 36).unwrap_or('0'));
        value /= 36;
    }
    digits.iter().rev().collect()
}

/// Gives an imported theme the id an older version stored the same theme under, so the import
/// still updates it.
pub(crate) fn with_installed_id(theme: Theme, installed: &[Arc<Theme>]) -> Theme {
    let name = normal_name(&theme.label);
    let slug = slug(&name);
    let slug = &slug[..slug.len().min(NAME_MAX)];
    let earlier = if is_reserved(slug) { format!("{slug}-vscode") } else { slug.to_owned() };
    let same_place = earlier.is_empty() || earlier == theme.id || theme.id != id_from_name(&name);
    if same_place || installed.iter().any(|known| known.id == theme.id) {
        return theme;
    }
    let known = installed.iter().any(|t| t.id == earlier && normal_name(&t.label) == name);
    if known { Theme { id: earlier, ..theme } } else { theme }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_the_web_app() {
        let reference: Value = serde_json::from_str(include_str!("reference.json")).unwrap();
        for pair in reference["ids"].as_array().unwrap() {
            assert_eq!(id_from_name(pair[0].as_str().unwrap()), pair[1], "{}", pair[0]);
        }
    }

    #[test]
    fn a_file_survives_export_and_import() {
        let file = json!({
            "version": 1, "name": "Two Tone", "appearance": "light",
            "colors": {"canvas": "#fafafa", "text": "rgb(20 20 20 / 90%)"},
            "variants": {"dark": {"canvas": "black"}},
            "collection": {"id": "pack.one:1", "label": "Pack"},
            "css": "body { color: red }", "managed": true,
            "syntax": {"dark": {"keyword": {"color": "#ff00aa", "font_weight": 700, "x": 1}}},
        });
        let theme = Theme::from_file(&file).unwrap();
        assert_eq!(theme.id, "two-tone");
        assert_eq!(theme.colors[Role::Accent], fallback(Appearance::Light)[Role::Accent]);
        let again: Value = serde_json::from_str(&theme.to_file()).unwrap();
        assert!(Theme::from_file(&again).unwrap() == theme, "import");
        assert!(Theme::from_stored(&again).unwrap() == theme, "stored");
    }

    #[test]
    fn a_bad_file_says_what_is_wrong() {
        let mut file = json!({"version": 1, "name": "A", "appearance": "dark", "colors": {}});
        let problem = |file: &Value| Theme::from_file(file).unwrap_err().text(&App::default());
        assert_eq!(problem(&file), "Add at least one color role to the theme file.");
        file["colors"] = json!({"canvass": "#000"});
        assert_eq!(problem(&file), "\"canvass\" is not a supported theme color role.");
        file["colors"] = json!({"canvas": "var(--x)"});
        let bad =
            "The color for \"canvas\" must be a literal CSS color such as oklch(0.62 0.2 280).";
        assert_eq!(problem(&file), bad);
        file["colors"] = json!({"canvas": "#000"});
        file["name"] = json!("Midnight");
        assert_eq!(problem(&file), "The theme id \"midnight\" is reserved.");
    }
}
