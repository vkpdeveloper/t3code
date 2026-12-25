//! Words to spell the person's way, each with the misspellings that should become it.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_prefs::types::SpeechWord;
use t3_settings_general::scope;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, font, input, text_area};

use super::{VoicePage, state, within};
use crate::pages::controls::{draft, drafting, take_draft};
use crate::pages::scoped::{Scoped, field};

const LONGEST: usize = 50;
const MOST_WORDS: usize = 100;
const MOST_ALIASES: usize = 8;

/// The misspelling being typed.
pub struct Alias {
    editor: &'static str,
    term: String,
    edit: TextEdit,
}

fn normal(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn spellings(words: &[SpeechWord]) -> HashSet<String> {
    let all = words.iter().flat_map(|word| std::iter::once(&word.term).chain(&word.aliases));
    all.map(|spelling| spelling.to_lowercase()).collect()
}

/// The words with `typed` added, or `None` when there is nothing new or something is too long.
fn with_terms(words: &[SpeechWord], typed: &str) -> Option<Vec<SpeechWord>> {
    let mut seen = spellings(words);
    let mut all = words.to_vec();
    for term in typed.split([',', '\n']).map(normal) {
        if term.is_empty() || !seen.insert(term.to_lowercase()) {
            continue;
        }
        if term.chars().count() > LONGEST {
            return None;
        }
        all.push(SpeechWord { term, aliases: Vec::new() });
    }
    (all.len() > words.len() && all.len() <= MOST_WORDS).then_some(all)
}

fn with_alias(words: &[SpeechWord], term: &str, typed: &str) -> Option<Vec<SpeechWord>> {
    let alias = normal(typed);
    let taken = spellings(words).contains(&alias.to_lowercase());
    if alias.is_empty() || alias.chars().count() > LONGEST || taken {
        return None;
    }
    let mut all = words.to_vec();
    let word = all.iter_mut().find(|word| word.term == term)?;
    if word.aliases.len() >= MOST_ALIASES {
        return None;
    }
    word.aliases.push(alias);
    Some(all)
}

type Change = Rc<dyn Fn(&mut App, Vec<SpeechWord>, &mut Tx)>;

/// `key` tells editors apart and `label` names this one's words, as in "your dictionary".
pub fn editor(
    app: &App,
    key: &'static str,
    label: &str,
    words: &[SpeechWord],
    disabled: bool,
    change: impl Fn(&mut App, Vec<SpeechWord>, &mut Tx) + 'static,
) -> El {
    let change: Change = Rc::new(change);
    let label = t(app, label, &[]);
    let typed = draft(app, key, "");
    let ready = !disabled && with_terms(words, &typed.text).is_some();
    let add = {
        let (words, change) = (words.to_vec(), change.clone());
        move |app: &mut App, tx: &mut Tx| {
            let typed = draft(app, key, "");
            if let Some(all) = with_terms(&words, &typed.text).filter(|_| !disabled) {
                take_draft(app, key);
                change(app, all, tx);
            }
        }
    };
    let submit = add.clone();
    let name = t(app, "Add a word or phrase to the {label}", &[("label", label.as_str().into())]);
    let field = text_area(&typed, name, 1, 4)
        .placeholder(t(app, "Add words, separated by commas", &[]))
        .on_edit(drafting(key.to_owned(), String::new()))
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let adds = event.key == Key::Enter && !event.mods.shift;
            if adds {
                submit(app, tx);
            }
            adds
        })
        .build(&app.kit)
        .disabled(disabled);
    let button = Button::new(t(app, "Add", &[]))
        .key(format!("{key}-add"))
        .size(ButtonSize::Lg)
        .lead(Icon::Plus)
        .disabled(!ready)
        .on_press(add);
    let line = row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(el().grow(1.0).w(0.0).child(field))
        .child(button.build(app));
    let chips = (!words.is_empty()).then(|| {
        let entries = t(app, "{label} entries", &[("label", label.into())]);
        let chips = words.iter().map(|word| chip(app, key, words, word, disabled, &change));
        row().w_full().gap(6.0).flex_wrap().role("list").label(entries).children(chips)
    });
    col().w_full().gap(8.0).child(line).children(chips)
}

fn chip(
    app: &App,
    editor: &'static str,
    words: &[SpeechWord],
    word: &SpeechWord,
    disabled: bool,
    change: &Change,
) -> El {
    let c = &app.colors;
    let SpeechWord { term, aliases } = word;
    let named = |words: &str| t(app, words, &[("term", term.as_str().into())]);
    let small = |button: Button, id: &str| {
        button
            .key(format!("{editor}-{id}-{term}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
    };
    let typing = app.get::<VoicePage>().alias.as_ref();
    let typing = typing.filter(|alias| alias.editor == editor && alias.term == *term);
    let alias = if let Some(alias) = typing {
        let (words, own, change) = (words.to_vec(), term.clone(), change.clone());
        let field = input(&alias.edit, named("Alias for {term}"), FieldSize::Compact)
            .placeholder(t(app, "Misspelling", &[]))
            .on_edit_opt(|app: &mut App| Some(&mut state(app).alias.as_mut()?.edit))
            .on_change(|app: &mut App, _: &mut Tx| {
                if let Some(alias) = &mut state(app).alias {
                    within(&mut alias.edit, LONGEST);
                }
            })
            .on_key_preview(|app: &mut App, event: &KeyEvent, _: &mut Tx| {
                event.key == Key::Escape && state(app).alias.take().is_some()
            })
            .on_submit(move |app: &mut App, tx: &mut Tx| {
                let Some(alias) = &state(app).alias else { return };
                if let Some(all) = with_alias(&words, &own, &alias.edit.text) {
                    state(app).alias = None;
                    change(app, all, tx);
                }
            })
            .build(&app.kit);
        el().key(format!("{editor}-alias-field")).w(128.0).child(field).on_focus_within_change(
            |app: &mut App, inside: bool, _: &mut Tx| {
                if !inside {
                    state(app).alias = None;
                }
            },
        )
    } else {
        let own = term.clone();
        small(Button::new(t(app, "Alias", &[])), "alias")
            .tooltip(named("Add an alias for {term}"))
            .disabled(disabled || aliases.len() >= MOST_ALIASES)
            .on_press(move |app, tx| {
                let edit = TextEdit::default();
                state(app).alias = Some(Alias { editor, term: own.clone(), edit });
                tx.focus_next_in(format!("{editor}-alias-field"), true);
            })
            .build(app)
    };
    let (own, all, change) = (term.clone(), words.to_vec(), change.clone());
    let remove = small(Button::icon(Icon::X, named("Remove {term}")), "remove")
        .disabled(disabled)
        .on_press(move |app, tx| {
            let mut left = all.clone();
            left.retain(|word| word.term != own);
            change(app, left, tx);
        });
    let from = (!aliases.is_empty()).then(|| {
        let from = format!("← {}", aliases.join(", "));
        text(from).font(font::SMALL).color(c.text_muted).wrap().shrink()
    });
    row()
        .key(format!("{editor}-word-{term}"))
        .role("listitem")
        .max_w(480.0)
        .pl(10.0)
        .py(2.0)
        .gap(4.0)
        .items_center()
        .radius(8.0)
        .border(1.0, c.border)
        .child(text(term).font(font::SMALL_MEDIUM).color(c.text).wrap().shrink())
        .children(from)
        .child(alias)
        .child(remove.build(app))
}

/// The words everyone who dictates here shares.
pub fn shared(app: &App) -> El {
    let scoped = Scoped::new(app);
    let label = scope::scope(app).label;
    let (title, about, name) = if scoped.in_project() {
        let about = "Used by everyone who dictates in {label}.";
        let about = t(app, about, &[("label", label.into())]);
        ("Project dictionary", about, "project dictionary")
    } else {
        let about = t(app, "Used by everyone who dictates on this environment.", &[]);
        ("Shared dictionary", about, "shared dictionary")
    };
    let wire = "speechProjectCustomWords";
    let words = field!(speech_project_custom_words);
    let shown = scoped.shown(app, words.get).value;
    let locked = scoped.locked(app, wire).is_some();
    let row = scoped.row(app, "speech-project-dictionary", &t(app, title, &[]), wire, words);
    let editor = editor(app, "shared-words", name, &shown, locked, move |app, all, tx| {
        scoped.set(app, tx, words, all);
    });
    row.description(about).below(editor).build(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_words_are_split_tidied_and_never_repeated() {
        let words = with_terms(&[], "T3  Code, rune\nt3 code,, ").unwrap();
        let terms: Vec<&str> = words.iter().map(|word| word.term.as_str()).collect();
        assert_eq!(terms, ["T3 Code", "rune"]);
        let words = with_alias(&words, "rune", " roon ").unwrap();
        assert_eq!(words[1].aliases, ["roon"]);
        assert!(with_alias(&words, "T3 Code", "ROON").is_none());
        assert!(with_terms(&words, "Roon, rune").is_none());
        assert!(with_terms(&words, &"x".repeat(51)).is_none());
    }
}
