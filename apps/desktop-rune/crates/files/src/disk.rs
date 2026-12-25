//! Changes to files on this machine. The server has no methods for these, so they are only offered
//! where the app can reach the files itself. Nothing here replaces a file that is already there.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Why a name cannot be used, if it cannot. A new one may name folders on the way: `ui/button.rs`.
pub fn name_problem(name: &str, may_nest: bool) -> Option<&'static str> {
    let bad = |part: &str| part.is_empty() || part == "." || part == ".." || part.contains('\0');
    let windows = |c: char| c == '\\' || (cfg!(windows) && "<>:\"|?*".contains(c));
    if name.trim().is_empty() {
        Some("Enter a name.")
    } else if (!may_nest && name.contains('/'))
        || name.split('/').any(bad)
        || name.contains(windows)
    {
        Some("This name is not valid.")
    } else {
        None
    }
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn taken(path: &Path) -> io::Error {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    io::Error::new(io::ErrorKind::AlreadyExists, format!("{name} already exists."))
}

pub fn create(path: &Path, folder: bool) -> io::Result<()> {
    if exists(path) {
        return Err(taken(path));
    }
    if folder {
        return fs::create_dir_all(path);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::File::create_new(path).map(drop)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    // On a disk that ignores case, `readme` is already there when it is to become `README`.
    let is_same = || matches!((from.canonicalize(), to.canonicalize()), (Ok(a), Ok(b)) if a == b);
    let only_case = from.parent() == to.parent()
        && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase();
    if exists(to) && !(only_case && is_same()) {
        return Err(taken(to));
    }
    fs::rename(from, to)
}

/// Moves each of `from` into `folder`, stopping at the first that cannot go.
pub fn move_into(from: &[PathBuf], folder: &Path) -> io::Result<()> {
    for path in from {
        let Some(name) = path.file_name() else { continue };
        rename(path, &folder.join(name))?;
    }
    Ok(())
}

/// Copies each of `from` into `folder`, under a new name where the name is taken. Returns where
/// they went.
pub fn copy_into(from: &[PathBuf], folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut made = Vec::new();
    for path in from {
        let Some(name) = path.file_name() else { continue };
        let is_inside = |a: io::Result<PathBuf>, b: io::Result<PathBuf>| matches!((a, b), (Ok(folder), Ok(path)) if folder.starts_with(&path));
        if path.is_dir() && is_inside(folder.canonicalize(), path.canonicalize()) {
            let why = "A folder cannot be copied into itself.";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
        }
        let to = free_name(folder, &name.to_string_lossy(), path.is_dir());
        copy(path, &to)?;
        made.push(to);
    }
    Ok(made)
}

/// Copies `path` beside itself as `name copy.ext`.
pub fn duplicate(path: &Path) -> io::Result<PathBuf> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let to = free_name(folder, &name.to_string_lossy(), path.is_dir());
    copy(path, &to)?;
    Ok(to)
}

/// `name` in `folder`, or `name copy`, `name copy 2` and so on when it is taken.
fn free_name(folder: &Path, name: &str, is_folder: bool) -> PathBuf {
    let (stem, extension) = if is_folder { (name, "") } else { split_extension(name) };
    let copies = (1..).map(|count| match count {
        1 => format!("{stem} copy{extension}"),
        _ => format!("{stem} copy {count}{extension}"),
    });
    let names = std::iter::once(name.to_owned()).chain(copies);
    let mut free = names.map(|name| folder.join(name)).skip_while(|path| exists(path));
    free.next().unwrap_or_else(|| folder.join(name))
}

/// `app.test` and `.ts`. A dotfile's name is not an extension.
pub fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return copy_link(from, to);
    }
    if !kind.is_dir() {
        let mut target = fs::File::create_new(to)?;
        let mut source = fs::File::open(from)?;
        io::copy(&mut source, &mut target)?;
        return fs::set_permissions(to, source.metadata()?.permissions());
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(windows)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    if from.is_dir() {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}

/// Puts everything in the system's trash, where it can be brought back from.
pub fn discard(paths: &[PathBuf]) -> io::Result<()> {
    trash::delete_all(paths).map_err(|error| match error {
        trash::Error::Os { description, .. } => io::Error::other(description),
        error => io::Error::other(error.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("t3-files-{name}-{}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nothing_that_is_there_is_replaced() {
        let folder = Folder::new("keep");
        let (a, b) = (folder.write("a.txt", "a"), folder.write("b.txt", "b"));
        folder.write("in/a.txt", "inner");
        assert!(rename(&a, &b).is_err());
        assert!(create(&b, false).is_err() && create(&b, true).is_err());
        assert!(move_into(std::slice::from_ref(&a), &folder.0.join("in")).is_err());
        assert_eq!(folder.read("a.txt").as_deref(), Some("a"));
        assert_eq!(folder.read("b.txt").as_deref(), Some("b"));
        assert_eq!(folder.read("in/a.txt").as_deref(), Some("inner"));
    }

    #[test]
    fn copies_get_a_free_name_and_whole_folders() {
        let folder = Folder::new("copy");
        let file = folder.write("app.test.ts", "x");
        folder.write("src/deep/a.rs", "a");
        duplicate(&file).unwrap();
        assert_eq!(duplicate(&file).unwrap(), folder.0.join("app.test copy 2.ts"));
        assert_eq!(folder.read("app.test copy.ts").as_deref(), Some("x"));
        duplicate(&folder.0.join("src")).unwrap();
        assert_eq!(folder.read("src copy/deep/a.rs").as_deref(), Some("a"));
        assert!(copy_into(&[folder.0.join("src")], &folder.0.join("src/deep")).is_err());
        assert_eq!(split_extension(".env"), (".env", ""));
    }

    #[test]
    fn new_names_may_bring_folders_but_not_escape() {
        let folder = Folder::new("names");
        create(&folder.0.join("ui/parts/button.rs"), false).unwrap();
        assert_eq!(folder.read("ui/parts/button.rs").as_deref(), Some(""));
        assert_eq!(name_problem("ui/button.rs", true), None);
        for bad in ["", "  ", "../x", "a//b", "/etc", "a/"] {
            assert!(name_problem(bad, true).is_some(), "{bad:?}");
        }
        assert!(name_problem("a/b", false).is_some());
    }
}
