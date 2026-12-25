//! The app's widgets: icons, buttons, fields, menus, dialogs, toasts and settings rows, with their
//! motion. Everything takes `&App`, so colours and sizes come from the theme.
//!
//! Popups keep their own open state under the key you give them, so a view only describes them:
//!
//! ```ignore
//! let trigger = Button::icon(Icon::Ellipsis, "More actions").key("thread-more").build(app);
//! menu(app, "thread-menu", trigger, |menu| {
//!     menu.item(MenuItem::new("Rename").icon(Icon::Pencil).on_select(|app, tx| rename(app, tx)))
//!         .separator()
//!         .item(MenuItem::new("Delete").icon(Icon::Trash2).danger().on_select(|app, tx| {
//!             confirm(app, tx, Confirm::new("Delete thread?").action("Delete").danger().on_confirm(delete));
//!         }))
//! })
//! ```

mod actions;
mod avatar;
mod badge;
mod button;
mod dialog;
mod field;
pub mod font;
mod icons;
mod layout;
mod look;
mod menu;
pub mod motion;
mod popover;
mod qr;
mod select;
mod settings;
mod state;
mod status;
mod toast;
mod toggles;

pub use actions::*;
pub use avatar::*;
pub use badge::*;
pub use button::*;
pub use dialog::*;
pub use field::*;
pub use icons::*;
pub use layout::*;
pub use menu::*;
pub use popover::*;
pub use qr::*;
use rune::Color;
/// Where a popup sits beside its trigger.
pub use rune_kit::Placement;
pub use select::*;
pub use settings::*;
pub use state::{close, is_open, open, toggle};
pub use status::*;
use t3_core::intent::ModalChanged;
use t3_core::{App, Slot};
pub use toast::*;
pub use toggles::*;

pub fn register(app: &mut App) {
    look::apply(app);
    app.insert_per_window::<state::Ui>();
    app.on::<ModalChanged>(|app, _, _| state::close_all(app));
    app.fill(Slot::Overlay("ui"), look::overlay);
}

/// A colour from `0xRRGGBB`, for data that carries its own (brand marks, labels, file types).
pub fn rgb(hex: u32) -> Color {
    Color::srgb_u8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
