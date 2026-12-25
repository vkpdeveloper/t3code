//! How well typed words match a title, its keywords and the other things known about a row.

use std::ops::Range;

/// Text ready to search: lowercase, without accents, and knowing where its words start.
#[derive(Clone, Debug, Default)]
pub struct Folded {
    chars: Vec<char>,
    /// Where each char came from in the original text, and one past the end.
    from: Vec<u32>,
    starts: Vec<bool>,
}

impl Folded {
    pub fn new(text: &str) -> Self {
        let mut folded = Self::default();
        let mut before: Option<char> = None;
        for (at, c) in text.char_indices() {
            let camel = before.is_some_and(|b| b.is_lowercase()) && c.is_uppercase();
            let start =
                c.is_alphanumeric() && (camel || before.is_none_or(|b| !b.is_alphanumeric()));
            for (i, lower) in c.to_lowercase().enumerate() {
                folded.chars.push(plain(lower));
                folded.from.push(at as u32);
                folded.starts.push(start && i == 0);
            }
            before = Some(c);
        }
        folded.from.push(text.len() as u32);
        folded
    }

    fn original(&self, range: Range<usize>) -> Range<usize> {
        self.from[range.start] as usize..self.from[range.end] as usize
    }

    fn word_end(&self, start: usize) -> usize {
        let rest = self.chars[start..].iter().zip(&self.starts[start..]).skip(1);
        start + 1 + rest.take_while(|(c, begins)| c.is_alphanumeric() && !**begins).count()
    }

    fn words(&self) -> impl Iterator<Item = Range<usize>> {
        let starts = self.starts.iter().enumerate().filter(|(_, begins)| **begins);
        starts.map(|(start, _)| start..self.word_end(start))
    }

    fn find(&self, needle: &[char]) -> impl Iterator<Item = usize> {
        let last = self.chars.len().checked_sub(needle.len()).filter(|_| !needle.is_empty());
        let places = last.map_or(0..0, |last| 0..last + 1);
        places.filter(move |&at| self.chars[at..].starts_with(needle))
    }
}

fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ğ' => 'g',
        'ì'..='ï' | 'ī' | 'į' | 'ı' => 'i',
        'ł' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'ş' | 'š' | 'ș' => 's',
        'ť' | 'ț' | 'ţ' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// Words that may be missing from what they match when others are there.
const FILLER: [&str; 11] = ["a", "an", "and", "for", "in", "of", "on", "the", "to", "with", "or"];

#[derive(Clone, Debug, Default)]
struct Token {
    chars: Vec<char>,
    optional: bool,
    phrase: bool,
}

/// What was typed, split into words. `"Quoted words"` stay together.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub text: String,
    chars: Vec<char>,
    tokens: Vec<Token>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        let text = typed.trim().to_owned();
        let fold = |part: &str| Folded::new(part).chars;
        let mut tokens = Vec::new();
        for (i, part) in text.split('"').enumerate() {
            if i % 2 == 1 {
                let chars = fold(part.trim());
                tokens.push(Token { chars, phrase: true, optional: false });
                continue;
            }
            tokens.extend(part.split_whitespace().map(|word| {
                let chars = fold(word);
                let optional = FILLER.iter().any(|filler| filler.chars().eq(chars.iter().copied()));
                Token { chars, optional, phrase: false }
            }));
        }
        tokens.retain(|token| !token.chars.is_empty());
        if tokens.iter().all(|token| token.optional) {
            tokens.iter_mut().for_each(|token| token.optional = false);
        }
        let chars = fold(&text.replace('"', ""));
        Self { text, chars, tokens }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Whether the text has all of it as it was typed.
    pub fn is_phrase_in(&self, text: &str) -> bool {
        Folded::new(text).find(&self.chars).next().is_some()
    }

    /// Where the words are in a longer text, as bytes, in order and apart.
    pub fn marks_in(&self, text: &str) -> Vec<Range<usize>> {
        let folded = Folded::new(text);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for token in self.tokens.iter().filter(|token| !token.optional) {
            let places = folded
                .find(&token.chars)
                .filter(|at| folded.starts[*at] || !token.chars[0].is_alphanumeric());
            ranges.extend(places.map(|at| folded.original(at..at + token.chars.len())));
        }
        ranges.sort_by_key(|range| range.start);
        ranges.dedup_by(|next, held| {
            let overlap = next.start <= held.end;
            if overlap {
                held.end = held.end.max(next.end);
            }
            overlap
        });
        ranges
    }

    /// The server only searches messages for a word of three letters or more.
    pub fn has_long_word(&self) -> bool {
        self.tokens.iter().any(|token| token.chars.len() >= 3)
    }
}

/// One thing a row can be found by. The first is its title.
pub struct Field<'a> {
    pub text: &'a Folded,
    pub weight: f32,
    /// Says where a row is rather than what it is, such as its project's name.
    pub context: bool,
}

impl<'a> Field<'a> {
    pub fn new(text: &'a Folded, weight: f32) -> Self {
        Self { text, weight, context: false }
    }

    pub fn context(text: &'a Folded, weight: f32) -> Self {
        Self { text, weight, context: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Match {
    /// 1 for whole words, up to 1.5 when it is exactly the title.
    pub quality: f32,
    pub whole_words: usize,
    /// Every word starts a word of something other than context.
    pub strong: bool,
    pub context_only: bool,
    /// The parts of the title that matched, as bytes.
    pub marks: Vec<Range<usize>>,
    /// The fields other than the title that had a word the title lacks.
    pub elsewhere: Vec<usize>,
}

const WORD_START: f32 = 0.7;
const TYPO: f32 = 0.45;
const JOINED: f32 = 0.6;
const MID_WORD: f32 = 0.3;

/// Matches when every word is in some field. `typos` also accepts one wrong letter in a long word.
pub fn match_fields(query: &Query, fields: &[Field], typos: bool) -> Option<Match> {
    let mut found = Match { strong: true, context_only: true, ..Match::default() };
    let mut counted = 0;
    for token in &query.tokens {
        let hits = fields.iter().enumerate().filter_map(|(i, field)| {
            let (quality, range) = token_match(token, field.text, i == 0, typos)?;
            Some((quality * field.weight, quality, i, range))
        });
        let best =
            hits.fold(None, |best: Option<(f32, f32, usize, Range<usize>)>, hit| match best {
                Some(best) if best.0 >= hit.0 => Some(best),
                _ => Some(hit),
            });
        let Some((score, quality, field, range)) = best else {
            if token.optional {
                continue;
            }
            return None;
        };
        counted += 1;
        found.quality += score;
        found.whole_words += usize::from(quality >= 1.0);
        found.strong &= quality >= WORD_START && !fields[field].context;
        found.context_only &= fields[field].context;
        if field == 0 {
            found.marks.push(fields[0].text.original(range));
        } else if !found.elsewhere.contains(&field) {
            found.elsewhere.push(field);
        }
    }
    if counted == 0 {
        return None;
    }
    found.quality /= counted as f32;
    found.marks.sort_by_key(|range| range.start);
    let title = &fields[0].text.chars;
    if *title == query.chars {
        found.quality += 0.5;
    } else if query.tokens.len() > 1 && fields[0].text.find(&query.chars).next().is_some() {
        found.quality += 0.25;
    }
    Some(found)
}

fn token_match(
    token: &Token,
    text: &Folded,
    title: bool,
    typos: bool,
) -> Option<(f32, Range<usize>)> {
    let needle = &token.chars;
    let mut best: Option<(f32, Range<usize>)> = None;
    for at in text.find(needle) {
        let end = at + needle.len();
        if text.starts[at] || !needle[0].is_alphanumeric() {
            let ends = text.chars.get(end).is_none_or(|c| !c.is_alphanumeric()) || text.starts[end];
            if ends {
                return Some((1.0, at..end));
            }
            let word = text.word_end(at).max(end) - at;
            let quality = WORD_START + 0.2 * needle.len() as f32 / word as f32;
            if best.as_ref().is_none_or(|(held, _)| quality > *held) {
                best = Some((quality, at..end));
            }
        } else if title && !token.phrase && needle.len() >= 4 && best.is_none() {
            best = Some((MID_WORD, at..end));
        }
    }
    if best.is_none() && !token.phrase && title && needle.len() >= 4 {
        // "pullrequest" finds "Pull request".
        best = joined(needle, text).map(|range| (JOINED, range));
    }
    if best.is_none() && typos && !token.phrase && needle.len() >= 4 {
        let near = text.words().find(|word| one_letter_off(needle, &text.chars[word.clone()]));
        best = near.map(|word| (TYPO, word));
    }
    best
}

fn joined(needle: &[char], text: &Folded) -> Option<Range<usize>> {
    let from = |start: usize| {
        let mut at = start;
        for wanted in needle {
            while text.chars.get(at).is_some_and(|c| !c.is_alphanumeric()) {
                at += 1;
            }
            if text.chars.get(at) != Some(wanted) {
                return None;
            }
            at += 1;
        }
        Some(start..at)
    };
    text.words().find_map(|word| from(word.start))
}

/// Whether `word`, or as much of it as was typed, differs by one wrong, missing, extra or swapped
/// letter. The first letter has to be right.
fn one_letter_off(typed: &[char], word: &[char]) -> bool {
    if typed[0] != word[0] {
        return false;
    }
    let same = typed.iter().zip(word).take_while(|(a, b)| a == b).count();
    let (rest, left) = (&typed[same..], &word[same..]);
    let (Some(_), Some(_)) = (rest.first(), left.first()) else {
        // Everything typed so far is right, with one letter too many at the end.
        return rest.len() == 1;
    };
    left[1..].starts_with(&rest[1..])
        || left[1..].starts_with(rest)
        || left.starts_with(&rest[1..])
        || (rest.len() > 1
            && left.len() > 1
            && rest[0] == left[1]
            && rest[1] == left[0]
            && left[2..].starts_with(&rest[2..]))
}

/// How good a match is, in steps. Small differences inside a step do not reorder groups.
pub fn class(quality: f32) -> u8 {
    match quality {
        q if q >= 1.5 => 3,
        q if q >= WORD_START => 2,
        q if q >= 0.4 => 1,
        _ => 0,
    }
}

/// Matches a row by its title, or less well by its keywords.
pub fn match_terms(query: &Query, title: &Folded, terms: &[Folded], typos: bool) -> Option<Match> {
    let titled = match_fields(query, &[Field::new(title, 1.0)], typos);
    if titled.as_ref().is_some_and(|found| found.quality >= WORD_START) || terms.is_empty() {
        return titled;
    }
    let short = query.chars.len() < 4;
    let fields: Vec<_> = [Field::new(title, 1.0)]
        .into_iter()
        .chain(terms.iter().map(|term| Field::new(term, if short { 0.8 } else { 0.6 })))
        .collect();
    // One keyword that has it all, or the words spread over title and keywords.
    let mut keyed = match_fields(query, &fields, false)
        .filter(|found| if short { found.whole_words == query.tokens.len() } else { found.strong });
    if let Some(found) = &mut keyed {
        found.quality = found.quality.min(0.65);
        found.strong = found.whole_words == query.tokens.len();
        found.elsewhere.clear();
    }
    match (titled, keyed) {
        (Some(a), Some(b)) => Some(if b.quality > a.quality { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// The bytes of `text` that show `query`, for a file whose match the server already decided:
/// the words where they stand, or else its letters in order.
pub fn letters(query: &str, text: &str) -> Vec<Range<usize>> {
    let (needle, folded) = (Folded::new(query.trim()), Folded::new(text));
    if let Some(at) = folded.find(&needle.chars).last() {
        return vec![folded.original(at..at + needle.chars.len())];
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    for wanted in needle.chars.iter().filter(|c| !c.is_whitespace()) {
        let Some(step) = folded.chars[at..].iter().position(|c| c == wanted) else {
            return Vec::new();
        };
        let hit = folded.original(at + step..at + step + 1);
        match ranges.last_mut() {
            Some(last) if last.end == hit.start => last.end = hit.end,
            _ => ranges.push(hit),
        }
        at += step + 1;
    }
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(typed: &str, title: &str) -> f32 {
        match_terms(&Query::new(typed), &Folded::new(title), &[], true).map_or(0.0, |m| m.quality)
    }

    #[test]
    fn closer_titles_rank_higher() {
        let titles = ["Settings", "Open settings", "Settingsview", "Resettings", "Sessions"];
        let scores: Vec<f32> = titles.iter().map(|title| quality("settings", title)).collect();
        assert!(scores.is_sorted_by(|a, b| a > b), "{scores:?}");
        assert!(quality("pullrequest", "Pull request") > 0.0);
        assert!(quality("uplaod", "Fix the upload") > 0.0);
        assert_eq!(quality("upload test", "Fix the upload"), 0.0);
        assert!(quality("fix for upload", "Fix upload") > 0.0);
        assert_eq!(quality("\"upload fix\"", "Fix upload"), 0.0);
    }

    #[test]
    fn marks_are_bytes_of_the_original() {
        let title = "Déjà vu Ärger";
        let found = match_terms(&Query::new("arg deja"), &Folded::new(title), &[], false).unwrap();
        let marked: Vec<&str> = found.marks.iter().map(|range| &title[range.clone()]).collect();
        assert_eq!(marked, ["Déjà", "Ärg"]);
    }
}
