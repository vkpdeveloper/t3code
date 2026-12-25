//! The changed files as a tree beside the diff.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{Cursor, El, GrowthSpec, ScrollSpec, Tx, col, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon};

use crate::load;
use crate::state::{Key, Review, find, find_mut};

const ROW: f32 = 28.0;

#[derive(Debug, PartialEq)]
struct Node {
    depth: usize,
    /// A folder's label holds every folder inside it that has nothing else beside it.
    label: String,
    path: String,
    /// The first file, which also tells apart two folders of one name.
    file: usize,
    /// Whether a folder is open; `None` for a file.
    open: Option<bool>,
}

fn build(files: &[&str], folded: &HashSet<String>) -> Vec<Node> {
    let mut nodes = Vec::new();
    let files: Vec<(usize, &str)> = files.iter().copied().enumerate().collect();
    descend(files, 0, 0, folded, &mut nodes);
    nodes
}

/// `files` share the first `from` bytes of their paths.
fn descend(
    mut files: Vec<(usize, &str)>,
    from: usize,
    depth: usize,
    folded: &HashSet<String>,
    nodes: &mut Vec<Node>,
) {
    let folder = |path: &str, from: usize| path[from..].find('/').map(|at| from + at + 1);
    while let Some(&(file, path)) = files.first() {
        let Some(mut end) = folder(path, from) else {
            files.remove(0);
            let (label, path) = (path[from..].to_owned(), path.to_owned());
            nodes.push(Node { depth, label, path, file, open: None });
            continue;
        };
        // Tests come last in the diff, so a folder's files are not always together.
        let (group, rest): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|(_, other)| other.starts_with(&path[..end]));
        files = rest;
        while let Some(next) = folder(path, end)
            .filter(|&next| group.iter().all(|(_, other)| other.starts_with(&path[..next])))
        {
            end = next;
        }
        let name = path[..end - 1].to_owned();
        let open = !folded.contains(&name);
        let label = path[from..end - 1].to_owned();
        nodes.push(Node { depth, label, path: name, file, open: Some(open) });
        if open {
            descend(group, end, depth + 1, folded, nodes);
        }
    }
}

fn folders(files: &[&str]) -> HashSet<String> {
    let nodes = build(files, &HashSet::new());
    nodes.into_iter().filter(|node| node.open.is_some()).map(|node| node.path).collect()
}

pub fn view(app: &App, key: &Key, review: &Review) -> El {
    let c = &app.colors;
    let files: Vec<&str> = review.code.files.iter().map(|file| file.path()).collect();
    let nodes: Rc<[Node]> = build(&files, &review.code.tree_folded).into();
    let current = review.code.state.visible_file();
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
                let files: Vec<&str> = review.code.files.iter().map(|file| file.path()).collect();
                review.code.tree_folded = if all_folded { HashSet::new() } else { folders(&files) };
                tx.motion(motion::LAYOUT);
            })
            .build(app)
    });
    let head = row()
        .w_full()
        .h(36.0)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .child(text(t(app, "Files", &[])).font(font::SMALL_MEDIUM).color(c.text))
        .child(text(files.len().to_string()).font(font::SMALL).color(c.text_faint))
        .child(row().grow(1.0))
        .children(toggle);
    let (names, owner) = (nodes.clone(), key.clone());
    let rows = col().key("pr-tree-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        nodes.len(),
        ROW,
        move |_: &App, at| format!("{}#{}", names[at].path, names[at].file).into(),
        move |app: &App, at| node(app, &owner, &nodes[at], current),
    );
    col()
        .key("pr-tree")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(head)
        .child(
            col()
                .key("pr-tree-scroll")
                .role("tree")
                .label(t(app, "Changed files", &[]))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(6.0)
                .pb(6.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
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
        .size(ButtonSize::Xs)
        .fill_width()
        .disabled(pages.loading)
        .on_press(move |app, _| load::retry(app, &key));
    Some(
        row()
            .w_full()
            .padding(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], app.colors.hairline)
            .child(button.build(app)),
    )
}

fn node(app: &App, key: &Key, node: &Node, current: usize) -> El {
    let c = &app.colors;
    let base = row()
        .key("node")
        .w_full()
        .h(ROW)
        .px(6.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .cursor(Cursor::Pointer)
        .role("treeitem")
        .child(row().w((node.depth as f32 * 12.0 - 6.0).max(0.0)));
    let (owner, path) = (key.clone(), node.path.clone());
    if let Some(open) = node.open {
        return base
            .hover_fill(c.row_hover)
            .expanded(open)
            .child(t3_ui::disclosure_chevron(app, open, 14.0))
            .child(t3_ui::folder_icon(app, 16.0))
            .child(name(&node.label).color(c.text_muted))
            .on_press(move |app: &mut App, _: &mut Tx| {
                let Some(review) = find_mut(app, &owner) else { return };
                let folded = &mut review.code.tree_folded;
                if !folded.remove(&path) {
                    folded.insert(path.clone());
                }
            });
    }
    let Some((review, file)) =
        find(app, key).and_then(|review| Some((review, review.code.files.get(node.file)?)))
    else {
        return base;
    };
    let (letter, hue) = t3_diff::status_mark(app, file.diff.status);
    let viewed = review.viewed.is_viewed(&node.path);
    let selected = node.file == current;
    let base = if selected { base.fill(c.row_selected) } else { base.hover_fill(c.row_hover) };
    let ink = match (selected, viewed) {
        (true, _) => c.text_strong,
        (_, true) => c.text_faint,
        _ => c.text_prose,
    };
    let mark = if viewed {
        icon(Icon::Check, 12.0).color(c.text_faint)
    } else {
        text(letter).font(font::TINY_MEDIUM).color(hue)
    };
    base.child(row().w(14.0))
        .child(t3_ui::file_icon(&node.label, 16.0))
        .child(name(&node.label).color(ink))
        .child(row().grow(1.0))
        .child(mark)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Some(review) = find_mut(app, &owner) {
                review.code.wanted = Some(path.clone());
            }
            load::reveal_wanted(app, tx, &owner);
        })
}

fn name(label: &str) -> El {
    text(label.to_owned()).font(font::ROW).truncate().min_w(0.0).shrink()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_shows_once_with_its_tests_after_its_files() {
        let files = ["web/src/a.ts", "web/src/ui/b.ts", "readme.md", "web/src/a.test.ts"];
        let nodes = build(&files, &HashSet::new());
        let rows: Vec<(usize, &str, usize)> =
            nodes.iter().map(|node| (node.depth, &*node.label, node.file)).collect();
        assert_eq!(
            rows,
            [
                (0, "web/src", 0),
                (1, "a.ts", 0),
                (1, "ui", 1),
                (2, "b.ts", 1),
                (1, "a.test.ts", 3),
                (0, "readme.md", 2)
            ]
        );
        assert_eq!(folders(&files), ["web/src", "web/src/ui"].map(str::to_owned).into());
    }
}
