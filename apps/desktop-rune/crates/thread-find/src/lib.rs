//! Find in the open thread, and search across threads.
//!
//! The timeline draws matches and says where reading starts:
//!
//! ```ignore
//! // While these are there, a folded message shows in full.
//! let marks = t3_thread_find::marks(app, &thread, &item.id);
//! markdown.highlights(marks.map(|marks| marks.markdown(source, dialect)).unwrap_or_default());
//! // After scrolling:
//! t3_thread_find::set_viewport(app, &thread, first_visible_item);
//! ```
//!
//! Find moves by emitting `intent::RevealItem`. Other panels build the same bar over their own
//! text with [`find_bar`] and [`ranges`]. Lists of threads use [`search`].

mod bar;
mod find;
mod marks;
mod matcher;
pub mod search;

use t3_core::App;

pub use bar::{Count, FindBar, find_bar};
pub use find::{
    Near, Start, bar, close, forget_side, is_open, open, open_on, query, set_viewport, step,
};
pub use marks::{ACTIVE, Marks, marks};
pub use matcher::ranges;

pub fn register(app: &mut App) {
    find::register(app);
    search::register(app);
}
