//! The changed files beside the diff.

use rune::{El, Tx, col};
use t3_core::{App, ThreadRef};

use crate::load;
use crate::model::Diffs;
use crate::outline;

pub fn view(app: &App, thread: &ThreadRef) -> El {
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return col() };
    let (shown, pressed) = (thread.clone(), thread.clone());
    let file = move |app: &App, file: usize| {
        let panel = app.get::<Diffs>().panel(&shown)?;
        let entry = panel.entry(file)?;
        Some((entry.status, panel.is_viewed(entry)))
    };
    let press = move |app: &mut App, tx: &mut Tx, node: &outline::Node| {
        let panel = app.get_mut::<Diffs>().panel_mut(&pressed);
        if node.open.is_some() {
            panel.fold_folder(&node.path);
        } else {
            panel.reveal = Some(node.path.clone());
            load::reveal(app, tx, &pressed);
        }
    };
    let current = panel.diff.visible_file();
    let tree = outline::tree(app, "diff-tree", &panel.outline, current, file, press);
    col().w_full().h_full().min_h(0.0).pt(8.0).child(tree)
}
