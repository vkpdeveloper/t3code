//! The changed files as a tree beside the diff.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{Cursor, El, GrowthSpec, ScrollSpec, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_ui::{font, icon};

use crate::load;
use crate::look::status_mark;
use crate::model::Diffs;
use crate::paths;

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

/// `files` are in the diff's order, which keeps each folder's files together.
fn build(files: &[&str], closed: &HashSet<String>) -> Vec<Node> {
    let mut nodes = Vec::new();
    let files: Vec<(usize, &str)> = files.iter().copied().enumerate().collect();
    descend(&files, 0, 0, closed, &mut nodes);
    nodes
}

/// `files` share the first `from` bytes of their paths.
fn descend(
    files: &[(usize, &str)],
    from: usize,
    depth: usize,
    closed: &HashSet<String>,
    nodes: &mut Vec<Node>,
) {
    let folder = |path: &str, from: usize| path[from..].find('/').map(|at| from + at + 1);
    let mut rest = files;
    while let Some(&(file, path)) = rest.first() {
        let Some(mut end) = folder(path, from) else {
            let (label, path) = (path[from..].to_owned(), path.to_owned());
            nodes.push(Node { depth, label, path, file, open: None });
            rest = &rest[1..];
            continue;
        };
        let inside = |end: usize| {
            rest.iter().take_while(|(_, other)| other.starts_with(&path[..end])).count()
        };
        let count = inside(end);
        while let Some(next) = folder(path, end).filter(|&next| inside(next) == count) {
            end = next;
        }
        let name = path[..end - 1].to_owned();
        let open = !closed.contains(&name);
        let label = path[from..end - 1].to_owned();
        nodes.push(Node { depth, label, path: name, file, open: Some(open) });
        let (group, after) = rest.split_at(count);
        if open {
            descend(group, end, depth + 1, closed, nodes);
        }
        rest = after;
    }
}

pub fn view(app: &App, thread: &ThreadRef) -> El {
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return col() };
    let files: Vec<&str> =
        (0..panel.shown.len()).filter_map(|file| Some(&*panel.entry(file)?.path)).collect();
    let nodes: Rc<[Node]> = build(&files, &panel.closed).into();
    let current = panel.diff.visible_file();
    let (keys, thread) = (nodes.clone(), thread.clone());
    let rows = col().key("diff-tree-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        nodes.len(),
        ROW,
        move |_: &App, at| format!("{}#{}", keys[at].path, keys[at].file).into(),
        move |app: &App, at| node(app, &thread, &nodes[at], current),
    );
    col()
        .key("diff-tree")
        .role("tree")
        .label(t3_prefs::t(app, "Changed files", &[]))
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(6.0)
        .py(6.0)
        .scroll(ScrollSpec::default())
        .child(rows)
}

fn node(app: &App, thread: &ThreadRef, node: &Node, current: usize) -> El {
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
    let (owner, path) = (thread.clone(), node.path.clone());
    if let Some(open) = node.open {
        return base
            .hover_fill(c.row_hover)
            .expanded(open)
            .child(t3_ui::disclosure_chevron(app, open, 14.0))
            .child(t3_ui::folder_icon(app, 16.0))
            .child(name(&node.label).color(c.text_muted))
            .on_press(move |app: &mut App, _: &mut Tx| {
                let closed = &mut app.get_mut::<Diffs>().panel_mut(&owner).closed;
                if !closed.remove(&path) {
                    closed.insert(path.clone());
                }
            });
    }
    let panel = app.get::<Diffs>().panel(thread);
    let Some((panel, entry)) = panel.and_then(|it| Some((it, it.entry(node.file)?))) else {
        return base;
    };
    let (letter, hue) = status_mark(app, entry.status);
    let viewed = panel.is_viewed(entry);
    let selected = node.file == current;
    let base = if selected { base.fill(c.row_selected) } else { base.hover_fill(c.row_hover) };
    let ink = match (selected, viewed) {
        (true, _) => c.text_strong,
        (_, true) => c.text_faint,
        _ => c.text_prose,
    };
    let mark = if viewed {
        icon(t3_ui::Icon::Check, 12.0).color(c.text_faint)
    } else {
        text(letter).font(font::TINY_MEDIUM).color(hue)
    };
    base.child(row().w(14.0))
        .child(t3_ui::file_icon(paths::file_name(&node.path), 16.0))
        .child(name(&node.label).color(ink))
        .child(row().grow(1.0))
        .child(mark)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Diffs>().panel_mut(&owner).reveal = Some(path.clone());
            load::reveal(app, tx, &owner);
        })
}

fn name(label: &str) -> El {
    text(label.to_owned()).font(font::ROW).truncate().min_w(0.0).shrink()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_with_one_folder_inside_share_a_row() {
        let files = ["apps/web/src/a.ts", "apps/web/src/ui/b.ts", "apps/web/test.ts", "readme.md"];
        let rows = |closed: &[&str]| -> Vec<(usize, String)> {
            let closed = closed.iter().map(|path| (*path).to_owned()).collect();
            build(&files, &closed).into_iter().map(|node| (node.depth, node.label)).collect()
        };
        let named = |list: &[(usize, &str)]| -> Vec<(usize, String)> {
            list.iter().map(|(depth, label)| (*depth, (*label).to_owned())).collect()
        };
        let open = [
            (0, "apps/web"),
            (1, "src"),
            (2, "a.ts"),
            (2, "ui"),
            (3, "b.ts"),
            (1, "test.ts"),
            (0, "readme.md"),
        ];
        assert_eq!(rows(&[]), named(&open));
        assert_eq!(
            rows(&["apps/web/src"]),
            named(&[(0, "apps/web"), (1, "src"), (1, "test.ts"), (0, "readme.md")])
        );
    }
}
