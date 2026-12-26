//! The menu of the Dock icon.

use rune::{JumpItem, JumpList};
use t3_core::App;
use t3_prefs::{t, t_in};

use crate::overview::Overview;

pub const NEW_THREAD: &str = "t3code://new-thread";
const MOST: usize = 8;

/// Does nothing when the menu says that already.
pub fn show(app: &App, overview: &Overview) {
    rune::set_jump_list(menu(app, overview));
}

fn menu(app: &App, overview: &Overview) -> JumpList {
    let menu = JumpList::new().task(JumpItem::new(t(app, "New thread", &[]), NEW_THREAD));
    if overview.waiting.is_empty() {
        return menu;
    }
    let item = |row: &crate::overview::Row| {
        let link = format!("t3code://threads/{}/{}", row.thread.environment, row.thread.thread);
        JumpItem::new(row.title.clone(), link)
    };
    let title = t_in(app, "thread status, waiting on the user", "Needs you", &[]);
    menu.category(title, overview.waiting.iter().take(MOST).map(item).collect::<Vec<_>>())
}
