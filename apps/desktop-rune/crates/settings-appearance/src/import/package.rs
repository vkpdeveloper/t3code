//! Reads the colour themes in a VS Code extension package. The package is somebody else's, so its
//! sizes are checked before anything is unpacked, and nothing is ever written to disk.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

use serde_json::{Map, Value, json};
use zip::ZipArchive;

use super::openvsx::{Extension, contributions, has_license, object, short_hash};
use crate::theme::{Collection, Problem, Theme, fail, id_from_name};
use crate::{names, vscode};

const MAX_ENTRIES: usize = 5_000;
const MAX_UNPACKED: u64 = 100 * 1024 * 1024;
const MAX_RATIO: u64 = 200;
const MAX_FILE: u64 = 256 * 1024;
const MAX_THEMES: usize = 40;
const MAX_DEPTH: usize = 8;
const MAX_THEME_FILES: usize = MAX_THEMES * MAX_DEPTH;
const MAX_PATH: usize = 1_024;
const MAX_COLOR: usize = 128;
const MAX_RULES: usize = 2_000;
/// Nesting of a TextMate file, whose reader calls itself.
const MAX_PLIST_DEPTH: usize = 16;

/// The workbench colours a theme is made from. The rest are dropped.
const WORKBENCH: [&str; 48] = [
    "activityBar.background",
    "activityBarBadge.background",
    "badge.background",
    "button.background",
    "button.foreground",
    "button.hoverBackground",
    "contrastBorder",
    "descriptionForeground",
    "disabledForeground",
    "dropdown.background",
    "dropdown.border",
    "editor.background",
    "editor.foreground",
    "editor.findMatchBackground",
    "editor.findMatchForeground",
    "editor.findMatchHighlightBackground",
    "editor.findMatchHighlightForeground",
    "editor.selectionBackground",
    "editorCursor.foreground",
    "editorError.foreground",
    "editorGroup.border",
    "editorPane.background",
    "editorWarning.foreground",
    "editorWidget.background",
    "errorForeground",
    "focusBorder",
    "foreground",
    "input.background",
    "input.border",
    "input.placeholderForeground",
    "list.activeSelectionBackground",
    "list.hoverBackground",
    "list.inactiveSelectionBackground",
    "menu.background",
    "panel.background",
    "panel.border",
    "progressBar.background",
    "quickInput.background",
    "scrollbarSlider.background",
    "sideBar.background",
    "sideBar.border",
    "sideBar.foreground",
    "terminal.background",
    "terminal.foreground",
    "terminal.selectionBackground",
    "terminalCursor.foreground",
    "textCodeBlock.background",
    "textLink.foreground",
];

pub(super) fn check_count(themes: usize) -> Result<(), Problem> {
    match themes {
        0 => fail("That extension does not contain color themes."),
        1..=MAX_THEMES => Ok(()),
        _ => fail("That extension contains too many color themes to import safely."),
    }
}

/// Reads the sizes the package's directory claims, before a library trusts them. Returns the
/// bytes without the trailing comment, which can hide a second directory.
fn inspected(bytes: &[u8]) -> Result<Vec<u8>, Problem> {
    let short = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let last = bytes.len().checked_sub(22);
    let ends_here = |at: &usize| {
        long(*at) == Some(0x0605_4b50)
            && short(at + 20).is_some_and(|comment| at + 22 + comment as usize == bytes.len())
    };
    let first = bytes.len().saturating_sub(65_557);
    let end = last.and_then(|last| (first..=last).rev().find(ends_here));
    let Some(end) = end else {
        return fail("That extension package has no ZIP directory.");
    };
    let invalid = || Problem::new("That extension package has an invalid ZIP directory.");
    let size = long(end + 12).ok_or_else(invalid)? as usize;
    let mut at = long(end + 16).ok_or_else(invalid)? as usize;
    if at.checked_add(size) != Some(end) {
        return Err(invalid());
    }
    let (mut entries, mut total) = (0, 0);
    while at < end {
        if at + 46 > end || long(at) != Some(0x0201_4b50) {
            return Err(invalid());
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return fail("That extension package has too many files.");
        }
        let packed = long(at + 20).ok_or_else(invalid)?;
        let unpacked = long(at + 24).ok_or_else(invalid)?;
        if packed == u32::MAX || unpacked == u32::MAX {
            return fail("That extension package has unsupported ZIP64 metadata.");
        }
        let (packed, unpacked) = (u64::from(packed), u64::from(unpacked));
        total += unpacked;
        if total > MAX_UNPACKED {
            return fail("That extension package expands beyond the safe import limit.");
        }
        if unpacked > packed * MAX_RATIO {
            return fail("That extension package has an unsafe compression ratio.");
        }
        // The entry's name, extra data and comment follow its fixed part.
        let follow = [28, 30, 32].map(|length| short(at + length).map_or(0, usize::from));
        at += 46 + follow.iter().sum::<usize>();
    }
    if at != end {
        return Err(invalid());
    }
    let mut plain = bytes[..end + 22].to_vec();
    plain[end + 20..].fill(0);
    Ok(plain)
}

/// Where `path` leads inside the package, starting beside the file `from`. `None` if that is
/// outside the package.
fn safe_path(path: &str, from: &str) -> Option<String> {
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    if path.len() > MAX_PATH || path.contains('\0') || path.starts_with('/') || drive {
        return None;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if parts.len() <= 1 => return None,
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    if parts.first() != Some(&"extension") {
        parts.insert(0, "extension");
    }
    Some(parts.join("/"))
}

/// A theme file with everything it includes.
#[derive(Clone, Default)]
struct Resolved {
    colors: Map<String, Value>,
    rules: Vec<Value>,
}

struct Reader {
    archive: ZipArchive<Cursor<Vec<u8>>>,
    /// Files read so far, against extensions that include their way to thousands.
    files: usize,
    themes: HashMap<String, Resolved>,
    rules: HashMap<String, Vec<Value>>,
}

impl Reader {
    fn open(bytes: &[u8]) -> Result<Self, Problem> {
        let archive = ZipArchive::new(Cursor::new(inspected(bytes)?)).ok();
        let archive = archive.filter(|archive| {
            archive
                .file_names()
                .all(|name| name.is_ok_and(|name| safe_path(&name, "extension/").is_some()))
        });
        let Some(archive) = archive else {
            return fail("That Open VSX extension package could not be opened.");
        };
        Ok(Self { archive, files: 0, themes: HashMap::new(), rules: HashMap::new() })
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let mut file = self.archive.by_name(path).ok()?.take(MAX_FILE + 1);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= MAX_FILE).then_some(bytes)
    }

    fn count_file(&mut self) -> Option<()> {
        self.files += 1;
        (self.files <= MAX_THEME_FILES).then_some(())
    }

    /// `above` holds the files that led here through their includes.
    fn theme(&mut self, path: &str, above: &mut Vec<String>) -> Option<Resolved> {
        if above.len() >= MAX_DEPTH || above.iter().any(|known| known == path) {
            return None;
        }
        if let Some(known) = self.themes.get(path) {
            return Some(known.clone());
        }
        self.count_file()?;
        let file = object(&self.read(path)?)?;
        let mut own = Resolved::default();
        for (key, color) in file.get("colors").and_then(Value::as_object).into_iter().flatten() {
            let fits = color.as_str().is_some_and(|color| color.len() <= MAX_COLOR);
            if fits && WORKBENCH.contains(&key.as_str()) {
                own.colors.insert(key.clone(), color.clone());
            }
        }
        match file.get("tokenColors") {
            Some(Value::Array(rules)) => {
                own.rules = rules.iter().take(MAX_RULES).cloned().collect()
            }
            Some(Value::String(name)) if !name.trim().is_empty() => {
                own.rules = self.token_file(&safe_path(name, path)?)?;
                // VS Code takes the editor's text colour from the rule without a scope.
                let everything = own.rules.iter().rev().find(|rule| {
                    let scope = rule.get("scope").and_then(Value::as_str);
                    scope.unwrap_or_default().is_empty()
                        && rule.get("settings").is_some_and(Value::is_object)
                });
                let color =
                    everything.and_then(|rule| rule["settings"].get("foreground")?.as_str());
                if let Some(color) = color.filter(|color| color.len() <= MAX_COLOR) {
                    own.colors.insert("editor.foreground".into(), color.into());
                }
            }
            _ => {}
        }
        if let Some(include) = file.get("include").and_then(Value::as_str) {
            above.push(path.to_owned());
            let mut base = self.theme(&safe_path(include, path)?, above)?;
            above.pop();
            base.colors.extend(own.colors);
            // Later rules win ties, so a file's own follow the ones it includes.
            base.rules.extend(own.rules);
            own = base;
        }
        self.themes.insert(path.to_owned(), own.clone());
        Some(own)
    }

    fn token_file(&mut self, path: &str) -> Option<Vec<Value>> {
        if let Some(known) = self.rules.get(path) {
            return Some(known.clone());
        }
        self.count_file()?;
        let bytes = self.read(path)?;
        let rules = textmate_rules(&String::from_utf8_lossy(&bytes))?;
        self.rules.insert(path.to_owned(), rules.clone());
        Some(rules)
    }
}

/// The `settings` of a TextMate theme, which is a property list.
fn textmate_rules(source: &str) -> Option<Vec<Value>> {
    // Real ones name Apple's document type, which is never fetched.
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let source = source.trim_start_matches('\u{feff}');
    let file = roxmltree::Document::parse_with_options(source, options).ok()?;
    let root = file.root_element();
    if !root.has_tag_name("plist") {
        return None;
    }
    let mut theme = plist(root.first_element_child()?, 0)?;
    let Value::Array(mut rules) = theme.get_mut("settings")?.take() else {
        return None;
    };
    rules.truncate(MAX_RULES);
    Some(rules)
}

fn plist(node: roxmltree::Node, depth: usize) -> Option<Value> {
    if depth > MAX_PLIST_DEPTH {
        return None;
    }
    let words = || {
        let words = node.descendants().filter(roxmltree::Node::is_text);
        words.filter_map(|word| word.text()).collect::<String>()
    };
    let mut children = node.children().filter(roxmltree::Node::is_element);
    match node.tag_name().name() {
        "dict" => {
            let mut entries = Map::new();
            while let (Some(key), Some(value)) = (children.next(), children.next()) {
                if let (Some(key), Some(value)) = (key.text(), plist(value, depth + 1)) {
                    entries.insert(key.to_owned(), value);
                }
            }
            Some(Value::Object(entries))
        }
        "array" => Some(children.filter_map(|child| plist(child, depth + 1)).collect()),
        "string" => Some(Value::String(words())),
        _ => None,
    }
}

/// Every colour theme in the package, light and dark ones joined, as one collection.
pub(super) fn themes(bytes: &[u8], extension: &Extension) -> Result<Vec<Theme>, Problem> {
    let mut reader = Reader::open(bytes)?;
    let manifest = reader.read("extension/package.json").and_then(|bytes| object(&bytes));
    let manifest = manifest
        .ok_or_else(|| Problem::new("That Open VSX extension package could not be opened."))?;
    let word = |key: &str| manifest.get(key).and_then(Value::as_str).unwrap_or_default();
    let id = format!("{}.{}", word("publisher"), word("name")).to_lowercase();
    if id != extension.id.to_lowercase() || word("version") != extension.version {
        return fail("That extension package does not match the selected Open VSX theme.");
    }
    if !has_license(&manifest, &extension.license) {
        return fail("That extension package does not match its advertised license.");
    }
    let listed = contributions(&manifest);
    check_count(listed.len())?;
    let mut paths = Vec::new();
    let mut found = Vec::new();
    for listing in listed {
        let read = read_theme(&mut reader, listing, &extension.name);
        let Some((path, theme)) = read else {
            return fail(
                "One or more color themes in that extension could not be imported safely.",
            );
        };
        let file = path.rsplit('/').next().unwrap_or_default().to_owned();
        // The same file can be listed twice under two names.
        let repeats = paths.iter().filter(|known| **known == path).count();
        let source = if repeats == 0 { path.clone() } else { format!("{path}\0{repeats}") };
        paths.push(path);
        found.push((theme, file, theme_id(&id, &source)));
    }
    let ids: Vec<String> = found.iter().map(|(_, _, id)| id.clone()).collect();
    let named = found.into_iter().map(|(theme, file, _)| (theme, Some(file))).collect();
    let named = names::told_apart(named).into_iter().zip(ids);
    let named = named.map(|(theme, id)| Theme { id, ..theme }).collect();
    let pair = |light: &Theme, dark: &Theme| {
        let mut both = [light.id.as_str(), dark.id.as_str()];
        both.sort_unstable();
        theme_id(&id, &both.join(":"))
    };
    let label = names::truncated(&extension.name).trim().to_owned();
    let label =
        if label.is_empty() { extension.collection.chars().take(48).collect() } else { label };
    let collection = Collection { id: extension.collection.clone(), label };
    let themes = distinctly_named(names::paired(named, Some(&pair)));
    Ok(themes
        .into_iter()
        .map(|theme| Theme { collection: Some(collection.clone()), ..theme })
        .collect())
}

fn theme_id(extension: &str, source: &str) -> String {
    format!("ovx-theme-{}", short_hash(&format!("{extension}:{source}")))
}

fn read_theme(
    reader: &mut Reader,
    listing: &Map<String, Value>,
    extension: &str,
) -> Option<(String, Theme)> {
    let word = |key: &str| listing.get(key).and_then(Value::as_str);
    let path = safe_path(word("path")?, "extension/")?;
    let file = reader.theme(&path, &mut Vec::new())?;
    let label = word("label").map(str::trim).filter(|label| !label.is_empty());
    let mut theme = json!({
        "colors": file.colors,
        "tokenColors": file.rules,
        "displayName": label.unwrap_or(extension),
    });
    let kind = match word("uiTheme") {
        Some("vs") => Some("light"),
        Some("vs-dark") => Some("dark"),
        Some(contrast @ ("hc-black" | "hc-light")) => Some(contrast),
        _ => None,
    };
    if let Some(kind) = kind {
        theme["type"] = kind.into();
    }
    Some((path, vscode::from_vscode(&theme).ok()?))
}

/// Numbers the themes whose names would read the same. Their ids are already apart.
fn distinctly_named(themes: Vec<Theme>) -> Vec<Theme> {
    let all: HashSet<String> = themes.iter().map(|theme| id_from_name(&theme.label)).collect();
    let mut seen = HashSet::new();
    let name = |theme: Theme| {
        if seen.insert(id_from_name(&theme.label)) {
            return theme;
        }
        let free =
            (2..100).map(|n| names::numbered(&theme.label, &format!(" {n}"))).find(|label| {
                let id = id_from_name(label);
                !all.contains(&id) && seen.insert(id)
            });
        Theme { label: free.unwrap_or_else(|| theme.label.clone()), ..theme }
    };
    themes.into_iter().map(name).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::super::openvsx::sample;
    use super::*;
    use crate::theme::Appearance;
    use t3_core::App;

    fn packed(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn manifest(themes: Value) -> String {
        json!({"publisher": "acme", "name": "night", "version": "1.2.0", "license": "mit",
            "contributes": {"themes": themes}})
        .to_string()
    }

    fn problem(bytes: &[u8]) -> String {
        themes(bytes, &sample()).unwrap_err().text(&App::default())
    }

    #[test]
    fn paths_stay_inside_the_package() {
        let from = "extension/themes/dark.json";
        assert_eq!(safe_path("./base.json", from).unwrap(), "extension/themes/base.json");
        assert_eq!(safe_path("..\\base.json", from).unwrap(), "extension/base.json");
        assert_eq!(safe_path("themes/a.json", "extension/").unwrap(), "extension/themes/a.json");
        for bad in ["../../x", "/etc/passwd", "C:\\x", "a\0b", &"a/".repeat(600)] {
            assert_eq!(safe_path(bad, from), None, "{bad}");
        }
    }

    #[test]
    fn an_extension_becomes_a_collection() {
        let files = manifest(json!([
            {"label": "Night Dark", "uiTheme": "vs-dark", "path": "./t/dark.json"},
            {"label": "Night Light", "uiTheme": "vs", "path": "./t/light.json"},
            {"label": "Old", "uiTheme": "vs-dark", "path": "t/old.json"},
        ]));
        let tokens = r##"<?xml version="1.0"?>
            <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/x.dtd">
            <plist version="1.0"><dict><key>settings</key><array><dict><key>settings</key>
            <dict><key>foreground</key><string>#abcdef</string></dict></dict></array></dict></plist>"##;
        let bytes = packed(&[
            ("extension/package.json", &files),
            ("extension/t/base.json", r##"{"colors": {"editor.background": "#101018"}}"##),
            (
                "extension/t/dark.json",
                r##"{"include": "./base.json", /* own */
                "colors": {"focusBorder": "#ff8800"},}"##,
            ),
            ("extension/t/light.json", r##"{"colors": {"editor.background": "#fafafa"}}"##),
            (
                "extension/t/old.json",
                r##"{"tokenColors": "./old.tmTheme",
                "colors": {"editor.background": "#000000"}}"##,
            ),
            ("extension/t/old.tmTheme", tokens),
        ]);
        let themes = themes(&bytes, &sample()).ok().unwrap();
        let names: Vec<_> = themes.iter().map(|theme| theme.label.as_str()).collect();
        assert_eq!(names, ["Night", "Old"]);
        let night = &themes[0];
        assert!(night.colors_for(Appearance::Dark).is_some() && night.variant.is_some());
        assert_eq!(night.collection.as_ref().unwrap().id, "open-vsx:acme.night");
        assert!(themes.iter().all(|theme| theme.id.starts_with("ovx-theme-")));
        assert_eq!(themes[1].colors[crate::roles::Role::Text].hex(), "#abcdef");
    }

    #[test]
    fn packages_that_could_do_harm_are_refused() {
        let one = |path: &str| manifest(json!([{"uiTheme": "vs-dark", "path": path}]));
        let unsafe_import =
            "One or more color themes in that extension could not be imported safely.";
        let looped = [
            ("extension/package.json", one("a.json")),
            ("extension/a.json", r#"{"include": "b.json"}"#.to_owned()),
            ("extension/b.json", r#"{"include": "a.json"}"#.to_owned()),
        ];
        let looped: Vec<_> = looped.iter().map(|(name, text)| (*name, text.as_str())).collect();
        assert_eq!(problem(&packed(&looped)), unsafe_import);
        assert_eq!(problem(&packed(&[("extension/package.json", &one("../../a"))])), unsafe_import);

        let bomb = " ".repeat(4 * 1024 * 1024);
        assert_eq!(
            problem(&packed(&[("extension/bomb.json", &bomb)])),
            "That extension package has an unsafe compression ratio.",
        );
        assert_eq!(problem(b"not a zip"), "That extension package has no ZIP directory.");
        let mut other = sample();
        other.version = "9.0.0".into();
        let bytes = packed(&[("extension/package.json", &one("a.json"))]);
        assert_eq!(
            themes(&bytes, &other).unwrap_err().text(&App::default()),
            "That extension package does not match the selected Open VSX theme.",
        );
    }

    #[test]
    fn deep_token_files_do_not_overflow() {
        let deep = "<array>".repeat(20_000) + &"</array>".repeat(20_000);
        assert!(textmate_rules(&format!("<plist>{deep}</plist>")).is_none());
    }
}
