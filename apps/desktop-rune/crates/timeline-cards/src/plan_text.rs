//! What a proposed plan's markdown is called, shows and is saved as, following `proposedPlan.ts`.

pub(crate) const PREVIEW_LINES: usize = 10;

/// Plans longer than this start folded.
pub(crate) fn is_long(markdown: &str) -> bool {
    markdown.chars().count() > 900 || markdown.lines().count() > 20
}

/// The first heading, `# Title` or a line underlined with `===` or `---`.
pub(crate) fn title(markdown: &str) -> Option<String> {
    let lines: Vec<&str> = markdown.trim_start_matches('\u{feff}').lines().collect();
    let mut fenced = false;
    for (index, line) in lines.iter().enumerate() {
        if is_fence(line) {
            fenced = !fenced;
        }
        if fenced {
            continue;
        }
        let next = lines.get(index + 1).copied().unwrap_or_default();
        if let Some(title) = atx(line).or_else(|| underlined(line, next)) {
            let title = crate::text::plain(title).trim().to_owned();
            if !title.is_empty() {
                return Some(title);
            }
        }
    }
    None
}

fn is_fence(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("```") || line.starts_with("~~~")
}

fn atx(line: &str) -> Option<&str> {
    let line = line.trim();
    let level = line.bytes().take_while(|&byte| byte == b'#').count();
    let text = line.get(level..).filter(|_| (1..=6).contains(&level))?;
    text.starts_with([' ', '\t']).then(|| text.trim().trim_end_matches('#').trim_end())
}

fn underlined<'a>(line: &'a str, next: &str) -> Option<&'a str> {
    let next = next.trim_end();
    let rule =
        next.len() >= 2 && (next.bytes().all(|b| b == b'=') || next.bytes().all(|b| b == b'-'));
    let text = line.trim();
    (rule && !text.is_empty() && !text.starts_with(['-', '*', '>', '|'])).then_some(text)
}

/// The plan without the title its card shows, or a "Summary" heading right under it.
pub(crate) fn body(markdown: &str) -> String {
    let mut lines: Vec<&str> = markdown.trim_start_matches('\u{feff}').trim_end().lines().collect();
    drop_blank(&mut lines);
    let heading = match lines.as_slice() {
        [first, ..] if atx(first).is_some() => 1,
        [first, second, ..] if underlined(first, second).is_some() => 2,
        _ => 0,
    };
    if heading == 0 {
        return lines.join("\n");
    }
    lines.drain(..heading);
    drop_blank(&mut lines);
    let summary = lines.first().and_then(|line| atx(line));
    if summary.is_some_and(|heading| heading.eq_ignore_ascii_case("summary")) {
        lines.remove(0);
        drop_blank(&mut lines);
    }
    lines.join("\n")
}

fn drop_blank(lines: &mut Vec<&str>) {
    let blank = lines.iter().take_while(|line| line.trim().is_empty()).count();
    lines.drain(..blank);
}

/// The first lines with anything on them, and whether a cut code block was closed again.
pub(crate) fn preview(body: &str) -> String {
    let mut shown = Vec::new();
    let (mut visible, mut fence) = (0, None);
    let mut more = false;
    for line in body.lines() {
        if visible == PREVIEW_LINES {
            more = more || !line.trim().is_empty();
            continue;
        }
        visible += usize::from(!line.trim().is_empty());
        if is_fence(line) {
            fence = if fence.is_some() { None } else { Some(&line.trim_start()[..3]) };
        }
        shown.push(line);
    }
    shown.extend(fence);
    if more {
        shown.extend(["", "..."]);
    }
    shown.join("\n")
}

/// What is copied, downloaded and saved.
pub(crate) fn export(markdown: &str) -> String {
    format!("{}\n", markdown.trim_end())
}

pub(crate) fn file_name(markdown: &str) -> String {
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let title = title(markdown).unwrap_or_default().to_lowercase();
    let mut slug = String::new();
    for letter in title.chars().filter(|c| !"`'\".,!?()[]{}".contains(*c)) {
        if letter.is_alphanumeric() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.len() > 240 {
        slug.pop();
    }
    let slug = slug.trim_end_matches('-');
    let port = |name| {
        slug.strip_prefix(name).is_some_and(|port: &str| {
            port.len() == 1 && port.chars().all(|c| ('1'..='9').contains(&c))
        })
    };
    match slug {
        "" => "plan.md".into(),
        // Windows keeps these names for devices, whatever the extension.
        _ if DEVICES.contains(&slug) || port("com") || port("lpt") => format!("{slug}-plan.md"),
        _ => format!("{slug}.md"),
    }
}

/// The message that asks for a plan to be carried out.
pub(crate) fn implement_prompt(markdown: &str) -> String {
    format!("PLEASE IMPLEMENT THIS PLAN:\n{}", markdown.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_the_first_heading_outside_code() {
        assert_eq!(
            title("```\n# no\n```\n\n## Move `search` ##\n").as_deref(),
            Some("Move search")
        );
        assert_eq!(title("Cookies\n=======\ntext").as_deref(), Some("Cookies"));
        assert_eq!(title("- one\n---\ntext"), None);
    }

    #[test]
    fn the_body_leaves_out_what_the_card_says_already() {
        assert_eq!(body("# Plan\n\n## Summary\n\nDo it.\n"), "Do it.");
        assert_eq!(body("Do it.\n\n# Later"), "Do it.\n\n# Later");
    }

    #[test]
    fn a_preview_closes_the_code_it_cuts() {
        let body = format!("```rust\n{}\n```", "line\n".repeat(20));
        let preview = preview(&body);
        assert!(preview.ends_with("line\n```\n\n..."), "{preview}");
        assert_eq!(super::preview("one\n\ntwo"), "one\n\ntwo");
    }

    #[test]
    fn file_names_are_safe_everywhere() {
        assert_eq!(file_name("# Fix: the \"Save\" (again)!"), "fix-the-save-again.md");
        assert_eq!(file_name("# COM1"), "com1-plan.md");
        assert_eq!(file_name("no heading"), "plan.md");
        assert_eq!(file_name("# Déjà vu"), "déjà-vu.md");
    }
}
