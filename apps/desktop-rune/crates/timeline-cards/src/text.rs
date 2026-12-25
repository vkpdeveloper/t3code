//! Titles and previews as plain text, following `subagentDisplay.ts`.

use t3_store::Status;

/// A subagent's name without its prefix, and `/root/a/b_c` as `B C`.
pub(crate) fn display_title(title: &str) -> String {
    const PREFIX: &str = "subagent:";
    let title = match title.get(..PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(PREFIX) => title[PREFIX.len()..].trim_start(),
        _ => title,
    };
    let Some(path) = title.strip_prefix("/root/") else { return title.to_owned() };
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let words = name.split(|c: char| c == '_' || c.is_whitespace()).filter(|word| !word.is_empty());
    let words: Vec<String> = words.map(capitalized).collect();
    if words.is_empty() { title.to_owned() } else { words.join(" ") }
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// The first line of a prompt that names an agent nobody named.
pub(crate) fn prompt_title(prompt: &str) -> String {
    cut(&one_line(prompt), 77, "...")
}

pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text`, or its first `limit` characters and `mark`.
pub(crate) fn cut(text: &str, limit: usize, mark: &str) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}{mark}", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// Progress or a result as one plain line, or nothing when it only repeats the status.
pub(crate) fn card_detail(detail: Option<&str>) -> Option<String> {
    const ENDED: &str = "child task ended with status";
    let detail = detail?;
    if detail.get(..ENDED.len()).is_some_and(|head| head.eq_ignore_ascii_case(ENDED)) {
        return None;
    }
    // Only a line is shown, so a long report need not be read to its end.
    let head = cut(detail.trim_start(), 2000, "");
    Some(one_line(&plain(&head))).filter(|line| !line.is_empty())
}

/// What an agent has to say for itself: its result once it ended, its progress before that.
pub(crate) fn report<'a>(
    status: Status,
    result: Option<&'a str>,
    progress: Option<&'a str>,
) -> Option<&'a str> {
    let said = |text: Option<&'a str>| text.map(str::trim).filter(|text| !text.is_empty());
    match status.is_terminal() {
        true => said(result).or(said(progress)),
        false => said(progress).or(said(result)),
    }
}

/// Markdown as the text it stands for, lines kept.
pub(crate) fn plain(markdown: &str) -> String {
    let lines: Vec<String> = markdown.lines().map(|line| inline(block_text(line))).collect();
    lines.join("\n")
}

/// A line without its bullet or heading marks.
fn block_text(line: &str) -> &str {
    let text = line.trim_start();
    if let Some(item) = text.strip_prefix(['-', '*'])
        && item.starts_with([' ', '\t'])
    {
        return item.trim_start();
    }
    let level = text.bytes().take_while(|&byte| byte == b'#').count();
    match text.get(level..) {
        Some(heading) if (1..=6).contains(&level) && heading.starts_with([' ', '\t']) => {
            heading.trim_start()
        }
        _ => line,
    }
}

/// Drops link targets, code ticks and emphasis. Marks inside code, products and snake_case stay.
fn inline(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(first) = rest.chars().next() {
        let taken = match first {
            '`' => span(rest, "`").map(|(inner, after)| (inner.to_owned(), after)),
            '[' => link(rest).map(|(label, after)| (inline(label), after)),
            '!' if rest[1..].starts_with('[') => {
                link(&rest[1..]).map(|(label, after)| (label.to_owned(), after))
            }
            '*' | '_' if !out.ends_with(|c: char| c.is_alphanumeric()) => {
                let run = rest.chars().take_while(|&c| c == first).count();
                // Marks that open nothing stay together, or `**a**b` would lose half of them.
                Some(match emphasis(rest, &rest[..run.min(3)]) {
                    Some((inner, after)) => (inline(inner), after),
                    None => (rest[..run].to_owned(), &rest[run..]),
                })
            }
            _ => None,
        };
        match taken {
            Some((inner, after)) => {
                out.push_str(&inner);
                rest = after;
            }
            None => {
                if first != '`' {
                    out.push(first);
                }
                rest = &rest[first.len_utf8()..];
            }
        }
    }
    out
}

fn span<'a>(text: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    let inner = &text[mark.len()..];
    let end = inner.find(mark).filter(|&end| end > 0)?;
    Some((&inner[..end], &inner[end + mark.len()..]))
}

/// Emphasis hugs its words on both sides.
fn emphasis<'a>(text: &'a str, mark: &str) -> Option<(&'a str, &'a str)> {
    let (inner, after) = span(text, mark)?;
    let hugs = !inner.starts_with(char::is_whitespace) && !inner.ends_with(char::is_whitespace);
    (hugs && !after.starts_with(|c: char| c.is_alphanumeric())).then_some((inner, after))
}

fn link(text: &str) -> Option<(&str, &str)> {
    let (label, target) = text[1..].split_once("](")?;
    if label.is_empty() || label.contains(['[', ']']) {
        return None;
    }
    let mut depth = 1;
    let end = target.char_indices().find(|&(_, c)| {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        depth == 0
    })?;
    Some((label, &target[end.0 + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_lose_their_prefix_and_path() {
        assert_eq!(display_title("Subagent: Check the index"), "Check the index");
        assert_eq!(display_title("/root/review/api_surface"), "Api Surface");
        assert_eq!(display_title("/usr/bin"), "/usr/bin");
    }

    #[test]
    fn markdown_reads_as_plain_text() {
        let text =
            "## Done\n- **Two** files in [src](http://a.b/c_(d)) use `a_b*c`\n* 2 * 3 snake_case";
        assert_eq!(plain(text), "Done\nTwo files in src use a_b*c\n2 * 3 snake_case");
        assert_eq!(plain("an [unfinished link and *this"), "an [unfinished link and *this");
        assert_eq!(plain("été _déjà_ **vu**é"), "été déjà **vu**é");
    }

    #[test]
    fn a_status_echo_is_not_a_detail() {
        assert_eq!(card_detail(Some("Child task ended with status failed.")), None);
        assert_eq!(card_detail(Some(" \n ")), None);
        assert_eq!(card_detail(Some("a\n\n  b")).as_deref(), Some("a b"));
    }

    #[test]
    fn an_ended_agent_reports_its_result_first() {
        let report = |status| report(status, Some("result"), Some("progress"));
        assert_eq!(report(Status::Completed), Some("result"));
        assert_eq!(report(Status::Running), Some("progress"));
        assert_eq!(super::report(Status::Failed, Some(" "), Some("progress")), Some("progress"));
    }
}
