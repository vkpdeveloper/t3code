//! A list of downloadable models: search, languages, order, and one card each. Transcription and
//! reading aloud both show theirs with it.

use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, MenuItem, Placement, Popover, Toggle, font,
    menu, search_input,
};

use crate::voice::languages;
use crate::voice::speech::{Role, SpeechModel};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Recommended,
    Size,
    Accuracy,
    Speed,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Recommended => "Recommended",
            Self::Size => "Smallest",
            Self::Accuracy => "Most accurate",
            Self::Speed => "Fastest",
        }
    }
}

/// What the person narrowed one list to.
#[derive(Default)]
pub struct Filter {
    pub search: TextEdit,
    /// `None` starts from the language the person reads.
    pub languages: Option<Vec<String>>,
    pub sort: Sort,
    pub downloaded_only: bool,
    language_search: TextEdit,
}

impl Filter {
    pub fn languages(&self, spoken: &[String]) -> Vec<String> {
        self.languages.clone().unwrap_or_else(|| {
            let read = languages::preferred().into_iter();
            read.filter(|code| spoken.contains(code)).take(1).collect()
        })
    }

    pub fn finds(&self, words: &str) -> bool {
        fold(words).contains(&fold(self.search.text.trim()))
    }
}

fn fold(words: &str) -> String {
    words.to_lowercase()
}

const COMMON: &str =
    "en zh hi es fr bn pt id ur ru de ja mr vi te sw ha tr tl ta jw ko am th it gu kn yo";

/// Every language of a list, the person's first, then widely spoken ones, then by name.
pub fn order_languages(all: impl IntoIterator<Item = String>, read: &[String]) -> Vec<String> {
    let mut all: Vec<String> = all.into_iter().collect();
    all.sort();
    all.dedup();
    let rank = |code: &str| {
        let mut order = read.iter().map(String::as_str).chain(COMMON.split(' '));
        order.position(|known| known == code).unwrap_or(usize::MAX)
    };
    all.sort_by_cached_key(|code| (rank(code), languages::name(code).to_owned()));
    all
}

fn standing(model: &SpeechModel) -> u8 {
    match model.state.as_str() {
        _ if model.active => 0,
        "installed" => 1,
        "downloading" | "verifying" => 2,
        _ => 3,
    }
}

/// The models that match, in the order asked for.
pub fn matching<'a>(
    models: &'a [SpeechModel],
    filter: &Filter,
    languages: &[String],
    roles: &std::collections::HashMap<String, Role>,
    tier: &str,
) -> Vec<&'a SpeechModel> {
    let score = |model: &SpeechModel| match filter.sort {
        Sort::Size => model.size as f64,
        Sort::Accuracy => {
            let language = languages.first().map_or("en", String::as_str);
            let score = model.benchmark.as_ref().and_then(|it| it.accuracy.get(language));
            score.map_or(f64::INFINITY, |score| score.error_percent)
        }
        Sort::Speed => {
            let seconds = model.benchmark.as_ref().and_then(|it| it.seconds(tier));
            seconds.unwrap_or(f64::INFINITY)
        }
        Sort::Recommended => {
            let role = match roles.get(&model.id) {
                Some(Role::Recommended) => 0,
                Some(Role::Faster) => 1,
                Some(Role::Accurate) => 2,
                None => 3,
            };
            f64::from(standing(model) * 4 + role)
        }
    };
    let words = |model: &SpeechModel| {
        let spoken = model.languages.iter().flat_map(|code| [code, languages::name(code)]);
        let spoken: Vec<&str> = spoken.collect();
        format!("{} {} {}", model.name, model.description, spoken.join(" "))
    };
    let mut found: Vec<&SpeechModel> = models
        .iter()
        .filter(|model| {
            languages.iter().all(|language| model.languages.contains(language))
                && (!filter.downloaded_only || model.installed())
                && filter.finds(&words(model))
        })
        .collect();
    found.sort_by(|a, b| score(a).total_cmp(&score(b)).then_with(|| standing(a).cmp(&standing(b))));
    found
}

type Access = fn(&mut App) -> &mut Filter;

/// Search, languages and order above a list. `key` tells the two lists apart.
pub fn toolbar(
    app: &App,
    key: &'static str,
    label: &str,
    filter: &Filter,
    spoken: &[String],
    sorts: &[Sort],
    access: Access,
) -> El {
    let search = search_input(&filter.search, t(app, "Search models", &[]), FieldSize::Sm)
        .label(t(app, label, &[]))
        .on_edit(move |app: &mut App| &mut access(app).search)
        .on_key_preview(move |app: &mut App, event: &rune::KeyEvent, _: &mut Tx| {
            let search = &mut access(app).search;
            let clears = event.key == rune::Key::Escape && !search.text.is_empty();
            if clears {
                *search = TextEdit::default();
            }
            clears
        })
        .build(&app.kit);
    row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .child(row().grow(1.0).flex_basis(180.0).min_w(0.0).child(search))
        .child(languages_filter(app, key, filter, spoken, access))
        .child(sort_menu(app, key, filter, spoken, sorts, access))
}

fn languages_filter(
    app: &App,
    key: &'static str,
    filter: &Filter,
    spoken: &[String],
    access: Access,
) -> El {
    let chosen = filter.languages(spoken);
    let names: Vec<&str> = chosen.iter().map(|code| languages::name(code)).collect();
    let all = t(app, "All languages", &[]);
    let shown = if names.is_empty() { all.clone() } else { names.join(", ") };
    let hint =
        t(app, "Filter by language: {languagesLabel}", &[("languagesLabel", (&shown).into())]);
    let trigger = Button::new(shown)
        .key(format!("{key}-languages-button"))
        .size(ButtonSize::Sm)
        .lead(Icon::Languages)
        .tooltip(hint.clone())
        .build(app)
        .max_w(200.0);
    Popover::new(format!("{key}-languages")).label(hint).padding(6.0).width(240.0).build(
        app,
        trigger,
        || {
            let words = t_in(app, "spoken languages", "Search languages", &[]);
            let typed = fold(filter.language_search.text.trim());
            let search = search_input(&filter.language_search, words, FieldSize::Sm)
                .autofocus()
                .on_edit(move |app: &mut App| &mut access(app).language_search)
                .build(&app.kit);
            let choice = |id: &str, label: &str, on: bool, next: Vec<String>| {
                let toggle = Toggle::new(format!("{key}-language-{id}"), label, on)
                    .on_change(move |app, _, _| access(app).languages = Some(next.clone()))
                    .checkbox(app);
                row().w_full().px(8.0).py(5.0).child(toggle)
            };
            let mut list = col().w_full();
            if typed.is_empty() {
                list = list.child(choice("all", &all, chosen.is_empty(), Vec::new()));
            }
            let read = languages::preferred();
            let mut found = false;
            for code in order_languages(spoken.iter().cloned(), &read) {
                let name = languages::name(&code);
                if !code.contains(&typed) && !fold(name).contains(&typed) {
                    continue;
                }
                found = true;
                let on = chosen.contains(&code);
                let mut next = chosen.clone();
                if on {
                    next.retain(|known| *known != code);
                } else {
                    next.push(code.clone());
                }
                list = list.child(choice(&code, name, on, next));
            }
            if !found {
                list = list.child(quiet(app, t(app, "No languages match.", &[])).padding(8.0));
            }
            col().w_full().gap(6.0).child(search).child(
                col()
                    .key(format!("{key}-language-list"))
                    .w_full()
                    .max_h(288.0)
                    .scroll(ScrollSpec::default())
                    .child(list),
            )
        },
    )
}

fn sort_menu(
    app: &App,
    key: &'static str,
    filter: &Filter,
    spoken: &[String],
    sorts: &[Sort],
    access: Access,
) -> El {
    let now = t(app, filter.sort.label(), &[]);
    let hint = if filter.downloaded_only {
        "Sort and filter models: {sort}, downloaded only"
    } else {
        "Sort and filter models: {sort}"
    };
    let trigger = Button::new(now.clone())
        .key(format!("{key}-sort-button"))
        .size(ButtonSize::Sm)
        .lead(Icon::ArrowDownUp)
        .tooltip(t(app, hint, &[("sort", now.into())]))
        .build(app);
    let ranked = filter.languages(spoken);
    let ranked = languages::name(ranked.first().map_or("en", String::as_str));
    menu(app, &format!("{key}-sort"), trigger, |menu| {
        let items = sorts.iter().map(|&sort| {
            let label = if sort == Sort::Accuracy {
                t(app, "Most accurate in {language}", &[("language", ranked.into())])
            } else {
                t(app, sort.label(), &[])
            };
            MenuItem::new(label)
                .radio(filter.sort == sort)
                .on_select(move |app, _| access(app).sort = sort)
        });
        let menu = menu.placement(Placement::BottomEnd).label(t(app, "Sort by", &[]));
        menu.items(items).separator().item(
            MenuItem::new(t(app, "Downloaded only", &[]))
                .checked(filter.downloaded_only)
                .keep_open()
                .on_select(move |app, _| {
                    let filter = access(app);
                    filter.downloaded_only = !filter.downloaded_only;
                }),
        )
    })
}

/// The framed list the cards stand in.
pub fn list(app: &App, key: &str, label: &str, cards: Vec<El>, none: bool) -> El {
    let c = &app.colors;
    let mut inside = col().w_full();
    if none {
        inside = inside.child(quiet(app, t(app, "No models match.", &[])).padding(12.0));
    }
    for (at, card) in cards.into_iter().enumerate() {
        if at > 0 || none {
            inside = inside.child(t3_ui::settings_line(app));
        }
        inside = inside.child(card);
    }
    col()
        .key(key.to_owned())
        .w_full()
        .max_h(384.0)
        .radius(8.0)
        .border(1.0, c.hairline)
        .role("region")
        .label(t(app, label, &[]))
        .scroll(ScrollSpec::default())
        .child(inside)
}

pub fn quiet(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_muted).wrap()
}

/// `1234 MB`, the way both lists show sizes.
pub fn size(bytes: f64) -> String {
    format!("{:.0} MB", bytes / 1024.0 / 1024.0)
}

pub fn language_fact(app: &App, languages: &[String]) -> Option<String> {
    let one = languages.first()?;
    if languages.len() == 1 {
        return Some(languages::name(one).to_owned());
    }
    let words = "{count, plural, one {{count} language} other {{count} languages}}";
    Some(t(app, words, &[("count", languages.len().into())]))
}

#[must_use]
pub struct Card<'a> {
    pub name: &'a str,
    pub about: &'a str,
    pub linked: Option<&'a str>,
    pub badges: Vec<El>,
    pub facts: Vec<El>,
    /// How far a download is, and whether it is being verified.
    pub progress: Option<(u64, bool)>,
    pub error: Option<&'a str>,
    pub controls: Vec<El>,
    pub below: Option<El>,
}

impl Card<'_> {
    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let small = |words: String, ink: Color| text(words).font(font::SMALL).color(ink).wrap();
        let title = row()
            .w_full()
            .gap(6.0)
            .flex_wrap()
            .items_center()
            .child(text(self.name).font(font::BODY_MEDIUM).color(c.text).wrap())
            .children(self.badges);
        let about = (!self.about.is_empty()).then(|| small(self.about.to_owned(), c.text_muted));
        let linked = self.linked.map(|path| {
            small(t(app, "Using your file at {path}", &[("path", path.into())]), c.text_faint)
        });
        let facts = row().w_full().gap(10.0).flex_wrap().children(self.facts);
        let progress = self.progress.map(|(percent, verifying)| {
            let words = if verifying {
                t(app, "Verifying download…", &[])
            } else {
                t(app, "{percent}% downloaded", &[("percent", percent.into())])
            };
            let label = t(app, "{name} download progress", &[("name", self.name.into())]);
            let bar = t3_ui::progress(app, label, percent as f32 / 100.0);
            col().w_full().pt(4.0).gap(4.0).child(bar).child(small(words, c.text_muted))
        });
        let error = self.error.map(|why| small(why.to_owned(), c.error).role("alert"));
        let words = col()
            .grow(1.0)
            .flex_basis(220.0)
            .min_w(0.0)
            .gap(3.0)
            .child(title)
            .children(about)
            .children(linked)
            .child(facts)
            .children(progress)
            .children(error);
        let controls = row().gap(6.0).items_center().children(self.controls);
        let line = row().w_full().gap(12.0).flex_wrap().items_start().child(words).child(controls);
        col().w_full().padding(12.0).gap(12.0).child(line).children(self.below)
    }
}

pub fn fact(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_faint).wrap()
}

/// A mark with a word, explained when pointed at.
pub fn mark(app: &App, glyph: Icon, label: String, about: String) -> El {
    let c = &app.colors;
    row()
        .h(20.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .border(1.0, c.border)
        .focusable(true)
        .help(about)
        .child(t3_ui::icon(glyph, 12.0).color(c.text_muted))
        .child(text(label).font(font::SMALL).color(c.text_muted).nowrap())
}

pub enum Act {
    Cancel,
    Download,
    Use,
    Remove,
}

/// The buttons of a card for a model in `state`.
pub fn controls(
    app: &App,
    key: &str,
    name: &str,
    state: &str,
    selected: bool,
    linked: bool,
    [locked, cancels]: [bool; 2],
    act: impl Fn(&mut App, &mut Tx, Act) + Clone + 'static,
) -> Vec<El> {
    let named = |words: &str| t(app, words, &[("name", name.into())]);
    let button = |button: Button, id: &str| {
        button.key(format!("{key}-{id}")).kind(ButtonKind::Outline).size(ButtonSize::Sm)
    };
    let press = |what: fn() -> Act| {
        let act = act.clone();
        move |app: &mut App, tx: &mut Tx| act(app, tx, what())
    };
    let first = match state {
        "downloading" | "verifying" => {
            let label = named("Cancel {name} download");
            button(Button::icon(Icon::X, label), "cancel")
                .disabled(!cancels)
                .on_press(press(|| Act::Cancel))
        }
        "downloadable" => button(Button::new(t(app, "Download", &[])), "download")
            .lead(Icon::Download)
            .disabled(locked)
            .on_press(press(|| Act::Download)),
        _ if selected => {
            button(Button::new(t(app, "Selected", &[])), "use").lead(Icon::Check).disabled(true)
        }
        _ => button(Button::new(t(app, "Use model", &[])), "use")
            .disabled(locked)
            .on_press(press(|| Act::Use)),
    };
    let mut all = vec![first.build(app)];
    if state == "installed" {
        let (glyph, label) = if linked {
            (Icon::Unplug, "Stop using your {name} file; the file stays on disk")
        } else {
            (Icon::Trash2, "Delete {name}")
        };
        let remove = button(Button::icon(glyph, named(label)), "remove");
        all.push(remove.disabled(locked).on_press(press(|| Act::Remove)).build(app));
    }
    all
}

/// A field for files that are already on the server, instead of downloading them.
pub fn link_field(
    app: &App,
    key: &'static str,
    locked: bool,
    error: Option<&str>,
    link: impl Fn(&mut App, String, &mut Tx) + Clone + 'static,
) -> El {
    let path = crate::pages::controls::draft(app, key, "");
    let empty = path.text.trim().is_empty();
    let send = move |app: &mut App, tx: &mut Tx| {
        let path = crate::pages::controls::draft(app, key, "").text.trim().to_owned();
        if !locked && !path.is_empty() {
            link(app, path, tx);
        }
    };
    let label = t(app, "Path to a model file or folder already on this environment", &[]);
    let hint = t(app, "Already downloaded elsewhere? Paste the model file or folder path", &[]);
    let field = t3_ui::input(&path, label, FieldSize::Sm)
        .placeholder(hint)
        .on_edit(crate::pages::controls::drafting(key.to_owned(), String::new()))
        .on_submit(send.clone())
        .build(&app.kit);
    let button = Button::new(t(app, "Use existing", &[]))
        .key(format!("{key}-use"))
        .size(ButtonSize::Sm)
        .disabled(locked || empty)
        .on_press(send);
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0).w(0.0).child(field))
        .child(button.build(app));
    let error = error.map(|why| text(why).font(font::SMALL).color(app.colors.error).wrap());
    col().w_full().gap(4.0).child(line).children(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn model(id: &str, size: u64, state: &str, languages: &[&str]) -> SpeechModel {
        serde_json::from_value(json!({
            "id": id, "name": id, "description": "", "size": size, "languages": languages,
            "active": false, "state": state,
        }))
        .unwrap()
    }

    #[test]
    fn a_list_narrows_and_orders_as_asked() {
        let models = [
            model("Whisper", 900, "downloadable", &["en", "de"]),
            model("Parakeet", 600, "installed", &["en"]),
            model("Canary", 100, "downloadable", &["de"]),
        ];
        let roles = std::collections::HashMap::from([("Canary".to_owned(), Role::Recommended)]);
        let ids = |filter: &Filter, languages: &[&str]| {
            let languages: Vec<String> = languages.iter().map(|it| (*it).to_owned()).collect();
            let found = matching(&models, filter, &languages, &roles, "cpu");
            found.iter().map(|model| model.id.clone()).collect::<Vec<_>>()
        };
        let mut filter = Filter::default();
        assert_eq!(ids(&filter, &[]), ["Parakeet", "Canary", "Whisper"]);
        assert_eq!(ids(&filter, &["de"]), ["Canary", "Whisper"]);
        filter.sort = Sort::Size;
        filter.search.text = "GERMAN".into();
        assert_eq!(ids(&filter, &[]), ["Canary", "Whisper"]);
        filter.downloaded_only = true;
        assert!(ids(&filter, &[]).is_empty());
    }

    #[test]
    fn languages_the_person_reads_come_first() {
        let all = ["sv", "en", "af", "fr"].map(str::to_owned);
        assert_eq!(order_languages(all, &["sv".to_owned()]), ["sv", "en", "fr", "af"]);
    }
}
