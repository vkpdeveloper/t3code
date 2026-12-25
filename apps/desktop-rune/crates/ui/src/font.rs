//! Text sizes and families. Inter ships with Rune and code uses the system's monospace face, so
//! nothing has to be installed.

use rune::{TextStyle, Tx};

/// Dialog and empty state titles.
pub const TITLE: TextStyle = TextStyle::new(20.0, 600.0).lh(27.0);
/// Page and panel titles.
pub const HEADING: TextStyle = TextStyle::new(15.0, 600.0).lh(22.0);
/// Controls, messages and settings titles.
pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0);
pub const BODY_MEDIUM: TextStyle = TextStyle::new(14.0, 500.0).lh(20.0);
/// Sidebar rows and cards.
pub const ROW: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
pub const ROW_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0);
/// Descriptions and secondary lines.
pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0).lh(17.0);
pub const SMALL_MEDIUM: TextStyle = TextStyle::new(12.0, 500.0).lh(17.0);
/// Times, counts and keycaps.
pub const TINY: TextStyle = TextStyle::new(11.0, 400.0).lh(16.0);
pub const TINY_MEDIUM: TextStyle = TextStyle::new(11.0, 500.0).lh(16.0);
pub const MICRO: TextStyle = TextStyle::new(10.0, 500.0).lh(12.0);
/// Paths, commands and code in the interface.
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).mono();
/// Capitals above a group of rows.
pub const LABEL: TextStyle = TextStyle::new(11.0, 500.0).lh(16.0).tracking(0.44);

/// The interface and code families when the person has not picked their own.
pub const SANS: &str = "Inter";
pub const CODE: &str = "ui-monospace";

/// Switches the whole app to the chosen families. `None` or blank means the default.
pub fn apply(tx: &mut Tx, sans: Option<&str>, code: Option<&str>) {
    let pick = |chosen: Option<&str>, default: &str| {
        chosen.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(default).to_owned()
    };
    tx.set_font_families(pick(sans, SANS), pick(code, CODE));
}
