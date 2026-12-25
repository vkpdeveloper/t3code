//! The changed files as a tree beside the diff.

use rune::{El, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use crate::load;
use crate::state::{Key, Review, find, find_mut};

const TREE: &str = "pr-tree";

pub fn view(app: &App, key: &Key, review: &Review) -> El {
    let c = &app.colors;
    let nodes = &review.code.outline;
    let all_folded = nodes.iter().all(|node| node.open != Some(true));
    let has_folders = nodes.iter().any(|node| node.open.is_some());
    let toggle = has_folders.then(|| {
        let key = key.clone();
        let (glyph, label) = if all_folded {
            (Icon::ChevronsUpDown, "Expand all folders")
        } else {
            (Icon::ChevronsDownUp, "Collapse all folders")
        };
        Button::icon(glyph, t(app, label, &[]))
            .key("pr-tree-fold")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| {
                let Some(review) = find_mut(app, &key) else { return };
                review.code.fold_folders(!all_folded);
                if let Some(first) = review.code.outline.first() {
                    t3_diff::spring_under(tx, t3_diff::line_key(TREE, first));
                }
            })
            .build(app)
    });
    let head = row()
        .w_full()
        .h(36.0)
        .pl(16.0)
        .pr(8.0)
        .gap(6.0)
        .items_center()
        .child(text(t(app, "Files", &[])).font(font::SMALL_MEDIUM).color(c.text))
        .child(text(review.code.files.len().to_string()).font(font::SMALL).color(c.text_faint))
        .child(row().grow(1.0))
        .children(toggle);
    let (owner, pressed) = (key.clone(), key.clone());
    let tree = t3_diff::outline_tree(
        app,
        TREE,
        nodes,
        review.code.state.visible_file(),
        move |app, at| {
            let review = find(app, &owner)?;
            let file = review.code.files.get(at)?;
            Some((file.diff.status, review.viewed.is_viewed(file.path())))
        },
        move |app, tx, node| {
            let Some(review) = find_mut(app, &pressed) else { return };
            if node.open.is_some() {
                review.code.fold_folder(&node.path);
            } else {
                review.code.wanted = Some(node.path.clone());
                load::reveal_wanted(app, tx, &pressed);
            }
        },
    );
    col()
        .key("pr-tree-panel")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(head)
        .child(col().w_full().grow(1.0).min_h(0.0).child(tree))
        .children(more(app, key, review))
}

fn more(app: &App, key: &Key, review: &Review) -> Option<El> {
    let pages = review.shown_pages().filter(|pages| pages.next_cursor().is_some())?;
    let failed = pages.error.is_some();
    let label = match (failed, pages.loading) {
        (true, _) => "Retry",
        (_, true) => "Loading more files...",
        _ => "Load more files",
    };
    let key = key.clone();
    let button = Button::new(t(app, label, &[]))
        .key("pr-tree-more")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .fill_width()
        .disabled(pages.loading)
        .on_press(move |app, _| load::retry(app, &key));
    Some(row().w_full().padding(8.0).child(button.build(app)))
}
