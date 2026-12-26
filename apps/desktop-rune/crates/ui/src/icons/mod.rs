//! Every icon the app draws. `Icon` holds interface icons, `Brand` holds product marks, and the
//! functions here find file, agent, editor and saved project icons.

use std::sync::{Arc, LazyLock};

mod brands;
mod file_types;
mod glyphs;
mod lucide_data;

pub use brands::{Brand, agent_mark, editor_mark, host_mark};
pub use glyphs::Icon;
use rune::{Color, El, Image, ImageCache, SurfaceFit, el};
use t3_core::App;
use t3_core::theme::Colors;

use crate::rgb;

/// The one mark its maker only publishes as a picture, which an icon cannot hold: 64 by 64, RGBA.
static ANTIGRAVITY: LazyLock<Image> = LazyLock::new(|| {
    let mark = include_bytes!("antigravity.rgba").to_vec();
    let mark = ImageCache::new(Arc::new(|| {})).rgba(64, 64, mark);
    // Nothing would redraw it once ready. It is tiny, so this takes no time.
    let _ = mark.wait();
    mark
});

/// An interface icon: `icon(Icon::Check, 16.0).color(..)`. Without a colour it is white, which
/// light themes hide.
pub fn icon(icon: Icon, size: f32) -> El {
    rune::icon(icon.glyph(), size).a11y_hidden()
}

/// A product mark in its own colours, or in the text colour when it has none.
pub fn brand(app: &App, mark: Brand, size: f32) -> El {
    if mark == Brand::Antigravity {
        return el()
            .size(size, size)
            .pixels_fit(ANTIGRAVITY.pixels(), SurfaceFit::Fit)
            .a11y_hidden();
    }
    let tint = mark.tint(app.colors.is_dark()).map_or(app.colors.text, rgb);
    rune::icon(mark.glyph(), size).color(tint).a11y_hidden()
}

/// The mark of an agent by driver kind (`codex`, `claudeAgent`), or a robot for one without a mark.
pub fn agent_icon(app: &App, driver: &str, size: f32) -> El {
    or_icon(app, agent_mark(driver), Icon::Bot, size)
}

/// The mark of an editor by id (`vscode`, `zed`), or a code file for one without a mark.
pub fn editor_icon(app: &App, id: &str, size: f32) -> El {
    or_icon(app, editor_mark(id), Icon::FileCode2, size)
}

/// The mark of a code host by kind (`github`, `gitlab`), or a branch for one without a mark.
pub fn host_icon(app: &App, kind: &str, size: f32) -> El {
    or_icon(app, host_mark(kind), Icon::GitBranch, size)
}

fn or_icon(app: &App, mark: Option<Brand>, fallback: Icon, size: f32) -> El {
    match mark {
        Some(mark) => brand(app, mark, size),
        None => icon(fallback, size).color(app.colors.text_muted),
    }
}

/// The icon of the file at `path`, chosen by its name and extension.
pub fn file_icon(path: &str, size: f32) -> El {
    let (glyph, color) = &file_types::FILES[file_index(path)];
    rune::icon(glyph, size).color(rgb(*color)).a11y_hidden()
}

/// Like [`file_icon`], using the MIME type when the name says nothing.
pub fn attachment_icon(name: &str, mime: &str, size: f32) -> El {
    let extension = match mime {
        "image/png" => "a.png",
        "image/jpeg" => "a.jpg",
        "image/gif" => "a.gif",
        "image/webp" => "a.webp",
        "application/pdf" => "a.pdf",
        "application/zip" => "a.zip",
        "application/vnd.sqlite3" => "a.sqlite",
        "text/x-python" => "a.py",
        "text/javascript" => "a.js",
        "text/x-ruby" => "a.rb",
        "text/x-shellscript" => "a.sh",
        _ => name,
    };
    file_icon(if file_index(name) == 0 { extension } else { name }, size)
}

/// The folder icon beside [`file_icon`]s.
pub fn folder_icon(app: &App, size: f32) -> El {
    icon(Icon::Folder, size).color(app.colors.text_muted)
}

fn file_index(path: &str) -> usize {
    fn find(table: &[(&str, u8)], key: &str) -> Option<usize> {
        let at = table.binary_search_by(|(name, _)| (*name).cmp(key)).ok()?;
        Some(table[at].1.into())
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    // "app.test.ts" tries "test.ts" before "ts".
    let extensions = || name.match_indices('.').map(|(at, _)| &name[at + 1..]);
    find(&file_types::APP_NAMES, &name)
        .or_else(|| extensions().find_map(|ext| find(&file_types::APP_EXTENSIONS, ext)))
        .or_else(|| find(&file_types::NAMES, &name))
        .or_else(|| extensions().find_map(|ext| find(&file_types::EXTENSIONS, ext)))
        .unwrap_or(0)
}

/// The icon a project saved by name (`git-branch`). These are Lucide's, unlike the interface icons.
pub fn lucide(name: &str) -> Option<&'static rune::Icon> {
    let mut pascal = String::with_capacity(name.len());
    for part in name.split('-') {
        let mut letters = part.chars();
        pascal.extend(letters.next().map(|c| c.to_ascii_uppercase()));
        pascal.push_str(letters.as_str());
    }
    let names = &lucide_data::NAMES;
    let at = names.binary_search_by(|(known, _)| (*known).cmp(&pascal)).ok()?;
    lucide_data::ICONS.get(usize::from(names[at].1))
}

/// Every icon a project can pick, in name order. `name` is what gets saved.
pub fn lucide_icons() -> &'static [rune::Icon] {
    &lucide_data::ICONS
}

/// A pull request's state mark and colour: `open`, `draft`, `closed` or `merged`.
pub fn pull_request_mark(app: &App, state: &str) -> (Icon, Color) {
    let c = &app.colors;
    match state {
        "merged" => (Icon::GitMerge, merged_color(c)),
        "closed" => (Icon::GitPullRequestClosed, if c.is_dark() { rgb(0xffa2a2) } else { c.error }),
        "draft" => (Icon::GitPullRequestDraft, c.text_muted),
        _ => (Icon::GitPullRequestArrow, open_color(c)),
    }
}

/// An open issue or pull request.
pub fn open_color(c: &Colors) -> Color {
    if c.is_dark() { rgb(0x5ee9b5) } else { c.success }
}

/// A merged pull request, or an issue closed as done.
pub fn merged_color(c: &Colors) -> Color {
    rgb(if c.is_dark() { 0xc4b4ff } else { 0x7c3aed })
}

/// The icon of a machine by its saved kind (`laptop`, `mac-mini`, `linux`).
pub fn machine_icon(app: &App, kind: &str, size: f32) -> El {
    let machine = match kind {
        "linux" => return brand(app, Brand::Linux, size),
        "cloud" => Icon::Cloud,
        "desktop" => Icon::Monitor,
        "laptop" => Icon::Laptop,
        "mac-mini" => Icon::MacMini,
        "mac-studio" => Icon::MacStudio,
        _ => Icon::Server,
    };
    icon(machine, size).color(app.colors.text_muted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_name(path: &str) -> &'static str {
        file_types::FILES[file_index(path)].0.name
    }

    #[test]
    fn file_icons_prefer_exact_names_then_the_longest_extension() {
        assert_eq!(file_name("src/unknown.zzz"), file_types::FILES[0].0.name);
        assert_eq!(file_name("a/b/MAIN.RS"), file_name("lib.rs"));
        assert_ne!(file_name("lib.rs"), file_types::FILES[0].0.name);
        assert_ne!(file_name("package.json"), file_name("data.json"));
        assert_eq!(file_name("Dockerfile"), file_name("dockerfile"));
    }

    #[test]
    fn saved_project_icons_resolve_with_aliases() {
        assert_eq!(lucide("git-branch").map(|i| i.name), Some("git-branch"));
        assert!(lucide("home").is_some());
        assert!(lucide("no-such-icon").is_none());
        for icon in lucide_icons() {
            assert!(lucide(icon.name).is_some(), "{} does not resolve", icon.name);
        }
    }
}
