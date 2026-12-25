//! Web addresses and file paths in a line of output, as `packages/terminal-ghostty/src/links.ts`
//! finds them.

use std::ops::Range;
use std::sync::LazyLock;

use fancy_regex::Regex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Url,
    Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: Kind,
    pub text: String,
    /// Bytes of the line it covers.
    pub range: Range<usize>,
}

struct Patterns {
    url: Regex,
    file_url: Regex,
    path: Regex,
    quoted: Regex,
    spaced: Regex,
    position: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    // Persian and other scripts join letters with zero-width characters.
    let word = r"\p{L}\p{M}\p{N}_\x{200C}\x{200D}";
    let first = format!(r"[{word}.~@$+\-]");
    let start = format!(r"(?<![{word}.~@$+\-/\\])");
    // Route folders such as `[id]` and `(home)` are part of a path; `a.ts[4]` is not.
    let route =
        format!(r"(?:\[{{1,2}}[{word}.\-]+\]{{1,2}}(?=[{word}./\\\-])|\([{word}.\-]+\)(?=[/\\]))");
    let inside = format!(r"(?:[{word}.~@$+\-#=%]|{route})");
    let place = r"(?::\d+){0,2}";
    let build = |pattern: String| Regex::new(&pattern).expect("the pattern is fixed");
    Patterns {
        url: build(format!(
            r"(?i)https?://(?:[{word}\-.~:/?#@!$&*+,;=%]|\([^\s()]*\)|\[[^\s\[\]]*\])+(?<![.,:;!?*])"
        )),
        file_url: build(r#"(?i)file://[^\s"'`<>()]+(?<![.,:;!?*])"#.into()),
        // `dir/file`, `/dir`, `~/dir`, `../..` or `C:\dir`, or a lone `file.ext` with a position.
        path: build(format!(
            r"{start}({route})?(?:(?:[A-Za-z]:|{first}+)?(?:[/\\]{inside}+)+(?:(?<!\.)|(?<=[/\\]\.)|(?<=[/\\]\.\.))|{first}*\.\p{{L}}[{word}]*(?=:\d|\(\d+[,:)]|[,:]?(?: on)? line \d)){place}"
        )),
        quoted: build(format!(
            r#"(?<![{word}])(["'`])((?:(?!\1).)*?(?:[/\\](?:(?!\1).)*|\.\p{{L}}[{word}]*{place}))\1(?![{word}])"#
        )),
        // An unquoted path from a root may hold spaces, up to its file extension.
        spaced: build(format!(
            r#"{start}(?:[A-Za-z]:|~|\.{{1,2}})?[/\\](?:[^\s:"'`<>|]| (?=[\p{{L}}\p{{N}}(\[]))+?\.\p{{L}}[{word}]*(?=\.?(?:[\s:,;()\]]|$)){place}"#
        )),
        position: build(
            r#"^(?:\((\d+)(?:[,:] ?(\d+))?\)|["'`]?[,:]?(?: on)? line (\d+)\b)"#.into(),
        ),
    }
});

/// Matches may overlap. The first one that names a real file is the link.
pub fn find(line: &str) -> Vec<Link> {
    // Every pattern needs one of these, and most lines of a build log have neither.
    if !line.contains(['/', '\\', '.']) {
        return Vec::new();
    }
    let patterns = &*PATTERNS;
    let mut links: Vec<Link> = Vec::new();
    for found in patterns.url.find_iter(line).flatten() {
        links.push(Link { kind: Kind::Url, text: found.as_str().into(), range: found.range() });
    }
    for found in patterns.file_url.find_iter(line).flatten() {
        links.push(Link { kind: Kind::Path, text: found.as_str().into(), range: found.range() });
    }
    let urls = links.clone();
    let mut add = |path: &str, start: usize| {
        let range = start..start + path.len();
        if urls.iter().any(|url| range.start < url.range.end && url.range.start < range.end) {
            return;
        }
        let mut text = path.to_owned();
        if split_position(path).1.is_none()
            && let Ok(Some(at)) = patterns.position.captures(&line[range.end..])
        {
            let group = |n| at.get(n).map(|found| found.as_str());
            if let Some(row) = group(1).or_else(|| group(3)) {
                text += &format!(":{row}");
            }
            if let Some(column) = group(2) {
                text += &format!(":{column}");
            }
        }
        links.push(Link { kind: Kind::Path, text, range });
    };
    for found in patterns.quoted.captures_iter(line).flatten() {
        if let Some(path) = found.get(2) {
            let text = path.as_str();
            if text.contains([' ', ',', '\'']) || !text.contains(['/', '\\']) {
                add(text, path.start());
            }
        }
    }
    for found in patterns.spaced.captures_iter(line).flatten() {
        if let Some(path) = found.get(0).filter(|path| path.as_str().contains(' ')) {
            add(path.as_str(), path.start());
        }
    }
    for found in patterns.path.captures_iter(line).flatten() {
        let Some(path) = found.get(0) else { continue };
        add(path.as_str(), path.start());
        // It may be a tag instead, as in `[ERROR]src/a.ts`.
        if let Some(folder) = found.get(1) {
            add(&path.as_str()[folder.as_str().len()..], folder.end());
        }
    }
    links
}

/// `src/a.ts:12:3` as the path and its line.
pub fn split_position(path: &str) -> (&str, Option<u32>) {
    let split = |text: &str| -> Option<(usize, u32)> {
        let (head, digits) = text.rsplit_once(':')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse().ok().map(|n| (head.len(), n)))
            .flatten()
    };
    match split(path) {
        None => (path, None),
        Some((end, last)) => match split(&path[..end]) {
            Some((end, line)) => (&path[..end], Some(line)),
            None => (&path[..end], Some(last)),
        },
    }
}

/// Where a path in the output points: an absolute path (or `~/`) and a line.
pub fn resolve(text: &str, cwd: &str) -> (String, Option<u32>) {
    let is_file_url = text.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("file://"));
    if is_file_url {
        let rest = &text[7..];
        // The host in front of the path is the terminal's own machine.
        let rest = rest.find('/').map_or(rest, |at| &rest[at..]);
        let (path, hash) = rest.split_once('#').unwrap_or((rest, ""));
        let (path, line) = split_position(path);
        let digits: String =
            hash.trim_start_matches('L').chars().take_while(char::is_ascii_digit).collect();
        return (decode(path), digits.parse().ok().or(line));
    }
    let (path, line) = split_position(text);
    let bytes = path.as_bytes();
    let drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if path.starts_with(['/', '\\']) || path.starts_with("~/") || drive {
        return (path.to_owned(), line);
    }
    let mut parts: Vec<&str> = cwd.trim_end_matches('/').split('/').collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.len() > 1 => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    (parts.join("/"), line)
}

fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = tail.get(..2).and_then(|hex| std::str::from_utf8(hex).ok());
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) if *first == b'%' => {
                bytes.push(byte);
                rest = &tail[2..];
            }
            _ => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<String> {
        find(line).into_iter().map(|link| link.text).collect()
    }

    #[test]
    fn finds_addresses_and_paths() {
        assert_eq!(texts("see https://t3.chat/a(b), ok."), ["https://t3.chat/a(b)"]);
        assert_eq!(texts("  --> src/main.rs:12:5"), ["src/main.rs:12:5"]);
        assert_eq!(texts("main.ts(3,7): error"), ["main.ts:3:7"]);
        assert_eq!(texts("File \"app/x.py\", line 4"), ["app/x.py:4"]);
        assert_eq!(texts("app/[id]/page.tsx"), ["app/[id]/page.tsx"]);
        assert!(texts("cd ../..").contains(&"../..".to_owned()));
        assert!(texts("open '/tmp/My File.txt'").contains(&"/tmp/My File.txt".to_owned()));
        assert!(texts("version 1.2.3 and 50%").is_empty());
    }

    #[test]
    fn resolves_against_the_working_folder() {
        assert_eq!(resolve("src/a.rs:4:2", "/w/app"), ("/w/app/src/a.rs".into(), Some(4)));
        assert_eq!(resolve("../b.rs", "/w/app/"), ("/w/b.rs".into(), None));
        assert_eq!(resolve("~/x", "/w"), ("~/x".into(), None));
        assert_eq!(resolve("file://host/a%20b#L7", "/w"), ("/a b".into(), Some(7)));
    }
}
