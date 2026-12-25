//! Names of imported themes: tidied up, told apart, and light and dark files joined by them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{self, Appearance, Problem, SyntaxStyles, Theme, id_from_name, name_length};

const NAME_MAX: usize = 48;

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// The name's id, kept clear of the built-in themes' ids.
pub fn free_id(label: &str) -> String {
    let id = id_from_name(label);
    if theme::is_reserved(&id) { format!("{id}-vscode") } else { id }
}

/// `solarized-dark` as "Solarized Dark". Names with spaces are already fine.
pub fn humanized(name: &str) -> String {
    let name = name.trim();
    if name.contains(char::is_whitespace) || !name.contains(['-', '_', '.']) {
        return name.to_owned();
    }
    let words = name.split(['-', '_', '.']).filter(|word| !word.is_empty()).map(|word| {
        let mut chars = word.chars();
        let first = chars.next().into_iter().flat_map(char::to_uppercase);
        first.chain(chars).collect::<String>()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// As much of a name as a theme may have, without cutting a character in half.
pub fn truncated(name: &str) -> String {
    let mut kept = String::new();
    let mut length = 0;
    for cluster in name.graphemes(true) {
        length += name_length(cluster);
        if length > NAME_MAX {
            break;
        }
        kept.push_str(cluster);
    }
    kept
}

fn without_appearance(label: &str) -> String {
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:light|dark)\b").unwrap());
    static EMPTY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\s*\)|\[\s*\]").unwrap());
    static OPENING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([(\[])\s+").unwrap());
    static CLOSING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+([)\]])").unwrap());
    let stripped = WORDS.replace_all(label, " ");
    if stripped == label {
        return label.to_owned();
    }
    let stripped = EMPTY.replace_all(&stripped, " ");
    let stripped = OPENING.replace_all(&stripped, "$1");
    let stripped = CLOSING.replace_all(&stripped, "$1");
    let edge = |c: char| c.is_whitespace() || "-\u{2013}\u{2014}:/|\u{b7}\u{2022}".contains(c);
    SPACES.replace_all(&stripped, " ").trim_matches(edge).to_owned()
}

type PairId<'a> = dyn Fn(&Theme, &Theme) -> String + 'a;

/// Joins "Name Light" and "Name Dark" into one theme with both appearances. `id` names the pair;
/// without it the pair's own name does.
pub fn paired(themes: Vec<Theme>, id: Option<&PairId<'_>>) -> Vec<Theme> {
    let keys: Vec<Option<String>> = themes
        .iter()
        .map(|theme| {
            let key = without_appearance(&theme.label);
            let named = key != theme.label && key.contains(char::is_alphanumeric);
            (theme.variant.is_none() && named).then_some(key)
        })
        .collect();
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (place, key) in keys.iter().enumerate() {
        if let Some(key) = key {
            groups.entry(key.clone()).or_default().push(place);
        }
    }
    // Names that differ only in case pair up when exactly two are left over.
    let mut lone: HashMap<String, Vec<String>> = HashMap::new();
    for (key, _) in groups.iter().filter(|(_, members)| members.len() == 1) {
        lone.entry(key.to_lowercase()).or_default().push(key.clone());
    }
    for keys in lone.into_values().filter(|keys| keys.len() == 2) {
        let mut places: Vec<usize> =
            keys.iter().filter_map(|key| groups.remove(key)).flatten().collect();
        places.sort_unstable();
        // The pair is named as the first one spells it.
        if let Some(name) = places.first().and_then(|first| keys_at(&keys, &themes[*first])) {
            groups.insert(name, places);
        }
    }

    let mut joined: HashMap<usize, Option<Theme>> = HashMap::new();
    for (name, places) in groups {
        let [first, second] = places[..] else {
            continue;
        };
        let (a, b) = (&themes[first], &themes[second]);
        let (light, dark) = if a.appearance.is_dark() { (b, a) } else { (a, b) };
        let same_css = light.css.is_none() || dark.css.is_none() || light.css == dark.css;
        let name = name.trim().to_owned();
        if light.appearance == dark.appearance || !same_css || name_length(&name) > NAME_MAX {
            continue;
        }
        let mut syntax: SyntaxStyles = light.syntax.clone();
        syntax.extend(dark.syntax.clone());
        let pair = Theme {
            id: id.map_or_else(|| free_id(&name), |id| id(light, dark)),
            label: name,
            appearance: Appearance::Light,
            colors: light.colors.clone(),
            variant: Some(dark.colors.clone()),
            syntax,
            collection: None,
            managed: false,
            css: light.css.clone().or_else(|| dark.css.clone()),
        };
        joined.insert(first, Some(pair));
        joined.insert(second, None);
    }
    let places = themes.into_iter().enumerate();
    places.filter_map(|(place, theme)| joined.remove(&place).unwrap_or(Some(theme))).collect()
}

fn keys_at(keys: &[String], theme: &Theme) -> Option<String> {
    let own = without_appearance(&theme.label);
    keys.iter().find(|key| **key == own).cloned()
}

/// `label` with `suffix`, shortened so that the suffix still counts in the name's id.
pub fn numbered(label: &str, suffix: &str) -> String {
    let suffix_id = id_from_name(suffix);
    let mut stem = label;
    while !stem.is_empty() {
        let short = stem.trim_end();
        let name = format!("{short}{suffix}");
        let id = id_from_name(&name);
        let counted = id.rsplit('-').next() == Some(suffix_id.as_str());
        if name_length(&name) <= NAME_MAX && counted && id != id_from_name(short) {
            return name;
        }
        let last = stem.graphemes(true).next_back().map_or(0, str::len);
        stem = &stem[..stem.len() - last];
    }
    suffix.trim_start().to_owned()
}

/// Renames themes that would share an id: after their file first, then with a number.
pub fn told_apart(entries: Vec<(Theme, Option<String>)>) -> Vec<Theme> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (theme, _) in &entries {
        *counts.entry(theme.id.clone()).or_default() += 1;
    }
    let renamed: Vec<Theme> = entries
        .into_iter()
        .map(|(theme, file)| {
            let stem = file.as_deref().map(file_stem).filter(|_| counts[&theme.id] > 1);
            let name = stem.map(humanized);
            let name = name.filter(|name| name.to_lowercase() != theme.label.to_lowercase());
            name.and_then(|name| theme.renamed(&truncated(&name)).ok()).unwrap_or(theme)
        })
        .collect();
    let ids: HashSet<String> = renamed.iter().map(|theme| theme.id.clone()).collect();
    let mut seen = HashSet::new();
    renamed
        .into_iter()
        .map(|theme| {
            if seen.insert(theme.id.clone()) {
                return theme;
            }
            let free = (2..100).find_map(|number| {
                let copy = theme.renamed(&numbered(&theme.label, &format!(" {number}"))).ok()?;
                (!ids.contains(&copy.id) && !seen.contains(&copy.id)).then_some(copy)
            });
            let theme = free.unwrap_or(theme);
            seen.insert(theme.id.clone());
            theme
        })
        .collect()
}

pub fn file_stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// A copy under a name no installed theme has, for "Keep both".
pub fn copy_of(
    theme: &Theme,
    preferred: Option<&str>,
    installed: &[Arc<Theme>],
) -> Result<Theme, Problem> {
    let free = |copy: &Theme| {
        let id = theme::with_installed_id(copy.clone(), installed).id;
        installed.iter().all(|known| known.id != id)
    };
    if let Some(name) = preferred.map(|name| truncated(name).trim_end().to_owned())
        && !name.is_empty()
        && name.to_lowercase() != theme.label.to_lowercase()
        && let Some(copy) = theme.renamed(&name).ok().filter(free)
    {
        return Ok(copy);
    }
    for number in 1..100 {
        let copy = theme.renamed(&numbered(&theme.label, &format!(" ({number})")))?;
        if free(&copy) {
            return Ok(copy);
        }
    }
    let text = "Too many copies of \"{label}\".";
    Err(Problem::new(text).with("label", theme.label.as_str()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn named(label: &str, appearance: Appearance) -> Theme {
        let file = json!({"version": 1, "name": label, "appearance": appearance,
            "colors": {"canvas": "#123"}});
        Theme::from_file(&file).ok().unwrap()
    }

    #[test]
    fn light_and_dark_files_join_into_one_theme() {
        use Appearance::{Dark, Light};
        let themes = vec![
            named("Aurora Dark", Dark),
            named("Solo", Dark),
            named("aurora (Light)", Light),
            named("Twin Dark", Dark),
            named("Twin Dark (dark)", Dark),
        ];
        let joined = paired(themes, None);
        let labels: Vec<_> =
            joined.iter().map(|t| (t.label.as_str(), t.variant.is_some())).collect();
        let expected =
            [("Aurora", true), ("Solo", false), ("Twin Dark", false), ("Twin Dark (dark)", false)];
        assert_eq!(labels, expected);
    }

    #[test]
    fn names_that_clash_are_numbered() {
        let themes = ["one.json", "two-tone.json", "one.json"]
            .map(|file| (named("Same", Appearance::Dark), Some(file.to_owned())));
        let labels: Vec<_> = told_apart(themes.into()).into_iter().map(|t| t.label).collect();
        assert_eq!(labels, ["one", "Two Tone", "one 2"]);
    }
}
