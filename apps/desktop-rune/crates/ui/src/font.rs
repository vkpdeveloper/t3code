//! Text sizes and families: the system's own face, such as SF Pro on macOS, and JetBrains Mono for
//! code.

use rune::{TextStyle, Tx};

/// Dialog and empty state titles.
pub const TITLE: TextStyle = TextStyle::new(17.0, 600.0).lh(24.0);
/// Page and panel titles.
pub const HEADING: TextStyle = TextStyle::new(15.0, 600.0).lh(22.0);
/// Controls, messages and settings titles.
pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0);
pub const BODY_MEDIUM: TextStyle = TextStyle::new(14.0, 500.0).lh(20.0);
/// Sidebar rows and cards.
pub const ROW: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
pub const ROW_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0);
/// A project's name over its threads.
pub const ROW_STRONG: TextStyle = TextStyle::new(13.0, 600.0).lh(20.0);
/// Descriptions and secondary lines.
pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);
pub const SMALL_MEDIUM: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
/// Times, counts and keycaps.
pub const TINY: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0);
pub const TINY_MEDIUM: TextStyle = TextStyle::new(11.0, 500.0).lh(16.0);
pub const MICRO: TextStyle = TextStyle::new(10.0, 500.0).lh(12.0);
/// Paths, commands and code in the interface.
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).mono();
/// The name above a group of rows.
pub const LABEL: TextStyle = SMALL_MEDIUM;

/// The interface and code families when the person has not picked their own. Rune finds a system's
/// own face by its name only: `system-ui` matches nothing, and SF Pro goes by `System Font`.
pub const SANS: &str = if cfg!(target_os = "macos") {
    "'System Font', Inter"
} else if cfg!(target_os = "windows") {
    "'Segoe UI', Inter"
} else {
    "Inter"
};
/// With the icons that prompts and command line tools draw, where that version is installed.
pub const CODE: &str = "'JetBrainsMono Nerd Font', 'JetBrains Mono', ui-monospace";

/// Switches the whole app to the chosen families. `None` or blank means the default.
pub fn apply(tx: &mut Tx, sans: Option<&str>, code: Option<&str>) {
    let pick = |chosen: Option<&str>, default: &str| {
        chosen.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(default).to_owned()
    };
    tx.set_font_families(pick(sans, SANS), pick(code, CODE));
}
