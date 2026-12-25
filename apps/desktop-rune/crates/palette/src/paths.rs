//! Paths as they are typed: which folder is being looked in, and what the last part is so far.

/// Reads as a path rather than as a search.
pub fn is_path(text: &str) -> bool {
    text == "~"
        || ["./", "../", ".\\", "..\\", "/", "~/", "\\\\"].iter().any(|p| text.starts_with(p))
        || is_windows(text)
}

pub fn is_relative(text: &str) -> bool {
    ["./", "../", ".\\", "..\\"].iter().any(|p| text.starts_with(p)) || text == "." || text == ".."
}

/// `C:\` and `C:/`.
pub fn is_windows(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && is_slash(bytes[2])
}

fn is_slash(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

fn slash(path: &str) -> char {
    if path.contains('\\') && !path.contains('/') { '\\' } else { '/' }
}

/// `~/code/ap` is `("~/code/", "ap")`.
pub fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind(['/', '\\']).map_or(0, |at| at + 1))
}

pub fn as_folder(path: &str) -> String {
    if path.ends_with(['/', '\\']) { path.into() } else { format!("{path}{}", slash(path)) }
}

pub fn join(folder: &str, name: &str) -> String {
    let folder = as_folder(folder);
    let name = if folder.ends_with('\\') { name.replace('/', "\\") } else { name.to_owned() };
    folder + &name
}

pub fn without_end_slash(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() || (trimmed.len() == 2 && trimmed.ends_with(':')) {
        path
    } else {
        trimmed
    }
}

/// The folder above, with its slash. None at the top, and at `~/`, which only the server can
/// resolve.
pub fn parent(folder: &str) -> Option<String> {
    let trimmed = without_end_slash(folder);
    let (above, name) = split(trimmed);
    let stuck = above.is_empty() || matches!(name, "" | "~" | "." | "..");
    (!stuck).then(|| above.to_owned())
}

pub fn name(path: &str) -> &str {
    split(without_end_slash(path)).1
}

/// The folder a path means, with `.` and `..` worked out. A relative one is below `project`.
pub fn resolve(path: &str, project: Option<&str>) -> String {
    let path = path.trim();
    let whole = match project {
        Some(project) if is_relative(path) => join(project, path),
        _ => path.to_owned(),
    };
    let separator = slash(&whole);
    let root = match whole.find(['/', '\\']) {
        Some(at) if at == 0 || is_windows(&whole) || whole.starts_with('~') => at + 1,
        _ => 0,
    };
    let (root, rest) = whole.split_at(root);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let joined = format!("{root}{}", parts.join(&separator.to_string()));
    without_end_slash(&joined).to_owned()
}

/// Whether two paths are one folder.
pub fn same(a: &str, b: &str) -> bool {
    let plain = |path: &str| {
        let path = resolve(path, None).replace('\\', "/");
        if is_windows(&path) { path.to_lowercase() } else { path }
    };
    plain(a) == plain(b)
}

/// Where browsing starts. A bare `Desktop/dev` in settings means a folder at home.
pub fn first(base: &str) -> String {
    let base = base.trim();
    match base {
        "" => "~/".into(),
        base if is_path(base) => as_folder(base),
        base => as_folder(&format!("~/{base}")),
    }
}

/// The folder name a clone gets: the last part of the address without `.git`.
pub fn clone_name(remote: &str) -> String {
    let remote = remote.trim();
    let path = remote.split(['?', '#']).next().unwrap_or(remote);
    let (path, hosted) = match path.split_once("://") {
        Some((_, rest)) => (rest, true),
        None => (path, path.contains('@') && path.contains(':')),
    };
    let parts: Vec<&str> =
        path.split(['/', '\\', ':']).filter(|part| !part.trim().is_empty()).collect();
    if hosted && parts.len() < 2 {
        return String::new();
    }
    let last = parts.last().copied().unwrap_or_default().trim();
    let name = last.strip_suffix(".git").unwrap_or(last);
    if matches!(name, "." | "..") { String::new() } else { name.into() }
}

/// `github.com/owner/repo` of a clone address, which the ghq layout uses as the folder.
pub fn clone_host_path(remote: &str) -> Option<String> {
    let remote = remote.trim().split(['?', '#']).next()?;
    let rest = match remote.split_once("://") {
        Some((_, rest)) => rest.to_owned(),
        None => {
            let (host, path) = remote.split_once(':').filter(|(host, _)| host.contains('@'))?;
            format!("{host}/{path}")
        }
    };
    let rest = rest.split_once('@').map_or(&*rest, |(_, host)| host);
    let (host, path) = rest.trim_end_matches('/').split_once('/')?;
    let host = host.split(':').next()?;
    let path = path.strip_suffix(".git").unwrap_or(path).trim_matches('/');
    let fine = !path.is_empty() && !path.split('/').any(|part| matches!(part, "" | "." | ".."));
    fine.then(|| format!("{}/{path}", host.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_resolve_to_one_folder() {
        assert_eq!(resolve("~/code/../work/./app/", None), "~/work/app");
        assert_eq!(resolve("../api", Some("/srv/web")), "/srv/api");
        assert_eq!(resolve("/..", None), "/");
        assert_eq!(resolve(r"C:\code\..\app\", None), r"C:\app");
        assert!(same(r"C:\Code", "c:/code/"));
        assert_eq!(parent("/srv/web/").as_deref(), Some("/srv/"));
        assert_eq!(parent("~/"), None);
        assert_eq!(first("Desktop/dev"), "~/Desktop/dev/");
    }

    #[test]
    fn clone_addresses_name_their_folder() {
        for remote in
            ["https://github.com/a/b.git", "git@github.com:a/b.git", "ssh://git@GitHub.com:22/a/b"]
        {
            assert_eq!(clone_name(remote), "b");
            assert_eq!(clone_host_path(remote).as_deref(), Some("github.com/a/b"));
        }
        assert_eq!(clone_name("https://github.com"), "");
        assert_eq!(clone_host_path("https://github.com/a/../b"), None);
    }
}
