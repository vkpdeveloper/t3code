//! Which words name a file, and where in it. Ported from `packages/shared/src/markdownLinks.ts`
//! and `fileLinks.ts`, so a message links the same files here as on the web.

/// A file named in a message, with the place in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FileLink {
    pub path: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
    /// The last line of a range such as `:42-64`.
    pub end_line: Option<u32>,
}

impl FileLink {
    pub fn name(&self) -> &str {
        let path = self.path.trim_end_matches(['/', '\\']);
        path.rsplit(['/', '\\']).next().unwrap_or(path)
    }

    /// `L12`, `L12:C5` or `L12–20`.
    pub fn position(&self) -> Option<String> {
        let line = self.line?;
        Some(match (self.column, self.end_line) {
            (_, Some(end)) => format!("L{line}\u{2013}{end}"),
            (Some(column), _) => format!("L{line}:C{column}"),
            _ => format!("L{line}"),
        })
    }
}

const ROOTS: [&str; 24] = [
    "/Users/",
    "/home/",
    "/tmp/",
    "/var/",
    "/etc/",
    "/opt/",
    "/mnt/",
    "/Volumes/",
    "/private/",
    "/root/",
    "/usr/",
    "/bin/",
    "/sbin/",
    "/lib/",
    "/lib64/",
    "/srv/",
    "/dev/",
    "/proc/",
    "/sys/",
    "/run/",
    "/boot/",
    "/media/",
    "/workspace/",
    "/workspaces/",
];

const PLAIN_NAMES: [&str; 37] = [
    "Makefile",
    "makefile",
    "GNUmakefile",
    "Dockerfile",
    "Containerfile",
    "Justfile",
    "justfile",
    "Rakefile",
    "Gemfile",
    "Procfile",
    "Brewfile",
    "Caddyfile",
    "Vagrantfile",
    "Jenkinsfile",
    "Podfile",
    "Fastfile",
    "Appfile",
    "Pipfile",
    "Tiltfile",
    "Earthfile",
    "Snakefile",
    "Dangerfile",
    "Guardfile",
    "Capfile",
    "Cartfile",
    "Berksfile",
    "BUILD",
    "WORKSPACE",
    "LICENSE",
    "LICENCE",
    "COPYING",
    "NOTICE",
    "AUTHORS",
    "CONTRIBUTORS",
    "CHANGELOG",
    "README",
    "CODEOWNERS",
];

const SITE_ENDINGS: [&str; 24] = [
    "com", "net", "org", "io", "dev", "app", "ai", "co", "edu", "gov", "mil", "info", "biz", "xyz",
    "me", "tv", "gg", "chat", "cloud", "site", "online", "tech", "store", "link",
];

const COUNTRY_ENDINGS: [&str; 32] = [
    "uk", "de", "fr", "nl", "se", "no", "fi", "dk", "pl", "ch", "at", "be", "es", "it", "pt", "eu",
    "us", "ca", "au", "nz", "jp", "kr", "cn", "br", "ru", "mx", "ie", "cz", "tr", "sg", "hk", "cc",
];

fn digits_before(text: &str, end: usize) -> usize {
    end - text[..end].bytes().rev().take_while(u8::is_ascii_digit).count()
}

/// Splits `:12`, `:12:5` or `:12-20` off the end.
fn split_suffix(path: &str) -> Option<(&str, FileLink)> {
    let last = digits_before(path, path.len());
    if last == path.len() || last == 0 {
        return None;
    }
    let number = |text: &str| text.parse::<u32>().ok();
    let joint = path.as_bytes()[last - 1];
    let first = digits_before(path, last - 1);
    let has_first = first < last - 1 && first > 0 && path.as_bytes()[first - 1] == b':';
    let tail = number(&path[last..]);
    match joint {
        b':' | b'-' if has_first => {
            let line = number(&path[first..last - 1]);
            let (column, end_line) = if joint == b':' { (tail, None) } else { (None, tail) };
            Some((&path[..first - 1], place(line, column, end_line)))
        }
        b':' => Some((&path[..last - 1], place(tail, None, None))),
        _ => None,
    }
}

fn place(line: Option<u32>, column: Option<u32>, end_line: Option<u32>) -> FileLink {
    let line = line.filter(|line| *line > 0);
    FileLink {
        path: String::new(),
        line,
        column: column.filter(|column| *column > 0),
        end_line: end_line.filter(|end| line.is_some_and(|line| *end > line)),
    }
}

/// Reads `#L12`, `#L12C5`, `#L12-L20` and `#L12C5-L20C2`.
fn read_hash(hash: &str) -> Option<FileLink> {
    fn number(rest: &str, mark: u8) -> Option<(u32, &str)> {
        rest.as_bytes().first().filter(|first| first.eq_ignore_ascii_case(&mark))?;
        let digits = &rest[1..];
        let end = digits.bytes().take_while(u8::is_ascii_digit).count();
        Some((digits[..end].parse().ok()?, &digits[end..]))
    }
    let (line, mut rest) = number(hash.strip_prefix('#')?, b'L')?;
    let mut column = None;
    if let Some((at, after)) = number(rest, b'C') {
        (column, rest) = (Some(at), after);
    }
    let mut end_line = None;
    if let Some(range) = rest.strip_prefix('-') {
        let with_mark = format!("L{}", range.trim_start_matches(['L', 'l']));
        let (end, after) = number(&with_mark, b'L')?;
        if !after.is_empty() && !matches!(number(after, b'C'), Some((_, ""))) {
            return None;
        }
        (end_line, rest) = (Some(end), "");
    }
    rest.is_empty().then(|| place(Some(line), column, end_line))
}

fn split_place(path: &str, hash: &str) -> FileLink {
    if let Some((path, place)) = split_suffix(path) {
        return FileLink { path: path.to_owned(), ..place };
    }
    FileLink { path: path.to_owned(), ..read_hash(hash).unwrap_or_default() }
}

pub fn is_windows_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with("\\\\")
        || (b.len() > 2
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\'))
}

pub fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || is_windows_absolute(path)
}

fn has_relative_prefix(path: &str) -> bool {
    ["~/", "./", "../"].iter().any(|prefix| path.starts_with(prefix))
}

fn is_elided(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| part == "\u{2026}" || (part.len() > 2 && part.bytes().all(|b| b == b'.')))
}

fn has_extension(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    extension.is_some_and(|ext| {
        !ext.is_empty()
            && ext.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    })
}

/// `claude-3.5-sonnet` and `python3.12` end in a version, not an extension.
fn ends_in_version(name: &str) -> bool {
    let Some((before, after)) = name.rsplit_once('.') else { return false };
    before.ends_with(|c: char| c.is_ascii_digit())
        && after.starts_with(|c: char| c.is_ascii_digit())
}

fn is_host(segment: &str, has_place: bool) -> bool {
    let lower = segment.to_ascii_lowercase();
    let numeric = segment.contains('.')
        && segment
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    let Some((_, ending)) = lower.rsplit_once('.').filter(|_| !segment.starts_with('.')) else {
        return lower == "localhost";
    };
    numeric || SITE_ENDINGS.contains(&ending) || (!has_place && COUNTRY_ENDINGS.contains(&ending))
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || "._$+@()[]&',!#%?-={}".contains(c)
}

pub fn percent_decode(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::with_capacity(text.len()), 0);
    while at < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[at], bytes.get(at + 1), bytes.get(at + 2)) {
            (b'%', Some(&high), Some(&low)) if hex(high).is_some() && hex(low).is_some() => {
                out.push((hex(high).unwrap_or(0) * 16 + hex(low).unwrap_or(0)) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// Escapes everything a Markdown destination could trip over.
pub fn percent_encode(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:@+,".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// The file an inline code span names, if it names one.
pub fn from_code(code: &str) -> Option<FileLink> {
    let code = code.trim();
    if code.is_empty() || code.contains(['`', '<', '>']) || code.contains("://") {
        return None;
    }
    if code.contains(char::is_whitespace) && !is_spaced_path(code) {
        return None;
    }
    if code.trim_start_matches('~').starts_with("\\$") {
        return None;
    }
    let written = if is_windows_absolute(code) { code.to_owned() } else { code.replace('\\', "/") };
    let (body, hash) =
        written.split_once('#').map_or((&*written, ""), |(body, _)| (body, &written[body.len()..]));
    let file = split_place(body, hash);
    let has_place = file.line.is_some();
    if !hash.is_empty() && !has_place || file.path.contains('?') {
        return None;
    }
    let path = file.path.as_str();
    if let Some(variable) = path.strip_prefix('$') {
        let name = variable.split('/').next().unwrap_or_default();
        let is_variable = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        if name.len() < variable.len() && !name.is_empty() && name.chars().all(is_variable) {
            return None;
        }
    }
    let bare_root = matches!(path, "~/" | "./" | "../" | "/" | "\\\\")
        || (is_windows_absolute(path) && path.len() == 3);
    if (!has_place && !path.contains(['/', '\\'])) || is_elided(path) || bare_root {
        return None;
    }
    if has_relative_prefix(path) || is_windows_absolute(path) {
        return Some(file);
    }
    if path.starts_with('/') {
        // Inline code such as `/api/users` is a route, so an absolute path needs a known root.
        return ROOTS.iter().any(|root| path.starts_with(root)).then_some(file);
    }
    if path.ends_with('/') || percent_decode(path).contains(['&', '\'', ',', '!', '#', '%', '?']) {
        return None;
    }
    let name = file.name();
    if is_host(path.split('/').next().unwrap_or(path), has_place)
        || ends_in_version(name)
        || !path.chars().all(|c| is_name_char(c) || c == '/')
    {
        return None;
    }
    (has_extension(name) || PLAIN_NAMES.contains(&name)).then_some(file)
}

/// Inline code with spaces is a file only when it is absolute and every word is a plain name, so
/// `/Users/me/Mobile Documents/a - b.md` is one and `/usr/bin/python3 -m venv .venv` is not.
fn is_spaced_path(text: &str) -> bool {
    let body = match text {
        _ if is_windows_absolute(text) => &text[3..],
        _ => match text.strip_prefix("~/").or_else(|| text.strip_prefix('/')) {
            Some(body) => body,
            None => return false,
        },
    };
    let body = split_suffix(body).map_or(body, |(body, _)| body);
    let plain = |c: char| c.is_alphanumeric() || "._$+@()[]- /\\".contains(c);
    let is_flag = |word: &&str| {
        word.starts_with('-') && word.trim_start_matches('-').starts_with(char::is_alphabetic)
    };
    if !body.chars().all(plain) || body.split(' ').skip(1).any(|word| is_flag(&word)) {
        return false;
    }
    let (before, after) = body.split_once(' ').unwrap_or((body, ""));
    let folders = before.rsplit_once(['/', '\\']).map_or("", |(folders, _)| folders);
    if folders.split(['/', '\\']).any(|folder| matches!(folder, "bin" | "sbin")) {
        return false;
    }
    let in_folder = after.contains(['/', '\\']);
    let in_home = before.starts_with("Users/") || before.starts_with("home/");
    if !in_folder && text.starts_with('/') && !in_home {
        return false;
    }
    let name = body.rsplit(['/', '\\']).next().unwrap_or(body);
    name.is_empty() || has_extension(name) || PLAIN_NAMES.contains(&name)
}

/// The file a link's destination names, if it is one rather than an address.
pub fn from_destination(href: &str) -> Option<FileLink> {
    let href = href.trim();
    let href = href.strip_prefix('<').and_then(|h| h.strip_suffix('>')).unwrap_or(href);
    if href.is_empty() || href.starts_with('#') || href.starts_with("//") {
        return None;
    }
    let lower = href.get(..8).unwrap_or(href).to_ascii_lowercase();
    let is_url = lower.starts_with("file:");
    let source = if lower.starts_with("sandbox:") {
        &href[8..]
    } else if is_url {
        let rest = href[5..].strip_prefix("//").unwrap_or(&href[5..]);
        rest.strip_prefix("localhost").unwrap_or(rest)
    } else {
        href
    };
    let (body, hash) = source.split_at(source.find('#').unwrap_or(source.len()));
    let body = body.split('?').next().unwrap_or(body);
    let decoded = percent_decode(body);
    let path =
        decoded.trim_start_matches(['\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{feff}']);
    // `/C:/x`, as a `file:` address spells a drive.
    let path = path.strip_prefix('/').filter(|rest| is_windows_absolute(rest)).unwrap_or(path);
    if path.is_empty() || has_scheme(path) {
        return None;
    }
    let file = split_place(path, &percent_decode(hash));
    let looks_right = is_url || is_file_shaped(&file.path, file.line.is_some());
    (looks_right && !is_elided(&file.path)).then_some(file)
}

fn has_scheme(path: &str) -> bool {
    if is_windows_absolute(path) {
        return false;
    }
    let Some((scheme, rest)) = path.split_once(':') else { return false };
    let is_scheme = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    let only_place = split_suffix(path).is_some_and(|(before, _)| before.len() <= scheme.len());
    is_scheme && (rest.starts_with("//") || !only_place)
}

fn is_file_shaped(path: &str, has_place: bool) -> bool {
    if is_windows_absolute(path) || has_relative_prefix(path) {
        return true;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if path.starts_with('/') {
        return ROOTS.iter().any(|root| path.starts_with(root))
            || (has_place && !name.is_empty())
            || has_extension(name.trim_end())
            || PLAIN_NAMES.contains(&name);
    }
    let plain = path.chars().all(|c| is_name_char(c) || matches!(c, '/' | ' '))
        && !path.split('/').rev().skip(1).any(str::is_empty);
    plain && (path.contains('/') || has_extension(name) || PLAIN_NAMES.contains(&path))
}

/// Whether a link's words only repeat the file it opens, so it can be shown as a file.
pub fn names_file(label: &str, file: &FileLink) -> bool {
    fn plain(path: &str) -> String {
        let path = path.replace('\\', "/");
        path.trim_start_matches("./").trim_end_matches('/').to_owned()
    }
    let label = label.trim();
    let (body, hash) = label.split_at(label.rfind('#').unwrap_or(label.len()));
    let named = if hash.is_empty() { split_place(label, "") } else { split_place(body, hash) };
    let agrees = |said: Option<u32>, real: Option<u32>| said.is_none() || said == real;
    if !agrees(named.line, file.line)
        || !agrees(named.column, file.column)
        || !agrees(named.end_line, file.end_line)
    {
        return false;
    }
    let (named, real) = (plain(&named.path), plain(&file.path));
    named.is_empty()
        || real == named
        || real.strip_suffix(&*named).is_some_and(|r| r.ends_with('/'))
}

/// `path` under `root`, or the path as it is when it is elsewhere.
pub fn relative_to<'a>(path: &'a str, root: Option<&str>) -> &'a str {
    let path = path.strip_prefix("./").unwrap_or(path);
    root.and_then(|root| path.strip_prefix(root.trim_end_matches('/')))
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(path)
}

pub fn join(root: &str, path: &str) -> String {
    if is_absolute(path) || path.starts_with("~/") {
        return path.to_owned();
    }
    let path = path.strip_prefix("./").unwrap_or(path);
    if is_windows_absolute(root) {
        return format!("{}\\{}", root.trim_end_matches(['/', '\\']), path.replace('/', "\\"));
    }
    format!("{}/{path}", root.trim_end_matches('/'))
}

/// An absolute path without its `.` and `..` steps.
pub fn tidy(path: &str) -> String {
    let separator = if is_windows_absolute(path) { '\\' } else { '/' };
    let mut steps: Vec<&str> = Vec::new();
    for step in path.split(separator) {
        match step {
            "." => {}
            ".." if steps.len() > 1 => drop(steps.pop()),
            ".." => {}
            step => steps.push(step),
        }
    }
    steps.join(&separator.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(text: &str) -> Option<String> {
        from_code(text).map(|file| {
            file.position().map_or(file.path.clone(), |place| format!("{} {place}", file.path))
        })
    }

    #[test]
    fn inline_code_links_files_only() {
        for (text, expected) in [
            ("src/app.ts", "src/app.ts"),
            ("src/app.ts:12", "src/app.ts L12"),
            ("src/app.ts:12:5", "src/app.ts L12:C5"),
            ("app.ts:3-9", "app.ts L3\u{2013}9"),
            ("src/app.ts#L4-L8", "src/app.ts L4\u{2013}8"),
            ("/home/me/a.rs", "/home/me/a.rs"),
            ("docker/Dockerfile", "docker/Dockerfile"),
            ("/Users/me/Mobile Documents/a - b.md", "/Users/me/Mobile Documents/a - b.md"),
            ("allocator.cc:217", "allocator.cc L217"),
        ] {
            assert_eq!(code(text).as_deref(), Some(expected), "{text}");
        }
        for text in [
            "app.ts",
            "foo.bar",
            "/api/users",
            "example.com/a.js",
            "127.0.0.1:4176",
            "a/b",
            "anthropic/claude-3.5-sonnet",
            "$HOME/.zshrc",
            "src/.../a.ts",
            "npm run a/b.js",
            "/usr/bin/python3 -m venv .venv",
            "!dist/a.js",
            "https://a.dev/x.js",
            "I/W217:220",
        ] {
            assert_eq!(code(text), None, "{text}");
        }
    }

    #[test]
    fn destinations_tell_files_from_addresses() {
        let path = |href: &str| from_destination(href).map(|file| (file.path, file.line));
        assert_eq!(path("src/a%20b.ts#L7"), Some(("src/a b.ts".into(), Some(7))));
        assert_eq!(path("file:///home/me/a.rs:3"), Some(("/home/me/a.rs".into(), Some(3))));
        assert_eq!(path("/C:/x/a.rs"), Some(("C:/x/a.rs".into(), None)));
        for href in ["https://a.dev/x.ts", "mailto:a@b.dev", "#part", "//host/a", "javascript:1"] {
            assert_eq!(path(href), None, "{href}");
        }
    }

    #[test]
    fn only_a_label_that_names_the_file_becomes_a_file_chip() {
        let file = from_destination("/repo/src/app.ts#L12").unwrap();
        assert!(names_file("app.ts:12", &file) && names_file("src/app.ts", &file));
        assert!(!names_file("the entry point", &file) && !names_file("app.ts:13", &file));
    }
}
