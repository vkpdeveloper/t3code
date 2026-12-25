//! Finds a query in text the way the server does, so marks land on the matches it counted: case,
//! curly quotes, runs of whitespace and composed or decomposed accents make no difference.

use std::ops::Range;

use icu_normalizer::properties::{
    CanonicalCombiningClassMapBorrowed, CanonicalCompositionBorrowed,
    CanonicalDecompositionBorrowed, Decomposed,
};

const DOT_ABOVE: char = '\u{307}';

/// One folded character and the source character it came from.
struct Folded {
    char: char,
    source: Range<usize>,
}

/// Byte ranges of every match, left to right and never overlapping.
pub fn ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle: Vec<char> = fold(query.trim()).into_iter().map(|c| c.char).collect();
    let Some(&first) = needle.first() else { return Vec::new() };
    let hay = fold(text);
    let accented = needle.iter().any(|c| !c.is_ascii());
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= hay.len() {
        let end = at + needle.len();
        let hit = hay[at].char == first
            && hay[at..end].iter().map(|c| c.char).eq(needle.iter().copied())
            && (at == 0 || hay[at - 1].source != hay[at].source)
            && ends_whole(&hay, end, accented);
        if hit {
            found.push(hay[at].source.start..hay[end - 1].source.end);
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

/// Whether a match may stop before `end`: not halfway through a character, nor before an accent
/// that belongs to its last letter.
fn ends_whole(hay: &[Folded], end: usize, accented: bool) -> bool {
    let Some(next) = hay.get(end) else { return true };
    let last = &hay[end - 1];
    if next.source == last.source {
        return false;
    }
    if next.char.is_ascii() || !continues(next.char) {
        return true;
    }
    !accented && CanonicalCompositionBorrowed::new().compose(last.char, next.char).is_none()
}

/// Combining marks, and the vowels and finals of a Hangul syllable written in pieces.
fn continues(c: char) -> bool {
    is_mark(c) || matches!(c, '\u{1161}'..='\u{1175}' | '\u{11a8}'..='\u{11c2}')
}

pub(crate) fn is_mark(c: char) -> bool {
    !c.is_ascii() && CanonicalCombiningClassMapBorrowed::new().get_u8(c) != 0
}

fn fold(text: &str) -> Vec<Folded> {
    let mut out: Vec<Folded> = Vec::with_capacity(text.len());
    for (start, c) in text.char_indices() {
        let source = start..start + c.len_utf8();
        match (c, out.last_mut()) {
            (c, Some(last)) if c.is_whitespace() && last.char == ' ' => {
                last.source.end = source.end
            }
            (c, _) if c.is_whitespace() => out.push(Folded { char: ' ', source }),
            // Turkish İ is a plain i here, however it is written.
            (DOT_ABOVE, Some(last)) if last.char == 'i' => last.source.end = source.end,
            ('İ', _) => out.push(Folded { char: 'i', source }),
            (c, _) if c.is_ascii() => out.push(Folded { char: c.to_ascii_lowercase(), source }),
            (c, _) => decompose(c, &mut |part| {
                let lower = part.to_lowercase().map(plain);
                out.extend(lower.map(|char| Folded { char, source: source.clone() }));
            }),
        }
    }
    out
}

pub(crate) fn plain(c: char) -> char {
    match c {
        'ς' => 'σ',
        '‘' | '’' => '\'',
        '“' | '”' => '"',
        c => c,
    }
}

/// Splits a character into its letter and marks, all the way down.
pub(crate) fn decompose(c: char, each: &mut dyn FnMut(char)) {
    match CanonicalDecompositionBorrowed::new().decompose(c) {
        Decomposed::Default => each(c),
        Decomposed::Singleton(one) => decompose(one, each),
        Decomposed::Expansion(first, second) => {
            decompose(first, each);
            decompose(second, each);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ranges;

    fn hits<'a>(text: &'a str, query: &str) -> Vec<&'a str> {
        ranges(text, query).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn ignores_case_quotes_and_spacing() {
        assert_eq!(hits("Don’t say DON'T", "don't"), ["Don’t", "DON'T"]);
        assert_eq!(hits("open  the\n file", "the file"), ["the\n file"]);
        assert_eq!(hits("İstanbul i\u{307}stanbul", "istanbul"), ["İstanbul", "i\u{307}stanbul"]);
        assert_eq!(hits("ΟΔΟΣ", "οδος"), ["ΟΔΟΣ"]);
        assert_eq!(hits("aaaa", "aa").len(), 2);
        assert!(hits("anything", "  ").is_empty());
    }

    #[test]
    fn accents_match_in_either_form_and_are_never_split() {
        assert_eq!(hits("caf\u{e9} cafe\u{301}", "caf\u{e9}"), ["caf\u{e9}", "cafe\u{301}"]);
        assert!(hits("caf\u{e9} cafe\u{301}", "cafe").is_empty());
        assert_eq!(hits("각 가", "가"), ["가"]);
    }
}
