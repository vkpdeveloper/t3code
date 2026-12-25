//! Which theme is on, the themes to choose from, and painting the app with the one in use.
//!
//! A choice has three parts, as in the web app: the mode (system, light or dark), a base theme, and
//! a theme for one appearance alone that wins over the base there. No base means T3 Code.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use rune::{ColorScheme, Cx, El, Provided, Tx, el, tok};
use rune_kit::Kit;
use rune_kit::syntax::SyntaxTheme;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use t3_core::{App, Slot};
use t3_prefs::{client, server, ui_state};

use crate::color::Oklch;
use crate::paint::{self, Tuning};
use crate::theme::{self, Appearance, Problem, Theme, fail};
use crate::vivid;

const CHOICE: &str = "appearance.theme";
const CUSTOM: &str = "appearance.themes";
const PUBLISHED: &str = "appearance.published-themes";
const ADOPTED: &str = "appearance.adopted-defaults";

/// Emitted after the app's colours changed, also while a theme is being edited.
#[derive(Clone, Copy, Debug)]
pub struct ThemeChanged;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    System,
    Light,
    Dark,
}

impl From<Appearance> for Mode {
    fn from(appearance: Appearance) -> Self {
        if appearance.is_dark() { Mode::Dark } else { Mode::Light }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Choice {
    mode: Mode,
    theme: Option<String>,
    halves: BTreeMap<Appearance, String>,
}

impl Default for Choice {
    /// Midnight for dark, T3 Code for light.
    fn default() -> Self {
        let halves = BTreeMap::from([(Appearance::Dark, theme::MIDNIGHT.to_owned())]);
        Self { mode: Mode::Dark, theme: None, halves }
    }
}

/// The defaults already taken from a server, so each is taken once and the person's own choice
/// then stays.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Adopted {
    theme: Option<String>,
    appearance: Option<String>,
}

struct Library {
    choice: Choice,
    /// As stored, including any a newer version wrote that this one cannot read.
    stored: Vec<Value>,
    custom: Vec<Arc<Theme>>,
    published_json: Value,
    published: Vec<Arc<Theme>>,
    system_dark: bool,
    /// The system's Increase Contrast setting.
    system_contrast: bool,
    preview: Option<(Arc<Theme>, Appearance)>,
    /// The kit as the widgets tuned it, before any theme's colours.
    tuned: Kit,
    painted: Option<Painted>,
    /// Replaced with every change of colours. See [`themed`].
    stamp: Provided<Stamp>,
}

struct Stamp;

#[derive(Clone, PartialEq)]
struct Painted {
    theme: Arc<Theme>,
    appearance: Appearance,
    tuning: Tuning,
}

pub(crate) fn register(app: &mut App) {
    let stored: Vec<Value> = ui_state::get(app, CUSTOM).unwrap_or_default();
    let published_json: Value = ui_state::get(app, PUBLISHED).unwrap_or_default();
    let library = Library {
        choice: ui_state::get(app, CHOICE).unwrap_or_default(),
        custom: read_stored(&stored),
        stored,
        published: read_published(&published_json),
        published_json,
        system_dark: true,
        system_contrast: false,
        preview: None,
        tuned: app.kit.clone(),
        painted: None,
        stamp: Provided::new(Stamp),
    };
    app.insert(library);
    paint_app(app);
    app.on::<client::ClientSettingsChanged>(|app, tx, _| repaint(app, tx, false));
    app.on::<server::ServerConfigChanged>(|app, tx, changed| {
        read_server(app, tx, &changed.environment);
    });
    app.on::<server::ServerSettingsChanged>(|app, tx, changed| {
        read_server(app, tx, &changed.environment);
    });
    app.fill(Slot::Overlay("appearance"), watch_system);
}

/// Only a view can see the system's appearance, so a change goes back through the handle.
fn watch_system(app: &App, cx: &mut Cx<App>) -> El {
    let now = (cx.system_dark(), cx.system_increased_contrast());
    let known = |library: &Library| (library.system_dark, library.system_contrast);
    if known(app.get::<Library>()) != now
        && let Some(handle) = &app.handle
    {
        handle.update(move |app: &mut App, tx| {
            let library = app.get_mut::<Library>();
            if known(library) != now {
                (library.system_dark, library.system_contrast) = now;
                repaint(app, tx, true);
            }
        });
    }
    el().absolute(0.0, 0.0).size(0.0, 0.0)
}

fn read_stored(stored: &[Value]) -> Vec<Arc<Theme>> {
    let mut seen = HashSet::new();
    let themes = stored.iter().filter_map(Theme::from_stored);
    themes.filter(|theme| seen.insert(theme.id.clone())).map(Arc::new).collect()
}

/// The themes a server publishes that this app can show. One under a built-in theme's id would
/// show its own colours on a card that turns on the built-in one, so those are dropped.
fn read_published(themes: &Value) -> Vec<Arc<Theme>> {
    let colors = |value: Option<&Value>| value.and_then(Value::as_object).cloned();
    let read = |file: &Value| {
        let text = |name: &str| file.get(name).and_then(Value::as_str);
        let id = text("id").filter(|id| !theme::is_reserved(id))?;
        let appearance = Appearance::parse(file.get("appearance")?)?;
        let other = appearance.other();
        let seed = |name: &str| text(name).and_then(Oklch::parse);
        let seeds = seed("canvas").zip(seed("accent"));
        let (own, variants) = (colors(file.get("colors")), file.get("variants"));
        let variant = variants.and_then(|variants| colors(variants.get(other.name())));
        let usable = |colors: &Map<String, Value>| {
            theme::stock(appearance).clone().with_valid(colors) != *theme::stock(appearance)
        };
        if seeds.is_none() && ![&own, &variant].into_iter().flatten().any(usable) {
            return None;
        }
        let base = match seeds {
            Some((canvas, accent)) => vivid::generate(appearance, canvas, accent),
            None => theme::stock(appearance).clone(),
        };
        // Colours set by hand open in the full editor: the simple one would write over them.
        let managed = seeds.is_some() && own.is_none() && variants.is_none();
        Some(Arc::new(Theme {
            id: id.to_owned(),
            label: text("name")?.to_owned(),
            appearance,
            colors: base.with_valid(&own.unwrap_or_default()),
            variant: variant.map(|colors| theme::stock(other).clone().with_valid(&colors)),
            syntax: BTreeMap::new(),
            collection: None,
            managed,
            css: text("css").filter(|css| !css.is_empty()).map(str::to_owned),
        }))
    };
    themes.as_array().into_iter().flatten().filter_map(read).collect()
}

/// Themes come from one server, the one whose settings the app shows by default.
fn read_server(app: &mut App, tx: &mut Tx, environment: &str) {
    if server::primary_environment(app).is_none_or(|primary| &*primary != environment)
        || !server::is_loaded(app, environment)
    {
        return;
    }
    let config = server::config(app, environment);
    let published = config.and_then(|config| config.get("environmentThemes")).cloned();
    if let Some(published) = published.filter(Value::is_array)
        && published != app.get::<Library>().published_json
    {
        ui_state::set(app, PUBLISHED, &published);
        let library = app.get_mut::<Library>();
        library.published = read_published(&published);
        library.published_json = published;
        repaint(app, tx, true);
    }
    adopt_defaults(app, tx, environment);
}

fn adopt_defaults(app: &mut App, tx: &mut Tx, environment: &str) {
    let settings = server::settings(app, environment);
    let (theme, theme_at) = (settings.default_theme.clone(), settings.default_theme_set_at.clone());
    let appearance = match settings.default_appearance {
        server::Appearance::Light => Some(Mode::Light),
        server::Appearance::Dark => Some(Mode::Dark),
        server::Appearance::System => Some(Mode::System),
        server::Appearance::Unset => None,
    };
    let appearance_at = settings.default_appearance_set_at.clone();
    let generation = |value: &str, set_at: &str| {
        if set_at.is_empty() { value.to_owned() } else { format!("{value}@{set_at}") }
    };
    let mut all: BTreeMap<String, Adopted> = ui_state::get(app, ADOPTED).unwrap_or_default();
    let adopted = all.entry(environment.to_owned()).or_default();
    let mut changed = false;
    // The mode first, so a newer theme with one appearance can still set its own.
    if let Some(mode) = appearance {
        let name = serde_json::to_string(&mode).unwrap_or_default();
        let next = generation(&name, &appearance_at);
        if adopted.appearance.as_ref() != Some(&next) {
            adopted.appearance = Some(next);
            changed = true;
            set_mode(app, tx, mode);
        }
    }
    let next = generation(&theme, &theme_at);
    if !next.is_empty() && adopted.theme.as_ref() != Some(&next) {
        let found = find(app, &theme);
        if theme.is_empty() || found.is_some() {
            adopted.theme = Some(next);
            changed = true;
            set_theme(app, tx, found.as_ref().map(|theme| theme.id.as_str()));
            let own_mode = appearance.is_none() || appearance_at < theme_at;
            if let Some(only) = found.and_then(|theme| theme.only_appearance()).filter(|_| own_mode)
            {
                set_mode(app, tx, only.into());
            }
        }
    }
    if changed {
        ui_state::set(app, ADOPTED, &all);
    }
}

pub fn mode(app: &App) -> Mode {
    app.get::<Library>().choice.mode
}

/// The theme for both appearances, or `None` for T3 Code.
pub fn base_theme(app: &App) -> Option<Arc<Theme>> {
    find(app, app.get::<Library>().choice.theme.as_deref()?)
}

/// The theme set for one appearance alone.
pub fn half(app: &App, appearance: Appearance) -> Option<Arc<Theme>> {
    let id = app.get::<Library>().choice.halves.get(&appearance)?;
    find(app, id).filter(|theme| theme.colors_for(appearance).is_some())
}

/// The id of the theme an appearance uses, or `None` for T3 Code.
pub fn owner(app: &App, appearance: Appearance) -> Option<String> {
    half(app, appearance).or_else(|| base_theme(app)).map(|theme| theme.id.clone())
}

/// The appearance the chosen theme shows now.
pub fn appearance(app: &App) -> Appearance {
    let library = app.get::<Library>();
    let wanted = match library.choice.mode {
        Mode::System => Appearance::of(library.system_dark),
        Mode::Light => Appearance::Light,
        Mode::Dark => Appearance::Dark,
    };
    if half(app, wanted).is_some() {
        return wanted;
    }
    base_theme(app).and_then(|theme| theme.only_appearance()).unwrap_or(wanted)
}

/// The theme on screen and the appearance it shows, including one being edited.
pub fn current(app: &App) -> (Arc<Theme>, Appearance) {
    if let Some(preview) = &app.get::<Library>().preview {
        return preview.clone();
    }
    let appearance = appearance(app);
    let theme = half(app, appearance).or_else(|| base_theme(app));
    (theme.unwrap_or_else(|| theme::stock_theme().clone()), appearance)
}

/// Builds a view whose memos are built again when the theme changes. Rune only does that by itself
/// between light and dark, so without this a kept row stays in the colours of the last theme.
pub fn themed(app: &App, cx: &mut Cx<App>, build: impl FnOnce(&mut Cx<App>) -> El) -> El {
    match app.try_get::<Library>() {
        Some(library) => cx.provide(&library.stamp, build),
        None => build(cx),
    }
}

/// Colours for code, with the ones the theme sets itself.
pub fn syntax_theme(app: &App) -> SyntaxTheme {
    // Scenes and tests draw code without this feature.
    if app.try_get::<Library>().is_none() {
        return SyntaxTheme::from_kit(&app.kit);
    }
    let (theme, appearance) = current(app);
    theme.code_colors(SyntaxTheme::from_kit(&app.kit), appearance)
}

pub fn find(app: &App, id: &str) -> Option<Arc<Theme>> {
    let id = match id {
        "t3-chat-dark" => "t3-chat",
        "t3-grove" => "grove",
        "t3-ocean" => "ocean",
        "t3-ember" => "ember",
        "t3-iris" => "iris",
        id => id,
    };
    let library = app.get::<Library>();
    let mut all = theme::built_in().iter().chain(&library.custom).chain(&library.published);
    all.find(|theme| theme.id == id).cloned()
}

pub fn custom(app: &App) -> &[Arc<Theme>] {
    &app.get::<Library>().custom
}

/// The server's themes, without those a custom theme of the same id stands in for.
pub fn published(app: &App) -> impl Iterator<Item = &Arc<Theme>> {
    let library = app.get::<Library>();
    let shadowed = |theme: &Arc<Theme>| library.custom.iter().any(|custom| custom.id == theme.id);
    library.published.iter().filter(move |theme| !shadowed(theme))
}

fn choose(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Choice)) {
    let choice = &mut app.get_mut::<Library>().choice;
    change(choice);
    let choice = choice.clone();
    ui_state::set(app, CHOICE, &choice);
    repaint(app, tx, true);
}

pub fn set_mode(app: &mut App, tx: &mut Tx, mode: Mode) {
    choose(app, tx, |choice| choice.mode = mode);
}

/// Uses a theme for both appearances. `None` is T3 Code.
pub fn set_theme(app: &mut App, tx: &mut Tx, id: Option<&str>) {
    choose(app, tx, |choice| {
        choice.theme = id.map(str::to_owned);
        choice.halves.clear();
    });
}

/// Uses a theme for one appearance and leaves the other as it is. `None` is T3 Code.
pub fn set_half(app: &mut App, tx: &mut Tx, appearance: Appearance, id: Option<&str>) {
    let base = base_theme(app).map(|theme| theme.id.clone());
    choose(app, tx, |choice| {
        match (id, base) {
            (Some(id), _) => {
                choice.halves.insert(appearance, id.to_owned());
            }
            // T3 Code has no id to put in a half, so the other half keeps the base theme.
            (None, Some(base)) => {
                choice.halves.remove(&appearance);
                choice.halves.entry(appearance.other()).or_insert(base);
                choice.theme = None;
            }
            (None, None) => {
                choice.halves.remove(&appearance);
            }
        }
    });
}

/// Turns a theme on wherever it has colours.
pub fn use_theme(app: &mut App, tx: &mut Tx, theme: &Theme) {
    if theme.id == theme::STOCK {
        return set_theme(app, tx, None);
    }
    match theme.only_appearance() {
        Some(appearance) => set_half(app, tx, appearance, Some(&theme.id)),
        None => set_theme(app, tx, Some(&theme.id)),
    }
}

fn save_custom(app: &mut App, tx: &mut Tx, stored: Vec<Value>) {
    ui_state::set(app, CUSTOM, &stored);
    let library = app.get_mut::<Library>();
    library.custom = read_stored(&stored);
    library.stored = stored;
    if let Some(primary) = server::primary_environment(app) {
        adopt_defaults(app, tx, &primary);
    }
    repaint(app, tx, true);
}

fn to_json(theme: &Theme) -> Value {
    serde_json::from_str(&theme.to_file()).unwrap_or_default()
}

fn has_id(stored: &Value, id: &str) -> bool {
    stored.get("id").and_then(Value::as_str) == Some(id)
}

fn in_collection(stored: &Value, id: &str) -> bool {
    stored.get("collection").and_then(|c| c.get("id")).and_then(Value::as_str) == Some(id)
}

fn already_installed(label: &str) -> Problem {
    Problem::new("A theme named \"{label}\" is already installed.").with("label", label)
}

pub fn install(app: &mut App, tx: &mut Tx, theme: &Theme) -> Result<(), Problem> {
    let mut stored = app.get::<Library>().stored.clone();
    if theme::is_reserved(&theme.id) {
        let text = "The theme id \"{id}\" is reserved.";
        return Err(Problem::new(text).with("id", theme.id.as_str()));
    }
    if stored.iter().any(|value| has_id(value, &theme.id)) {
        return Err(already_installed(&theme.label));
    }
    stored.push(to_json(theme));
    save_custom(app, tx, stored);
    Ok(())
}

/// Replaces the installed theme with the same id.
pub fn update(app: &mut App, tx: &mut Tx, theme: &Theme) -> Result<(), Problem> {
    let mut stored = app.get::<Library>().stored.clone();
    let Some(place) = stored.iter().position(|value| has_id(value, &theme.id)) else {
        let text = "The theme \"{label}\" is not installed.";
        return Err(Problem::new(text).with("label", theme.label.as_str()));
    };
    stored[place] = to_json(theme);
    save_custom(app, tx, stored);
    Ok(())
}

pub fn collection(app: &App, id: &str) -> Vec<Arc<Theme>> {
    let member = |theme: &&Arc<Theme>| theme.collection.as_ref().is_some_and(|c| c.id == id);
    custom(app).iter().filter(member).cloned().collect()
}

/// Puts `themes` where the collection was, or at the end. Fails if the collection is no longer
/// `expected`, as when it was edited during a download.
pub fn replace_collection(
    app: &mut App,
    tx: &mut Tx,
    id: &str,
    themes: &[Theme],
    expected: &[Arc<Theme>],
) -> Result<(), Problem> {
    if themes.is_empty() {
        return fail("A theme collection cannot be empty.");
    }
    if collection(app, id) != expected {
        return fail(
            "Your installed themes changed while this package was downloading. Try again.",
        );
    }
    let stored = &app.get::<Library>().stored;
    let others = || stored.iter().filter(|value| !in_collection(value, id));
    let taken = |theme: &&Theme| {
        theme::is_reserved(&theme.id) || others().any(|value| has_id(value, &theme.id))
    };
    if let Some(taken) = themes.iter().find(taken) {
        return Err(already_installed(&taken.label));
    }
    let place = stored.iter().position(|value| in_collection(value, id)).unwrap_or(stored.len());
    let mut next: Vec<Value> = others().cloned().collect();
    // Everything before the first member stays, so its place is the same in what is left.
    next.splice(place..place, themes.iter().map(to_json));
    save_custom(app, tx, next);
    Ok(())
}

pub fn remove(app: &mut App, tx: &mut Tx, ids: &[String]) {
    let gone = |id: &Option<String>| id.as_ref().is_some_and(|id| ids.contains(id));
    let library = app.get_mut::<Library>();
    if gone(&library.choice.theme) {
        library.choice.theme = None;
    }
    library.choice.halves.retain(|_, id| !ids.contains(id));
    let mut stored = library.stored.clone();
    let choice = library.choice.clone();
    stored.retain(|value| {
        value.get("id").and_then(Value::as_str).is_none_or(|id| !ids.iter().any(|gone| gone == id))
    });
    ui_state::set(app, CHOICE, &choice);
    save_custom(app, tx, stored);
}

/// Paints the app with a theme that is not saved, until called with `None`. `fade` is for a change
/// of theme or appearance: a colour being dragged has to keep up with the pointer.
pub fn preview(app: &mut App, tx: &mut Tx, theme: Option<(Theme, Appearance)>, fade: bool) {
    app.get_mut::<Library>().preview = theme.map(|(theme, shown)| (Arc::new(theme), shown));
    repaint(app, tx, fade);
}

/// The least contrast while the system asks for more.
const INCREASED_CONTRAST: u32 = 160;

fn tuning(app: &App) -> Tuning {
    let chosen = client::settings(app).appearance_contrast;
    let asked = app.get::<Library>().system_contrast;
    Tuning { contrast: if asked { chosen.max(INCREASED_CONTRAST) } else { chosen } }
}

/// Whether the colours are different now.
fn paint_app(app: &mut App) -> bool {
    let (theme, appearance) = current(app);
    let next = Painted { theme, appearance, tuning: tuning(app) };
    let library = app.get::<Library>();
    if library.painted.as_ref() == Some(&next) {
        return false;
    }
    let Some(paint) = paint::paint(&next.theme, appearance, next.tuning) else {
        return false;
    };
    let kit = paint::kit(&library.tuned, &paint);
    app.kit = kit;
    app.colors = paint.colors;
    let library = app.get_mut::<Library>();
    library.painted = Some(next);
    library.stamp = Provided::new(Stamp);
    true
}

fn repaint(app: &mut App, tx: &mut Tx, fade: bool) {
    // Through the handle, so windows opened later get it too.
    if let Some(handle) = &app.handle {
        handle.set_color_scheme(color_scheme(app));
    }
    if !paint_app(app) {
        return;
    }
    if fade {
        tx.color_motion(tok::motion::CALM);
    }
    app.emit(tx, ThemeChanged);
}

/// What the window's own frame and menus should look like. It follows the system only when the
/// themes chosen do.
fn color_scheme(app: &App) -> ColorScheme {
    let library = app.get::<Library>();
    let follows = library.preview.is_none()
        && library.choice.mode == Mode::System
        && Appearance::BOTH.into_iter().all(|of| {
            half(app, of).is_some()
                || base_theme(app).is_none_or(|theme| theme.colors_for(of).is_some())
        });
    match current(app).1 {
        _ if follows => ColorScheme::System,
        Appearance::Light => ColorScheme::Light,
        Appearance::Dark => ColorScheme::Dark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app() -> App {
        let mut app = App::default();
        register(&mut app);
        app
    }

    fn installed(app: &mut App, name: &str, appearance: &str) -> Theme {
        let file = json!({"version": 1, "name": name, "appearance": appearance,
            "colors": {"canvas": "#102030"}});
        let theme = Theme::from_file(&file).ok().unwrap();
        assert!(install(app, &mut Tx::default(), &theme).is_ok());
        theme
    }

    fn owners(app: &App) -> [Option<String>; 2] {
        Appearance::BOTH.map(|of| owner(app, of))
    }

    #[test]
    fn midnight_is_on_until_something_else_is_chosen() {
        let (mut app, tx) = (app(), &mut Tx::default());
        assert_eq!(current(&app).0.id, theme::MIDNIGHT);
        assert_eq!(app.colors.canvas, t3_core::theme::colors().canvas);
        set_mode(&mut app, tx, Mode::Light);
        assert_eq!(current(&app), (theme::stock_theme().clone(), Appearance::Light));
        set_theme(&mut app, tx, Some("grove"));
        assert_eq!(owners(&app), [Some("grove".into()), Some("grove".into())]);
    }

    #[test]
    fn one_appearance_can_go_back_to_the_stock_theme() {
        let (mut app, tx) = (app(), &mut Tx::default());
        set_theme(&mut app, tx, Some("ocean"));
        set_half(&mut app, tx, Appearance::Light, None);
        assert_eq!(owners(&app), [None, Some("ocean".into())]);
        set_half(&mut app, tx, Appearance::Dark, None);
        assert_eq!(owners(&app), [None, None]);
    }

    #[test]
    fn removing_a_theme_in_use_keeps_the_other_half() {
        let (mut app, tx) = (app(), &mut Tx::default());
        let mine = installed(&mut app, "Mine", "light");
        use_theme(&mut app, tx, &mine);
        assert_eq!(owners(&app), [Some("mine".into()), Some("midnight".into())]);
        remove(&mut app, tx, &["mine".into()]);
        assert_eq!(owners(&app), [None, Some("midnight".into())]);
        assert!(custom(&app).is_empty());
    }

    #[test]
    fn a_theme_with_one_appearance_wins_over_the_mode() {
        let (mut app, tx) = (app(), &mut Tx::default());
        installed(&mut app, "Night", "dark");
        set_theme(&mut app, tx, Some("night"));
        set_mode(&mut app, tx, Mode::Light);
        assert_eq!(appearance(&app), Appearance::Dark);
    }

    #[test]
    fn code_takes_the_colours_of_the_chosen_theme() {
        use rune_kit::syntax::Syntax;
        let (mut app, tx) = (app(), &mut Tx::default());
        let file = json!({"version": 1, "name": "Mine", "appearance": "dark",
            "colors": {"canvas": "#102030"},
            "syntax": {"dark": {"keyword": {"color": "#ff0000"}}}});
        let mine = Theme::from_file(&file).ok().unwrap();
        assert!(install(&mut app, tx, &mine).is_ok());
        use_theme(&mut app, tx, &mine);
        let after = syntax_theme(&app).color(Syntax::Keyword);
        assert_ne!(after, SyntaxTheme::from_kit(&app.kit).color(Syntax::Keyword));
    }

    #[test]
    fn published_themes_fill_in_what_they_leave_out() {
        let themes = read_published(&json!([
            {"id": "iris", "name": "Not Iris", "appearance": "dark", "canvas": "#000", "accent": "#f00"},
            {"id": "empty", "name": "Empty", "appearance": "dark"},
            {"id": "seeded", "name": "Seeded", "appearance": "dark", "canvas": "#000", "accent": "#f00"},
            {"id": "partial", "name": "Partial", "appearance": "light", "colors": {"canvas": "#eee", "nope": "#000"}},
        ]));
        let ids: Vec<_> = themes.iter().map(|theme| (theme.id.as_str(), theme.managed)).collect();
        assert_eq!(ids, [("seeded", true), ("partial", false)]);
        assert_eq!(
            themes[1].colors[crate::roles::Role::Text],
            theme::stock(Appearance::Light)[crate::roles::Role::Text]
        );
    }
}
