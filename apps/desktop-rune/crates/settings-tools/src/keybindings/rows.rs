//! The list of shortcuts: what each row holds, what it clashes with and what a search finds.

use std::collections::BTreeSet;
use std::sync::Arc;

use rune::{Chord, ChordKey, KeyPlatform};
use t3_prefs::keys::{self, Binding, When};

use super::labels::{COMMANDS, sort_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Default,
    Custom,
    Project,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Custom => "Custom",
            Self::Project => "Project",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Row {
    pub id: String,
    pub command: Arc<str>,
    pub source: Source,
    pub unassigned: bool,
    /// What a reset puts back.
    pub default: Option<Binding>,
    /// `None` for a command that has no shortcut at all.
    pub binding: Option<Binding>,
}

impl Row {
    pub fn chord(&self) -> Option<Chord> {
        self.binding.as_ref().map(|binding| binding.chord)
    }

    pub fn when(&self) -> Option<&When> {
        self.binding.as_ref()?.when.as_ref()
    }
}

pub fn clause(when: Option<&When>) -> String {
    when.map(When::to_string).unwrap_or_default()
}

pub fn is_never(when: Option<&When>) -> bool {
    matches!(when, Some(When::Identifier { name }) if name == "false")
}

pub fn wire(chord: &Chord) -> String {
    keys::wire_text(chord).unwrap_or_default()
}

fn default_for(binding: &Binding, bindings: &[Binding], defaults: &[Binding]) -> Option<Binding> {
    let of_command = || defaults.iter().filter(|entry| entry.command == binding.command);
    // An edited row does not record which default it replaced. One the command still has, or that
    // is unassigned, cannot be it.
    let bound = |entry: &Binding| {
        bindings.iter().any(|other| {
            other.command == entry.command
                && other.chord == entry.chord
                && (other.when == entry.when || is_never(other.when.as_ref()))
        })
    };
    let find = |matches: &dyn Fn(&Binding) -> bool| {
        let free = of_command().find(|entry| matches(entry) && !bound(entry));
        free.or_else(|| of_command().find(|entry| matches(entry)))
    };
    let never = is_never(binding.when.as_ref());
    of_command()
        .find(|entry| *entry == binding)
        .or_else(|| of_command().find(|entry| never && entry.chord == binding.chord))
        .or_else(|| find(&|entry| entry.when == binding.when))
        .or_else(|| find(&|_| true))
        .cloned()
}

pub fn rows(bindings: &[Binding], defaults: &[Binding]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::with_capacity(bindings.len() + COMMANDS.len());
    for binding in bindings {
        let default = default_for(binding, bindings, defaults);
        let id = format!(
            "{} {} {}",
            binding.command,
            wire(&binding.chord),
            clause(binding.when.as_ref())
        );
        let source = if binding.command.starts_with("script.") {
            Source::Project
        } else if defaults.contains(binding) {
            Source::Default
        } else {
            Source::Custom
        };
        let same_keys = default.as_ref().is_some_and(|default| default.chord == binding.chord);
        let row = Row {
            command: binding.command.clone(),
            source,
            unassigned: same_keys && is_never(binding.when.as_ref()),
            default,
            binding: Some(binding.clone()),
            id,
        };
        match rows.iter_mut().find(|known| known.id == row.id) {
            Some(known) => *known = row,
            None => rows.push(row),
        }
    }
    for command in COMMANDS {
        if !bindings.iter().any(|binding| &*binding.command == *command) {
            rows.push(Row {
                id: (*command).to_owned(),
                command: (*command).into(),
                source: Source::Default,
                unassigned: true,
                default: None,
                binding: None,
            });
        }
    }
    rows.sort_by_cached_key(|row| {
        (sort_key(&row.command, str::to_owned), row.chord().map(|chord| wire(&chord)))
    });
    rows
}

/// Commands that run on the same keys in the same moments, each once.
pub fn conflicts(
    rows: &[Row],
    id: &str,
    chord: Option<Chord>,
    when: Option<&When>,
    label: impl Fn(&str) -> String,
) -> Vec<String> {
    let Some(chord) = chord else { return Vec::new() };
    let always = |when: Option<&When>| match when {
        None => true,
        Some(When::Identifier { name }) => name == "true",
        Some(_) => false,
    };
    let meet = |other: Option<&When>| {
        !is_never(when)
            && !is_never(other)
            && (always(when) || always(other) || clause(when) == clause(other))
    };
    let platform = KeyPlatform::current();
    let clash = |row: &&Row| {
        let same = row.chord().is_some_and(|other| other.same_keys(&chord, platform));
        row.id != id && same && meet(row.when())
    };
    let names: BTreeSet<_> = rows.iter().filter(clash).map(|row| label(&row.command)).collect();
    names.into_iter().collect()
}

/// Lower case without the common accents, so "creer" finds "Créer".
fn fold(text: &str) -> String {
    let plain = |letter: char| match letter {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' => 'o',
        'ù'..='ü' => 'u',
        other => other,
    };
    text.to_lowercase().chars().map(plain).collect()
}

fn token(part: &str) -> String {
    match fold(part).as_str() {
        "cmd" | "command" | "⌘" => "meta".into(),
        "control" | "⌃" => "ctrl".into(),
        "option" | "⌥" => "alt".into(),
        "⇧" => "shift".into(),
        "escape" => "esc".into(),
        other => other.to_owned(),
    }
}

const SYMBOLS: [char; 4] = ['⌘', '⌃', '⌥', '⇧'];

fn query_tokens(query: &str) -> Vec<String> {
    let mut spaced = String::new();
    for letter in query.chars() {
        if SYMBOLS.contains(&letter) {
            spaced.extend([' ', letter, ' ']);
        } else {
            spaced.push(letter);
        }
    }
    let split = |letter: char| letter == '+' || letter.is_whitespace();
    let mut tokens: Vec<_> =
        spaced.split(split).filter(|part| !part.is_empty()).map(token).collect();
    // A leading plus, two in a row, or one straight after a symbol means the plus key itself.
    let close: String = query.chars().filter(|letter| !letter.is_whitespace()).collect();
    let after_symbol =
        close.strip_suffix('+').is_some_and(|rest| rest.ends_with(SYMBOLS.as_slice()));
    if close.starts_with('+') || close.contains("++") || after_symbol {
        tokens.push("+".into());
    }
    tokens
}

fn chord_parts(chord: &Chord) -> Vec<String> {
    let written = wire(chord);
    let (held, plus) = match written.strip_suffix('+') {
        Some(rest) => (rest, true),
        None => (written.as_str(), false),
    };
    let mut parts: Vec<_> = held.split('+').filter(|part| !part.is_empty()).map(token).collect();
    if plus {
        parts.push("+".into());
    }
    parts.extend(chord.keycaps_on(KeyPlatform::current()).iter().map(|cap| token(cap)));
    parts
}

/// Whether a search finds the row: by any of its `names`, its keys, its condition in words or as
/// the file has it, or where it comes from.
pub fn matches(row: &Row, query: &str, names: &[&str], translate: impl Fn(&str) -> String) -> bool {
    let query = fold(query.trim());
    if query.is_empty() {
        return true;
    }
    if query == "+" {
        return row.chord().is_some_and(|chord| chord.key() == ChordKey::Char('+'));
    }
    let has = |text: &str| fold(text).contains(&query);
    let on_keys = |chord: Chord| {
        let tokens = query_tokens(&query);
        let parts = chord_parts(&chord);
        has(&wire(&chord))
            || has(&chord.label_on(KeyPlatform::current()))
            || (!tokens.is_empty() && tokens.iter().all(|token| parts.contains(token)))
    };
    let when = clause(row.when());
    has(&row.command)
        || names.iter().any(|name| has(name))
        || row.chord().is_some_and(on_keys)
        || (!when.is_empty() && has(&when))
        || row.when().is_some_and(|when| {
            let label = keys::when_label(when);
            has(&label) || has(&translate(&label))
        })
        || (row.unassigned && has(&translate("Unassigned")))
        || (!row.unassigned && when.is_empty() && has(&translate("Always")))
        || has(row.source.label())
        || has(&translate(row.source.label()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(command: &str, chord: &str, when: &str) -> Binding {
        Binding {
            command: command.into(),
            chord: Chord::parse(chord).unwrap(),
            when: (!when.is_empty()).then(|| When::parse(when).unwrap()),
        }
    }

    fn row<'a>(rows: &'a [Row], command: &str) -> &'a Row {
        rows.iter().find(|row| &*row.command == command).unwrap()
    }

    fn found(row: &Row, query: &str) -> bool {
        matches(row, query, &["Show or hide the diff", "Diff: Toggle"], str::to_owned)
    }

    #[test]
    fn rows_say_where_they_come_from() {
        let defaults = [binding("diff.toggle", "mod+d", "!terminalFocus")];
        let kept = rows(&defaults, &defaults);
        assert_eq!(row(&kept, "diff.toggle").source, Source::Default);
        assert!(row(&kept, "chat.new").unassigned);

        let mine = [
            binding("diff.toggle", "mod+shift+x", "!terminalFocus"),
            binding("script.test.run", "f5", ""),
        ];
        let mine = rows(&mine, &defaults);
        assert_eq!(row(&mine, "diff.toggle").source, Source::Custom);
        assert_eq!(row(&mine, "diff.toggle").default.as_ref(), Some(&defaults[0]));
        assert_eq!(row(&mine, "script.test.run").source, Source::Project);

        let off = rows(&[binding("diff.toggle", "mod+d", "false")], &defaults);
        assert!(row(&off, "diff.toggle").unassigned);
        assert_eq!(row(&off, "diff.toggle").default.as_ref(), Some(&defaults[0]));
    }

    #[test]
    fn shortcuts_clash_only_where_both_can_apply() {
        let bindings = [
            binding("diff.toggle", "mod+d", "!terminalFocus"),
            binding("terminal.split", "mod+d", "terminalFocus"),
            binding("chat.find", "mod+d", "false"),
            binding("chat.new", "mod+d", ""),
        ];
        let rows = rows(&bindings, &[]);
        let clashes = |command: &str| {
            let row = row(&rows, command);
            conflicts(&rows, &row.id, row.chord(), row.when(), str::to_owned)
        };
        assert_eq!(clashes("diff.toggle"), ["chat.new"]);
        assert_eq!(clashes("chat.new"), ["diff.toggle", "terminal.split"]);
        assert!(clashes("chat.find").is_empty());
    }

    #[test]
    fn a_search_reads_words_and_keys_however_they_are_written() {
        let bindings = [binding("diff.toggle", "ctrl+shift+d", "!terminalFocus")];
        let rows = rows(&bindings, &[]);
        let row = row(&rows, "diff.toggle");
        for query in [
            "hide the diff",
            "diff: toggle",
            "diff.toggle",
            "not in the terminal",
            "!terminalfocus",
            "shift ctrl",
            "control+shift+d",
            "⇧ d",
            "custom",
        ] {
            assert!(found(row, query), "{query}");
        }
        for query in ["alt+d", "unassigned", "always", "+", "ctrl++"] {
            assert!(!found(row, query), "{query}");
        }
    }
}
