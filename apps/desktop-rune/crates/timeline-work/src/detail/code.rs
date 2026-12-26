//! Text in a fixed-width font: a file's lines, a tool's answer.

use rune::{El, TextHighlight, col, rich, row, text};
use t3_core::App;

use crate::content::Code;
use crate::look::{self, PAD};
use crate::state::Row;

/// Letters with a meaning of their own in a search pattern.
const META: [char; 13] = ['\\', '.', '+', '*', '?', '(', ')', '[', ']', '{', '}', '^', '$'];

/// Shows the first lines of `code` in a box that scrolls past `max_height`, with a button for the
/// rest. The box takes its container's width.
pub fn code(app: &App, key: &str, version: u64, code: &Code, shown: &Row, max_height: f32) -> El {
    let style = look::code_font(app);
    let total = code.line_count();
    let limit = shown.limit.min(total);
    let body = rune::memo(format!("{key}-text"), (version, limit, style.size.to_bits()), || {
        let c = &app.colors;
        let head = code.head(limit).replace('\r', "");
        let spans = look::syntax(app, code.language.as_deref(), &head);
        let words = rich(head, spans).font(style).color(c.text_prose).selectable(true).by_line();
        let Some(first) = code.first else {
            return row().w_full().px(PAD).py(8.0).child(words.wrap_anywhere().w_full().shrink());
        };
        let numbers: Vec<_> = (first..).take(limit).map(|number| number.to_string()).collect();
        let numbers = text(numbers.join("\n"))
            .font(style)
            .color(c.text_faint)
            .align(rune::Align::End)
            .by_line()
            .a11y_hidden();
        row().w_full().py(8.0).items_start().child(row().pl(PAD).pr(PAD).child(numbers)).child(
            row()
                .key(format!("{key}-across"))
                .grow(1.0)
                .w(0.0)
                .scroll_x()
                .child(row().pr(PAD).child(words.nowrap())),
        )
    });
    let mut inside = col().w_full().child(body);
    if limit < total {
        inside = inside.child(look::show_more(app, key));
    }
    look::scroller(app, format!("{key}-scroll"), max_height, false, inside)
}

/// Marks where a search matched. Patterns that only a regular expression engine could follow
/// leave the line plain.
pub fn found(app: &App, line: &str, pattern: Option<&str>) -> Vec<TextHighlight> {
    let color = app.colors.attention.alpha(0.24);
    let mark = |range| TextHighlight::new(range, color).pad(0.0).radius(2.0);
    match_ranges(line, pattern.unwrap_or_default()).into_iter().map(mark).collect()
}

fn match_ranges(line: &str, pattern: &str) -> Vec<std::ops::Range<usize>> {
    let words: Vec<_> = pattern.split('|').map(|word| word.replace("\\b", "")).collect();
    let is_plain = |word: &String| !word.is_empty() && !word.contains(META);
    if line.len() > 1000 || !words.iter().all(is_plain) {
        return Vec::new();
    }
    let search = |line: &str, lower: bool| {
        let mut ranges = Vec::new();
        for word in &words {
            let word = if lower { word.to_ascii_lowercase() } else { word.clone() };
            ranges.extend(line.match_indices(&word).map(|(at, _)| at..at + word.len()));
        }
        ranges.sort_by_key(|range| range.start);
        ranges.truncate(20);
        ranges
    };
    let exact = search(line, false);
    if exact.is_empty() { search(&line.to_ascii_lowercase(), true) } else { exact }
}

#[cfg(test)]
mod tests {
    use super::match_ranges;

    #[test]
    fn plain_patterns_are_marked_whatever_their_case() {
        let exact = match_ranges("let todo = TODO;", "TODO");
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0], 11..15);
        assert_eq!(match_ranges("let todo = 1;", "TODO|LET"), [0..3, 4..8]);
        assert!(match_ranges("a.b", "a.+").is_empty());
        assert!(match_ranges("abc", "").is_empty());
    }
}
