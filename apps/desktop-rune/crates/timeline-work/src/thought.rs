//! Thoughts as one line of plain words.

/// Drops the marks of Markdown and keeps its words. Good for a line or two of preview, no more.
pub fn plain(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len().min(4096));
    for line in markdown.trim().lines() {
        let line = line.trim();
        if line.starts_with("```") {
            continue;
        }
        let line = line.trim_start_matches('#').trim_start_matches("> ").trim_start();
        if !out.is_empty() {
            out.push('\n');
        }
        push_words(&mut out, line);
        // A row shows a few hundred letters at most, and thoughts can run to tens of kilobytes.
        if out.len() > 2000 {
            break;
        }
    }
    out
}

fn push_words(out: &mut String, line: &str) {
    let mut rest = line;
    while let Some(at) = rest.find(['*', '`', '[']) {
        out.push_str(&rest[..at]);
        let mark = &rest[at..];
        if mark.starts_with('[')
            && let Some(close) = mark.find("](")
            && let Some(end) = mark[close..].find(')')
        {
            out.push_str(&mark[1..close]);
            rest = &mark[close + end + 1..];
        } else if mark.starts_with("**") {
            rest = &mark[2..];
        } else if mark.starts_with('`') {
            rest = &mark[1..];
        } else {
            out.push_str(&mark[..1]);
            rest = &mark[1..];
        }
    }
    out.push_str(rest);
}

/// The line that stands for a finished thought: its last heading, or all of its words.
pub fn line(markdown: &str) -> String {
    plain(latest_heading(markdown).unwrap_or(markdown))
}

/// The line that stands for a thought while it grows: its latest finished heading, or its first
/// sentence.
pub fn live_line(markdown: &str) -> String {
    if let Some(heading) = latest_heading(markdown) {
        return plain(heading);
    }
    let text = plain(markdown).split_whitespace().collect::<Vec<_>>().join(" ");
    match first_sentence(&text) {
        Some(end) => text[..end].to_owned(),
        None => text,
    }
}

/// Some providers put every `**Heading**` section of a thought into one text that starts with one.
fn latest_heading(markdown: &str) -> Option<&str> {
    let mut lines = markdown.trim_start().split_inclusive('\n');
    let mut heading = bold(lines.next()?)?;
    let mut in_code = false;
    // An unfinished last line may turn out to be `**Note:** and more`.
    for line in lines.filter(|line| line.ends_with('\n')) {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code && let Some(next) = bold(line) {
            heading = next;
        }
    }
    Some(heading)
}

fn bold(line: &str) -> Option<&str> {
    let inside = line.trim().strip_prefix("**")?.strip_suffix("**")?;
    (!inside.is_empty() && !inside.contains("**")).then_some(inside)
}

fn first_sentence(text: &str) -> Option<usize> {
    let mut letters = text.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        let end = at + letter.len_utf8();
        match letter {
            '。' | '！' | '？' => return Some(end),
            '.' | '?' | '!' if letters.peek().is_some_and(|(_, next)| next.is_whitespace()) => {
                return Some(end);
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_go_and_words_stay() {
        assert_eq!(
            plain("## Look at `a.rs`\n**Then** [the docs](http://x)"),
            "Look at a.rs\nThen the docs"
        );
        assert_eq!(plain("a * b [1]"), "a * b [1]");
    }

    #[test]
    fn the_latest_finished_heading_speaks_for_a_thought() {
        let thought = "**Reading**\nwords\n```\n**not this**\n```\n**Editing**\n**Part";
        assert_eq!(live_line(thought), "Editing");
        assert_eq!(live_line("I will read v1.2 first. Then edit."), "I will read v1.2 first.");
        assert_eq!(live_line("still going"), "still going");
    }
}
