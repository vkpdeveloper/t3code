//! Text cut into words for matching what someone types. Case and accents make no difference.

use std::ops::Range;

use crate::matcher::{decompose, is_mark, plain};

/// A name a thread can be found by.
#[derive(Clone, Debug, Default)]
pub(crate) struct Field {
    chars: Vec<char>,
    /// The bytes of the original text each character came from.
    source: Vec<Range<usize>>,
    /// Runs of letters and digits, cut again at camelCase and where digits begin or end.
    words: Vec<Range<usize>>,
}

/// How far a token may stray from a whole word, by field.
#[derive(Clone, Copy, Default)]
pub(crate) struct Loose {
    /// Inside a word, or across several written apart.
    pub inside: bool,
    /// One slip of the finger.
    pub typo: bool,
}

pub(crate) const WHOLE: f32 = 1.0;

/// How well a token matched, from 0 to 1, and the characters it covers.
pub(crate) type Hit = (f32, Range<usize>);

pub(crate) fn fold(text: &str) -> Vec<char> {
    folded(text).into_iter().map(|(c, ..)| c).collect()
}

/// Each letter in lower case without its accents, where it came from, and whether it was a capital.
fn folded(text: &str) -> Vec<(char, Range<usize>, bool)> {
    let mut out = Vec::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let source = at..at + c.len_utf8();
        if c.is_ascii() {
            out.push((c.to_ascii_lowercase(), source, c.is_ascii_uppercase()));
            continue;
        }
        decompose(c, &mut |part| {
            if !is_mark(part) {
                let lower = part.to_lowercase().filter(|c| !is_mark(*c));
                out.extend(lower.map(|c| (plain(c), source.clone(), part.is_uppercase())));
            }
        });
    }
    out
}

pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3134f}')
}

impl Field {
    pub fn new(text: &str) -> Self {
        let letters = folded(text);
        let starts = |at: usize| {
            let (c, _, upper) = letters[at];
            let Some(&(before, _, upper_before)) = at.checked_sub(1).map(|at| &letters[at]) else {
                return true;
            };
            if before == '\'' && at >= 2 && letters[at - 2].0.is_alphanumeric() {
                return false;
            }
            !before.is_alphanumeric()
                || is_cjk(c)
                || is_cjk(before)
                || c.is_numeric() != before.is_numeric()
                || upper && !upper_before
                // The last capital of an acronym starts the next word: HTTPServer.
                || upper && letters.get(at + 1).is_some_and(|next| next.0.is_alphabetic() && !next.2)
        };
        let mut words: Vec<Range<usize>> = Vec::new();
        for (at, (letter, ..)) in letters.iter().enumerate() {
            if !letter.is_alphanumeric() {
                continue;
            }
            match words.last_mut() {
                Some(word) if word.end == at && !starts(at) => word.end = at + 1,
                _ => words.push(at..at + 1),
            }
        }
        let (chars, source) = letters.into_iter().map(|(c, source, _)| (c, source)).unzip();
        Self { chars, source, words }
    }

    pub fn is_named(&self, phrase: &[char]) -> bool {
        self.chars == phrase
    }

    /// Bytes of the original text.
    pub fn source(&self, chars: &Range<usize>) -> Range<usize> {
        self.source[chars.start].start..self.source[chars.end - 1].end
    }

    /// Where a phrase sits as whole words.
    pub fn phrase(&self, phrase: &[char]) -> Option<Range<usize>> {
        let whole = |at: &Range<usize>| self.edge(at.start) && self.edge(at.end);
        self.every(phrase).find(whole)
    }

    pub fn contains(&self, phrase: &[char]) -> bool {
        self.every(phrase).next().is_some()
    }

    fn every<'a>(&'a self, phrase: &'a [char]) -> impl Iterator<Item = Range<usize>> + 'a {
        let last = (self.chars.len() + 1).saturating_sub(phrase.len().max(1));
        let hit = move |at: &usize| self.chars[*at..*at + phrase.len()] == *phrase;
        let starts = 0..if phrase.is_empty() { 0 } else { last };
        starts.filter(hit).map(move |at| at..at + phrase.len())
    }

    /// Whether words meet, or one begins or ends, before character `at`.
    fn edge(&self, at: usize) -> bool {
        at == 0
            || at == self.chars.len()
            || !self.chars[at].is_alphanumeric()
            || !self.chars[at - 1].is_alphanumeric()
            || self.words.binary_search_by_key(&at, |word| word.start).is_ok()
    }

    pub fn best(&self, token: &[char], loose: Loose) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        let mut offer = |score: f32, at: Range<usize>| {
            if best.as_ref().is_none_or(|(held, _)| score > *held) {
                best = Some((score, at));
            }
        };
        for at in self.every(token) {
            let word = self.words.iter().find(|word| word.contains(&at.start));
            if self.edge(at.start) {
                let length = word.map_or(at.len(), |word| (word.end - at.start).max(at.len()));
                let part = 0.7 + 0.2 * at.len() as f32 / length as f32;
                offer(if self.edge(at.end) { WHOLE } else { part }, at);
            } else if loose.inside && token.len() >= 4 {
                offer(0.3, at);
            }
        }
        if best.is_none() && loose.inside {
            best = self.joined(token).map(|at| (0.6, at));
        }
        if best.is_none() && loose.typo {
            let slip = |word: &&Range<usize>| one_slip(token, &self.chars[(*word).clone()]);
            best = self.words.iter().find(slip).map(|word| (0.45, word.clone()));
        }
        best
    }

    /// "sidebarrow" for "sidebar row".
    fn joined(&self, token: &[char]) -> Option<Range<usize>> {
        (0..self.words.len()).find_map(|first| {
            let mut rest = token;
            let mut long = true;
            for (nth, word) in self.words[first..].iter().enumerate() {
                let letters = &self.chars[word.clone()];
                let start = self.words[first].start;
                if let Some(after) = rest.strip_prefix(letters) {
                    if after.is_empty() {
                        return (nth > 0).then_some(start..word.end);
                    }
                    rest = after;
                    long &= letters.len() >= 3;
                } else {
                    let enough = rest.len() >= 3 || first == 0 || long;
                    let fits = nth > 0 && letters.starts_with(rest) && enough;
                    return fits.then(|| start..word.start + rest.len());
                }
            }
            None
        })
    }
}

/// Whether two words differ by one letter added, dropped, changed or swapped with its neighbour.
/// Short words allow only a swap, or half of them would match.
fn one_slip(typed: &[char], word: &[char]) -> bool {
    if typed.len() < 3 || !typed.iter().any(|c| c.is_alphabetic()) || typed == word {
        return false;
    }
    let same = typed.iter().zip(word).take_while(|(a, b)| a == b).count();
    let (a, b) = (&typed[same..], &word[same..]);
    let swapped =
        a.len() == b.len() && a.len() >= 2 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..];
    if swapped {
        return same > 0 || typed.len() > 3;
    }
    if same == 0 || typed.len() <= 4 {
        return false;
    }
    match typed.len() as isize - word.len() as isize {
        0 => a[1..] == b[1..],
        1 => a[1..] == *b,
        -1 => *a == b[1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best(token: &str, text: &str) -> Option<(f32, String)> {
        let field = Field::new(text);
        let (score, at) = field.best(&fold(token), Loose { inside: true, typo: true })?;
        Some((score, text[field.source(&at)].to_owned()))
    }

    #[test]
    fn prefers_whole_words_then_starts_then_the_inside() {
        assert_eq!(best("side", "sidebar on the side"), Some((1.0, "side".into())));
        assert!(best("sid", "sidebar").is_some_and(|(score, _)| score > 0.7 && score < 0.9));
        assert_eq!(best("debar", "sidebar").map(|hit| hit.0), Some(0.3));
        assert_eq!(best("bar", "sidebar"), None);
        assert_eq!(best("cafe", "Café menu"), Some((1.0, "Café".into())));
        assert_eq!(best("server", "HTTPServer").map(|hit| hit.0), Some(1.0));
        assert_eq!(best("sidebarrow", "Fix sidebar row"), Some((0.6, "sidebar row".into())));
    }

    #[test]
    fn forgives_one_slip_in_longer_words_only() {
        assert_eq!(best("sidbear", "sidebar").map(|hit| hit.0), Some(0.45));
        assert_eq!(best("sidbar", "sidebar").map(|hit| hit.0), Some(0.45));
        assert_eq!(best("fxi", "fix it").map(|hit| hit.0), Some(0.45));
        assert_eq!(best("fox", "fix it"), None);
        assert_eq!(best("xidebar", "sidebar"), None);
    }
}
