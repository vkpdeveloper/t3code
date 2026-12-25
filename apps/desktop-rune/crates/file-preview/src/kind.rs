//! Which viewer a file opens in, judged by its name.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Markdown,
    Mermaid,
    Html,
    /// Separated values or a JSON object to a line: text with a table view.
    Table,
    /// PDF, office, EPUB, notebook, Parquet: `t3_documents` draws it.
    Document,
    Image,
    Audio,
    Video,
    Font,
    Archive,
    Sqlite,
    /// Known to hold bytes nothing here can show.
    Binary,
}

impl Kind {
    pub fn of(path: &str) -> Self {
        let name = file_name(path);
        let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
        match extension.to_ascii_lowercase().as_str() {
            "avi" | "m2t" | "m2ts" | "m4v" | "mkv" | "mov" | "mp4" | "ogv" | "webm" => Self::Video,
            "mp3" | "wav" | "ogg" | "oga" | "flac" | "aac" | "m4a" | "opus" | "aiff" | "weba" => {
                Self::Audio
            }
            "apng" | "avif" | "bmp" | "heic" | "heif" | "gif" | "ico" | "jfif" | "jpeg" | "jpg"
            | "png" | "svg" | "tif" | "tiff" | "webp" => Self::Image,
            "pdf" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "rtf" | "epub" | "ipynb"
            | "parquet" => Self::Document,
            "zip" | "jar" | "tar" | "gz" | "tgz" => Self::Archive,
            "sqlite" | "sqlite3" | "db" => Self::Sqlite,
            "ttf" | "otf" | "woff" | "woff2" => Self::Font,
            "dmg" => Self::Binary,
            "html" | "htm" => Self::Html,
            "md" | "mdx" | "markdown" | "mdown" | "mkd" => Self::Markdown,
            "mmd" | "mermaid" => Self::Mermaid,
            "csv" | "tsv" | "tab" | "jsonl" | "ndjson" => Self::Table,
            _ => Self::Text,
        }
    }

    /// Read through `projects.readFile` and shown in the editor.
    pub fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Markdown | Self::Mermaid | Self::Html | Self::Table)
    }
}

pub fn file_name(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A path on the machine rather than one inside the workspace.
pub fn is_host_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    path.starts_with(['/', '~', '\\']) || (drive && matches!(bytes[2], b'/' | b'\\'))
}

/// `path` in full. Paths are the server's, so its separators decide, not this machine's.
pub fn absolute(cwd: &str, path: &str) -> String {
    if is_host_path(path) {
        return path.to_owned();
    }
    let separator = if cwd.contains('\\') && !cwd.contains('/') { '\\' } else { '/' };
    format!("{}{separator}{path}", cwd.trim_end_matches(['/', '\\']))
}

/// `path` relative to `cwd` when it lies inside it.
pub fn workspace_path<'a>(cwd: &str, path: &'a str) -> &'a str {
    let root = cwd.trim_end_matches(['/', '\\']);
    let inside = path.strip_prefix(root).and_then(|rest| rest.strip_prefix(['/', '\\']));
    let relative = inside.filter(|rest| !root.is_empty() && !rest.is_empty()).unwrap_or(path);
    relative.strip_prefix("./").unwrap_or(relative)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_decide_the_viewer() {
        assert_eq!(Kind::of("a/b/README.MD"), Kind::Markdown);
        assert_eq!(Kind::of("C:\\x\\photo.JPG"), Kind::Image);
        assert_eq!(Kind::of("dist.tar.gz"), Kind::Archive);
        assert_eq!(Kind::of("logs/run.jsonl"), Kind::Table);
        assert_eq!(Kind::of("data/rows.parquet"), Kind::Document);
        assert_eq!(Kind::of("some.dir/Makefile"), Kind::Text);
        assert_eq!(Kind::of(".gitignore"), Kind::Text);
    }

    #[test]
    fn paths_resolve_against_the_servers_folder() {
        assert_eq!(absolute("/w/app/", "src/a.rs"), "/w/app/src/a.rs");
        assert_eq!(absolute("C:\\w", "a.rs"), "C:\\w\\a.rs");
        assert_eq!(absolute("/w", "/etc/hosts"), "/etc/hosts");
        assert_eq!(workspace_path("/w/app", "/w/app/src/a.rs"), "src/a.rs");
        assert_eq!(workspace_path("/w/app", "/w/apple/a.rs"), "/w/apple/a.rs");
        assert_eq!(workspace_path("/w", "./a.rs"), "a.rs");
    }
}
