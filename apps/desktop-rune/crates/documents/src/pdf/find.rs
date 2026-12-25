//! Searching page text the way a person reads it: case, ligatures, typographic quotes, and
//! words broken over lines do not get in the way.

use std::ops::Range;

/// Text reduced for comparing, with the byte each reduced byte came from.
pub struct Folded {
    text: String,
    from: Vec<u32>,
    end: u32,
}

pub fn fold(source: &str) -> Folded {
    let mut folded = Folded {
        text: String::with_capacity(source.len()),
        from: Vec::with_capacity(source.len()),
        end: source.len() as u32,
    };
    let mut chars = source.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let at = at as u32;
        if c.is_whitespace() {
            if !folded.text.ends_with(' ') {
                folded.push(at, ' ');
            }
            continue;
        }
        if matches!(c, '-' | '\u{2010}' | '\u{ad}') {
            // A hyphen at a line's end only joins the halves of a word.
            let mut rest = chars.clone();
            let mut newline = false;
            while rest.next_if(|(_, c)| c.is_whitespace()).is_some_and(|(_, c)| {
                newline |= c == '\n';
                true
            }) {}
            let word = rest.peek().is_some_and(|(_, c)| c.is_lowercase());
            if newline && word && folded.text.ends_with(char::is_alphabetic) {
                chars = rest;
                continue;
            }
            if c == '\u{ad}' {
                continue;
            }
        }
        let plain = match c {
            '\u{2010}'..='\u{2015}' | '\u{2212}' => "-",
            '\u{2018}' | '\u{2019}' | '\u{201b}' | '\u{2032}' => "'",
            '\u{201c}'..='\u{201f}' | '\u{2033}' => "\"",
            '\u{fb00}' => "ff",
            '\u{fb01}' => "fi",
            '\u{fb02}' => "fl",
            '\u{fb03}' => "ffi",
            '\u{fb04}' => "ffl",
            '\u{fb05}' | '\u{fb06}' => "st",
            '\u{2026}' => "...",
            _ => "",
        };
        if plain.is_empty() {
            let c = match c as u32 {
                wide @ 0xff01..=0xff5e => char::from_u32(wide - 0xfee0).unwrap_or(c),
                _ => c,
            };
            c.to_lowercase().for_each(|c| folded.push(at, c));
        } else {
            plain.chars().for_each(|c| folded.push(at, c));
        }
    }
    folded
}

impl Folded {
    fn push(&mut self, at: u32, c: char) {
        self.text.push(c);
        self.from.extend(std::iter::repeat_n(at, c.len_utf8()));
    }

    /// Where `needle` occurs, as bytes of the source.
    pub fn matches(&self, needle: &Folded) -> Vec<Range<usize>> {
        let needle = needle.text.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let hits = self.text.match_indices(needle).map(|(start, hit)| {
            let end = self.from.get(start + hit.len()).copied().unwrap_or(self.end);
            self.from[start] as usize..end as usize
        });
        hits.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(text: &'a str, needle: &str) -> Vec<&'a str> {
        fold(text).matches(&fold(needle)).into_iter().map(|range| &text[range]).collect()
    }

    #[test]
    fn reads_past_typography_and_line_breaks() {
        assert_eq!(find("An o\u{fb03}ce \u{2019}til", "office 'til"), ["o\u{fb03}ce \u{2019}til"]);
        assert_eq!(find("the docu-\nment here", "document"), ["docu-\nment"]);
        assert_eq!(find("well-\nKnown", "well-known"), Vec::<&str>::new());
        assert_eq!(find("one  \n two", "One two"), ["one  \n two"]);
        assert_eq!(find("aXaxa", "xa"), ["Xa", "xa"]);
        assert_eq!(find("anything", "  "), Vec::<&str>::new());
    }
}
