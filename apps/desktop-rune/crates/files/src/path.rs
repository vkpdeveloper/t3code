//! Workspace-relative paths. The server writes them with `/`; `""` is the workspace itself.

use std::cmp::Ordering;

pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_owned() } else { format!("{folder}/{name}") }
}

/// Every folder above `path`, outermost first, without the workspace itself.
pub fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at])
}

/// Whether `path` is `folder` or somewhere inside it.
pub fn is_within(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// `path` on the machine it lives on, in that machine's spelling.
pub fn absolute(cwd: &str, path: &str) -> String {
    if path.is_empty() {
        return cwd.to_owned();
    }
    let windows = cwd.as_bytes().get(1) == Some(&b':') || cwd.starts_with("\\\\");
    let base = cwd.trim_end_matches(['/', '\\']);
    if windows { format!("{base}\\{}", path.replace('/', "\\")) } else { format!("{base}/{path}") }
}

/// The path to give a panel or a message. A folder really named `~` would read as the home folder.
pub fn unambiguous(path: &str) -> String {
    if path.starts_with("~/") || path.starts_with("~\\") {
        format!("./{path}")
    } else {
        path.to_owned()
    }
}

/// The reverse of [`unambiguous`].
pub fn entry(path: &str) -> &str {
    match path.strip_prefix("./") {
        Some(rest) if rest.starts_with('~') => rest,
        _ => path,
    }
}

/// The order people expect of names: case does not matter and `file2` comes before `file10`.
pub fn compare_names(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let order = number(&mut left).cmp(&number(&mut right));
                if order.is_ne() {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                // Punctuation goes before letters, as it does in a browser's collation.
                let rank = |c: char| (c.is_alphanumeric(), c.to_lowercase().next().unwrap_or(c));
                let order = rank(x).cmp(&rank(y));
                if order.is_ne() {
                    return order;
                }
                left.next();
                right.next();
            }
        }
    }
}

/// Takes a run of digits. Length first, then the digits, orders numbers of any size.
fn number(chars: &mut std::iter::Peekable<std::str::Chars>) -> (usize, String) {
    let mut digits = String::new();
    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
        if digit != '0' || !digits.is_empty() {
            digits.push(digit);
        }
    }
    (digits.len(), digits)
}

/// A Markdown link to a file, which the composer shows as a mention.
pub fn mention(path: &str) -> String {
    let label = name(path).chars().fold(String::new(), |mut label, c| {
        match c {
            // Entities, because `\[` starts a formula.
            '[' => label.push_str("&#91;"),
            ']' => label.push_str("&#93;"),
            '\\' | '*' | '_' | '~' | '&' | '`' | '<' => label.extend(['\\', c]),
            _ => label.push(c),
        }
        label
    });
    let dot = if needs_dot(path) { "./" } else { "" };
    format!("[{label}]({dot}{})", encode(path))
}

fn encode(path: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"-_.!~*',/:;=@+$".contains(&b);
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if keep(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// A link reads as a file when it ends in an extension. Anything else, such as a folder, `Makefile`
/// or `notes:today`, needs `./` to not be taken for a word or a web address.
fn needs_dot(path: &str) -> bool {
    let extension = name(path).rsplit_once('.').map_or("", |(_, extension)| extension);
    let is_file = extension.starts_with(|c: char| c.is_ascii_alphabetic())
        && extension.bytes().all(|b| b.is_ascii_alphanumeric());
    !path.starts_with('/') && (!is_file || path.contains(':') || path.starts_with('~'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_by_number_and_without_case() {
        let mut names = ["b10", "B2", "a", "Z", "_x", "b2", "file", "File1", "b010a"];
        names.sort_by(|a, b| compare_names(a, b));
        assert_eq!(names, ["_x", "a", "B2", "b2", "b10", "b010a", "file", "File1", "Z"]);
    }

    #[test]
    fn a_folder_does_not_contain_its_namesake() {
        assert!(is_within("src/a.rs", "src") && is_within("src", "src") && is_within("a", ""));
        assert!(!is_within("src-old/a.rs", "src"));
        assert_eq!(ancestors("a/b/c.rs").collect::<Vec<_>>(), ["a", "a/b"]);
        assert_eq!(absolute(r"C:\code\", "src/a.rs"), r"C:\code\src\a.rs");
    }

    #[test]
    fn mentions_survive_markdown() {
        assert_eq!(mention("src/my_file (1).rs"), r"[my\_file (1).rs](src/my_file%20%281%29.rs)");
        assert_eq!(mention("app/[id]/page.tsx"), "[page.tsx](app/%5Bid%5D/page.tsx)");
        assert_eq!(mention("README.md"), "[README.md](README.md)");
        assert_eq!(mention("src"), "[src](./src)");
    }
}
