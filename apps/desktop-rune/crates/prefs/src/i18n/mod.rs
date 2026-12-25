//! Strings in the selected language, from the catalogs the web app ships.

mod message;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use rune::Tx;
use rune_i18n::LocaleFormats;
use serde_json::{Value, value::RawValue};
use t3_core::App;

use crate::client::{self, ClientSettingsChanged, TimestampFormat};
use message::{Node, Tree};

/// A language the app is translated into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Language {
    /// What the `language` setting holds.
    pub code: &'static str,
    /// Its own name for itself.
    pub name: &'static str,
    catalog: &'static str,
}

macro_rules! languages {
    ($($code:literal $name:literal,)+) => {
        &[$(Language {
            code: $code,
            name: $name,
            catalog: include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"), "/../../../web/src/i18n/translations/", $code, ".json"
            )),
        },)+]
    };
}

/// The choices for the `language` setting, beside `"system"`. English is first.
pub const LANGUAGES: &[Language] = languages![
    "en" "English",
    "de" "Deutsch",
    "es" "Español",
    "fr" "Français",
    "ja" "日本語",
    "ko" "한국어",
    "pl" "Polski",
    "pt-BR" "Português (Brasil)",
    "ru" "Русский",
    "sv" "Svenska",
    "zh" "中文（简体）",
];

/// Strings from [`t`] now come out in another language, or times in another format.
#[derive(Clone, Copy, Debug)]
pub struct LanguageChanged;

/// A value for a `{name}` in a message. Numbers choose plural forms and are written plainly; pass
/// [`Translator::count`] in a second name for one with separators.
#[derive(Clone, Debug, PartialEq)]
pub enum Arg<'a> {
    Text(Cow<'a, str>),
    Int(i64),
    Float(f64),
}

macro_rules! args {
    ($($from:ty => |$value:ident| $arg:expr,)+) => {
        $(impl<'a> From<$from> for Arg<'a> {
            fn from($value: $from) -> Self { $arg }
        })+
    };
}
args! {
    &'a str => |text| Self::Text(text.into()),
    &'a String => |text| Self::Text(text.as_str().into()),
    String => |text| Self::Text(text.into()),
    &'a Arc<str> => |text| Self::Text((&**text).into()),
    i32 => |number| Self::Int(number.into()),
    i64 => |number| Self::Int(number),
    u32 => |number| Self::Int(number.into()),
    u64 => |number| Self::Int(number.try_into().unwrap_or(i64::MAX)),
    usize => |number| Self::Int(number.try_into().unwrap_or(i64::MAX)),
    f64 => |number| Self::Float(number),
}

impl std::fmt::Display for Arg<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Int(number) => number.fmt(f),
            Self::Float(number) => number.fmt(f),
        }
    }
}

/// One language's strings and formats. Cheap to clone and usable on any thread; see [`tr`].
#[derive(Clone)]
pub struct Translator {
    language: Arc<Loaded>,
    pub(crate) clock: TimestampFormat,
}

struct Loaded {
    code: &'static str,
    formats: LocaleFormats,
    /// `None` for English, which is the source.
    catalog: Option<Catalog>,
    /// By context, then source text.
    seen: Mutex<HashMap<String, HashMap<String, Arc<Tree>>>>,
}

struct Catalog {
    by_key: HashMap<&'static str, &'static RawValue>,
    /// Shape of the English text to its key and variable names, for text whose exact key is not
    /// known: it has a context the caller left out, or has elements in it.
    by_shape: HashMap<String, (&'static str, Vec<String>)>,
}

impl Catalog {
    fn load(language: &Language) -> Self {
        let read = |text| serde_json::from_str::<HashMap<&str, &RawValue>>(text);
        let english = read(LANGUAGES[0].catalog).unwrap_or_default();
        let shapes = english.into_iter().filter_map(|(key, raw)| {
            let tree = message::from_catalog(&serde_json::from_str(raw.get()).ok()?);
            let (shape, names) = message::shape(&tree);
            Some((shape, (key, names.into_iter().map(str::to_owned).collect())))
        });
        let mut by_shape = HashMap::<_, (&str, Vec<String>)>::new();
        for (shape, entry) in shapes {
            // Any of several contexts will do, but always the same one.
            let kept = by_shape.entry(shape).or_insert_with(|| entry.clone());
            if entry.0 < kept.0 {
                *kept = entry;
            }
        }
        Self { by_key: read(language.catalog).unwrap_or_default(), by_shape }
    }

    fn find(&self, english: &Tree, context: Option<&str>) -> Option<Tree> {
        let entry = |key: &str| {
            let value: Value = serde_json::from_str(self.by_key.get(key)?.get()).ok()?;
            Some(message::from_catalog(&value))
        };
        let exact = entry(&message::key(english, context)).or_else(|| match english.as_slice() {
            [Node::Text(text)] => entry(&message::element_key(text)),
            _ => None,
        });
        exact.or_else(|| {
            let (shape, names) = message::shape(english);
            let (key, theirs) = self.by_shape.get(&shape)?;
            let mut tree = entry(key)?;
            message::rename(&mut tree, theirs, &names);
            Some(tree)
        })
    }
}

impl Loaded {
    fn new(language: &'static Language) -> Self {
        let english = language.code == "en";
        Self {
            code: language.code,
            formats: LocaleFormats::new(if english { "en-US" } else { language.code }),
            catalog: (!english).then(|| Catalog::load(language)),
            seen: Mutex::default(),
        }
    }

    fn message(&self, source: &str, context: Option<&str>) -> Arc<Tree> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let known = seen.get(context.unwrap_or_default()).and_then(|texts| texts.get(source));
        if let Some(known) = known {
            return known.clone();
        }
        let english = message::parse(source).unwrap_or_else(|| {
            debug_assert!(false, "the braces in this message do not add up: {source}");
            vec![Node::Text(source.into())]
        });
        let translated = self.catalog.as_ref().and_then(|all| all.find(&english, context));
        let tree = Arc::new(translated.unwrap_or(english));
        let texts = seen.entry(context.unwrap_or_default().into()).or_default();
        texts.insert(source.into(), tree.clone());
        tree
    }

    fn render(&self, tree: &Tree, args: &[(&str, Arg)], out: &mut String) {
        let arg = |name: &str| args.iter().find(|(key, _)| *key == name).map(|(_, value)| value);
        for node in tree {
            match node {
                Node::Text(text) => out.push_str(text),
                Node::Var(name) => match arg(name) {
                    Some(value) => out.push_str(&value.to_string()),
                    None => debug_assert!(false, "no value given for {{{name}}}"),
                },
                Node::Branch { var, plural, forms } => {
                    let form = |name: &str| forms.iter().find(|(form, _)| form == name);
                    let chosen = arg(var).and_then(|value| match value {
                        value if !plural => form(&value.to_string()),
                        Arg::Text(_) => None,
                        value => form(&format!("={value}")).or_else(|| form(self.plural(value))),
                    });
                    if let Some((_, tree)) = chosen.or_else(|| form("other")) {
                        self.render(tree, args, out);
                    }
                }
            }
        }
    }

    fn plural(&self, count: &Arg) -> &'static str {
        let category = match count {
            Arg::Int(count) => self.formats.plural_i64(*count),
            Arg::Float(count) => match rune_i18n::Decimal::try_from_f64_round_trip(*count) {
                Ok(count) => self.formats.plural_decimal(&count),
                Err(_) => return "other",
            },
            Arg::Text(_) => return "other",
        };
        category.suffix()
    }
}

impl Translator {
    /// `code` as the `language` setting holds it: a code, or `"system"`. Reads the catalog, some
    /// milliseconds of work, so call it off the UI thread. An unknown code is English.
    pub fn load(code: &str, clock: TimestampFormat) -> Self {
        let language = resolve(code, &rune_i18n::system_languages());
        Self { language: Arc::new(Loaded::new(language)), clock }
    }

    fn english(clock: TimestampFormat) -> Self {
        static ENGLISH: LazyLock<Arc<Loaded>> =
            LazyLock::new(|| Arc::new(Loaded::new(&LANGUAGES[0])));
        Self { language: ENGLISH.clone(), clock }
    }

    /// The language in use, as in [`LANGUAGES`].
    pub fn code(&self) -> &'static str {
        self.language.code
    }

    pub fn t(&self, source: &str, args: &[(&str, Arg)]) -> String {
        self.text(None, source, args)
    }

    /// Whether the text shows in this language, and not as the English it is written in.
    pub fn knows(&self, source: &str) -> bool {
        let english = || message::parse(source);
        self.language.catalog.is_none()
            || Some(&*self.language.message(source, None)) != english().as_ref()
    }

    /// [`Translator::t`] for text the web app gives a context, where the same English means
    /// different things.
    pub fn t_in(&self, context: &str, source: &str, args: &[(&str, Arg)]) -> String {
        self.text(Some(context), source, args)
    }

    fn text(&self, context: Option<&str>, source: &str, args: &[(&str, Arg)]) -> String {
        let mut out = String::with_capacity(source.len());
        self.language.render(&self.language.message(source, context), args, &mut out);
        out
    }

    /// Number and date formats for the language, for what [`Translator`] does not cover.
    pub fn formats(&self) -> &LocaleFormats {
        &self.language.formats
    }
}

/// Exact match first, then the same language elsewhere, but never Simplified Chinese for
/// Traditional.
fn resolve(setting: &str, system: &[String]) -> &'static Language {
    let find = |tag: &str| {
        let tag = tag.replace('_', "-").to_lowercase();
        let exact = LANGUAGES.iter().find(|language| language.code.to_lowercase() == tag);
        let mut parts = tag.split('-');
        let primary = parts.next().unwrap_or_default();
        let traditional =
            primary == "zh" && parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part));
        exact.or_else(|| {
            let same = |language: &&Language| language.code.split('-').next() == Some(primary);
            LANGUAGES.iter().find(same).filter(|_| !traditional)
        })
    };
    let found = match setting {
        "system" => system.iter().find_map(|tag| find(tag)),
        code => find(code),
    };
    found.unwrap_or(&LANGUAGES[0])
}

/// The selected language: `tr(app).tokens(1200)`. English until the chosen one has loaded.
pub fn tr(app: &App) -> Translator {
    app.try_get::<Translator>().cloned().unwrap_or_else(|| Translator::english(Default::default()))
}

/// The English text in the selected language, or as it is where nobody translated it. Use the
/// exact words of the web app, with its `{names}`:
///
/// ```ignore
/// t(app, "New thread in {project}", &[("project", name.into())]);
/// t(app, "{count, plural, one {{count} file} other {{count} files}}", &[("count", 3.into())]);
/// t!(app, "New thread in {project}", project = name);
/// ```
pub fn t(app: &App, source: &str, args: &[(&str, Arg)]) -> String {
    match app.try_get::<Translator>() {
        Some(translator) => translator.t(source, args),
        None => tr(app).t(source, args),
    }
}

/// [`t`] for text the web app gives a context (`msg("Open", { $context: "a verb" })`).
pub fn t_in(app: &App, context: &str, source: &str, args: &[(&str, Arg)]) -> String {
    tr(app).t_in(context, source, args)
}

/// [`t`](fn@crate::t) with named values: `t!(app, "Delete {name}?", name = title)`.
#[macro_export]
macro_rules! t {
    ($app:expr, $source:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::t($app, $source, &[$((stringify!($name), $crate::Arg::from($value))),*])
    };
}

pub(crate) fn register(app: &mut App) {
    app.insert(Translator::english(client::settings(app).timestamp_format));
    select(app);
    app.on::<ClientSettingsChanged>(|app, tx, changed| {
        let settings = client::settings(app);
        if settings.timestamp_format != changed.before.timestamp_format {
            let clock = settings.timestamp_format;
            app.get_mut::<Translator>().clock = clock;
            app.emit(tx, LanguageChanged);
        }
        if client::settings(app).language != changed.before.language {
            select(app);
        }
    });
}

/// Loads the chosen language on another thread, unless it is the one in use.
fn select(app: &mut App) {
    let setting = client::settings(app).language.clone();
    let chosen = resolve(&setting, &rune_i18n::system_languages());
    if chosen.code == tr(app).code() {
        return;
    }
    let Some(handle) = app.handle.clone() else {
        app.get_mut::<Translator>().language = Arc::new(Loaded::new(chosen));
        return;
    };
    std::thread::spawn(move || {
        let loaded = Arc::new(Loaded::new(chosen));
        handle.update(move |app: &mut App, tx: &mut Tx| {
            // Another language may have been picked meanwhile.
            if client::settings(app).language == setting {
                app.get_mut::<Translator>().language = loaded;
                app.emit(tx, LanguageChanged);
            }
        });
    });
}

#[cfg(test)]
mod tests;
