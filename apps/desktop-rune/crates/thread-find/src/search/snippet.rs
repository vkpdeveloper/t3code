//! The words of a query inside a message, and which of them find should open on.

use std::ops::Range;

use crate::find::{Near, Start};
use crate::matcher::ranges;

use super::rank::merged;
use super::words::{fold, is_cjk};

/// The part of a query messages are searched for.
pub(crate) struct Tokens {
    /// All of them as one phrase.
    phrase: String,
    /// Those long enough to look for: three letters, or two in Chinese, Japanese and Korean.
    pub long: Vec<String>,
    /// Quoted, so only the whole phrase counts.
    exact: bool,
}

impl Tokens {
    pub fn new(query: &str) -> Self {
        let text = query.trim();
        let inside = text.strip_prefix(['"', '“']).and_then(|rest| rest.strip_suffix(['"', '”']));
        let phrase = inside.unwrap_or(text).split_whitespace().collect::<Vec<_>>().join(" ");
        let phrase = phrase.to_lowercase();
        let long = |word: &&str| {
            let letters = fold(word);
            letters.len() >= 3 || letters.len() == 2 && letters.iter().any(|c| is_cjk(*c))
        };
        let long = phrase.split(' ').filter(long).map(str::to_owned).collect();
        Self { long, exact: inside.is_some(), phrase }
    }

    fn several(&self) -> bool {
        self.phrase.contains(' ')
    }

    /// What to make bold in a snippet.
    pub fn ranges(&self, snippet: &str) -> Vec<Range<usize>> {
        if self.exact && self.several() {
            return ranges(snippet, &self.phrase);
        }
        let marks = self.long.iter().flat_map(|token| {
            let short = token.chars().count() < 4 && !token.chars().any(is_cjk);
            let starts = move |at: &Range<usize>| !short || starts_word(snippet, at.start);
            ranges(snippet, token).into_iter().filter(starts)
        });
        merged(marks.collect())
    }

    /// What find should look for, and where, to stand on the match a snippet shows.
    pub fn target(&self, snippet: &str, message: &str, quality: Option<f64>) -> (String, Start) {
        let mut start = Start { entry_id: message.into(), occurrence: 0, near: None };
        let phrase = || ranges(snippet, &self.phrase).into_iter().next();
        let together = self.exact || quality.is_none_or(|quality| quality >= 1.25);
        let word = || {
            let mut tokens: Vec<_> = self.long.iter().collect();
            tokens.sort_by_key(|token| std::cmp::Reverse(token.chars().count()));
            tokens.into_iter().find_map(|token| best_word(snippet, token))
        };
        let Some(shown) = together.then(phrase).flatten().or_else(word) else {
            let longest = self.long.iter().max_by_key(|token| token.chars().count());
            return (longest.unwrap_or(&self.phrase).clone(), start);
        };
        start.near = Some(Near::around(snippet, shown.start, shown.end));
        (snippet[shown].to_owned(), start)
    }
}

/// Where a word stands whole, else begins one, else anywhere.
fn best_word(snippet: &str, token: &str) -> Option<Range<usize>> {
    let all = ranges(snippet, token);
    let starts = |at: &&Range<usize>| starts_word(snippet, at.start);
    let whole =
        |at: &&Range<usize>| starts(at) && !snippet[at.end..].starts_with(char::is_alphanumeric);
    all.iter().find(whole).or_else(|| all.iter().find(starts)).or(all.first()).cloned()
}

fn starts_word(text: &str, at: usize) -> bool {
    !text[..at].ends_with(char::is_alphanumeric)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_words_and_whole_phrases() {
        let shown = |query: &str, snippet: &'static str| -> Vec<&'static str> {
            let found = Tokens::new(query).ranges(snippet);
            found.into_iter().map(|at| &snippet[at]).collect()
        };
        assert_eq!(shown("row the side", "The sidebar row grows"), ["The", "side", "row"]);
        assert_eq!(shown("\"sidebar row\"", "a sidebar, a sidebar row"), ["sidebar row"]);
        assert!(Tokens::new("a is").long.is_empty());
        assert_eq!(Tokens::new("検索").long, ["検索"]);
    }

    #[test]
    fn opens_on_the_match_the_snippet_shows() {
        let snippet = "residebar, then the Sidebar row moved";
        let (query, start) = Tokens::new("sidebar").target(snippet, "m1", Some(1.0));
        assert_eq!(query, "Sidebar");
        let near = start.near.unwrap();
        assert_eq!(
            (near.before.as_str(), near.after.as_str()),
            ("residebar, then the ", " row moved")
        );
        let (query, _) = Tokens::new("sidebar row").target(snippet, "m1", Some(1.3));
        assert_eq!(query, "Sidebar row");
    }
}
