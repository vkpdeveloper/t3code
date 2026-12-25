//! The changed files as a tree, for the side of a diff.

use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use rune::{El, GrowthSpec, ScrollSpec, Tx, col, row, text};
use rune_kit::diff::FileStatus;
use t3_core::App;
use t3_ui::{Icon, font, icon, motion};

use crate::head::spring_under;
use crate::look::status_mark;

const ROW: f32 = 28.0;
const INDENT: f32 = 14.0;

#[derive(Debug, PartialEq)]
pub struct Node {
    depth: usize,
    /// A folder's label holds every folder inside it that has nothing else beside it.
    label: String,
    pub path: String,
    /// The first file, which also tells apart two folders of one name.
    file: usize,
    /// Whether a folder is open; `None` for a file.
    pub open: Option<bool>,
}

/// The rows of a tree. Make it again when the files or the closed folders change: laying out
/// thousands of paths is too slow for a view.
pub type Outline = Rc<[Node]>;

pub fn outline<'a>(files: impl Iterator<Item = &'a str>, closed: &HashSet<String>) -> Outline {
    let mut nodes = Vec::new();
    descend(files.enumerate().collect(), 0, 0, closed, &mut nodes);
    nodes.into()
}

/// `files` share the first `from` bytes of their paths.
fn descend(
    mut files: VecDeque<(usize, &str)>,
    from: usize,
    depth: usize,
    closed: &HashSet<String>,
    nodes: &mut Vec<Node>,
) {
    let folder = |path: &str, from: usize| path[from..].find('/').map(|at| from + at + 1);
    while let Some(&(file, path)) = files.front() {
        let Some(mut end) = folder(path, from) else {
            files.pop_front();
            let (label, path) = (path[from..].to_owned(), path.to_owned());
            nodes.push(Node { depth, label, path, file, open: None });
            continue;
        };
        // A diff can put tests last, so a folder's files are not always together.
        let (group, rest): (VecDeque<_>, VecDeque<_>) =
            files.into_iter().partition(|(_, other)| other.starts_with(&path[..end]));
        files = rest;
        while let Some(next) = folder(path, end)
            .filter(|&next| group.iter().all(|(_, other)| other.starts_with(&path[..next])))
        {
            end = next;
        }
        let name = path[..end - 1].to_owned();
        let open = !closed.contains(&name);
        let label = path[from..end - 1].to_owned();
        nodes.push(Node { depth, label, path: name, file, open: Some(open) });
        if open {
            descend(group, end, depth + 1, closed, nodes);
        }
    }
}

/// Every folder the tree of `files` shows.
pub fn folders<'a>(files: impl Iterator<Item = &'a str>) -> HashSet<String> {
    let nodes = outline(files, &HashSet::new());
    let folders = nodes.iter().filter(|node| node.open.is_some());
    folders.map(|node| node.path.clone()).collect()
}

/// Draws the tree. `current` is the file being read, `file` says how one changed and whether it
/// was viewed, and `press` opens a file or folds a folder.
pub fn tree(
    app: &App,
    name: &'static str,
    nodes: &Outline,
    current: usize,
    file: impl Fn(&App, usize) -> Option<(FileStatus, bool)> + 'static,
    press: impl Fn(&mut App, &mut Tx, &Node) + 'static,
) -> El {
    let (keys, nodes, press) = (nodes.clone(), nodes.clone(), Rc::new(press));
    let rows = col()
        .key(format!("{name}-rows"))
        .w_full()
        .growth(GrowthSpec { spring: motion::LAYOUT, ..GrowthSpec::default() })
        .virtual_rows(
            nodes.len(),
            ROW,
            move |_: &App, at| format!("{}#{}", keys[at].path, keys[at].file).into(),
            move |app: &App, at| {
                let (all, press) = (nodes.clone(), press.clone());
                let node = &nodes[at];
                let shown = if node.open.is_none() { file(app, node.file) } else { None };
                let selected = shown.is_some() && node.file == current;
                line(app, name, node, shown, selected).on_press(
                    move |app: &mut App, tx: &mut Tx| {
                        press(app, tx, &all[at]);
                        if all[at].open.is_some() {
                            spring_under(tx, line_key(name, &all[at]));
                        }
                    },
                )
            },
        );
    let scroller = col()
        .key(format!("{name}-scroll"))
        .role("tree")
        .label(t3_prefs::t(app, "Changed files", &[]))
        .w_full()
        .h_full()
        .min_h(0.0)
        .px(8.0)
        .pb(8.0)
        .scroll(ScrollSpec::default())
        .child(rows);
    app.kit.scroll_bar(scroller)
}

/// The key of a line in the tree called `name`.
pub fn line_key(name: &str, node: &Node) -> String {
    format!("{name}-{}", node.path)
}

fn line(
    app: &App,
    name: &str,
    node: &Node,
    file: Option<(FileStatus, bool)>,
    selected: bool,
) -> El {
    let c = &app.colors;
    let base = row()
        .key(line_key(name, node))
        .w_full()
        .h(ROW)
        .pl(8.0 + node.depth as f32 * INDENT)
        .pr(8.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .role("treeitem")
        .level(node.depth as u32 + 1);
    let label = |ink| {
        text(node.label.clone()).font(font::ROW).color(ink).truncate().min_w(0.0).shrink().grow(1.0)
    };
    if let Some(open) = node.open {
        return base
            .hover_fill(c.hover())
            .expanded(open)
            .child(t3_ui::disclosure_chevron(app, open, 14.0))
            .child(t3_ui::folder_icon(app, 16.0))
            .child(label(c.text_muted));
    }
    let base = if selected {
        base.child(motion::selection(app, name, 8.0))
    } else {
        base.hover_fill(c.hover())
    };
    let (status, viewed) = file.unwrap_or((FileStatus::Modified, false));
    let (letter, hue) = status_mark(app, status);
    let ink = match (selected, viewed) {
        (true, _) => c.text,
        (_, true) => c.text_faint,
        _ => c.text_prose,
    };
    let mark = if viewed {
        icon(Icon::Check, 14.0).color(c.text_faint).key("viewed").transition(motion::pop())
    } else {
        text(letter).font(font::TINY_MEDIUM).color(hue).key("status")
    };
    base.a11y_selected(selected)
        .child(row().key("indent").w(14.0))
        .child(t3_ui::file_icon(&node.label, 16.0).key("icon"))
        .child(label(ink).key("label"))
        .child(row().key("status").w(14.0).center().child(mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(files: &[&str], closed: &[&str]) -> Vec<(usize, String, usize)> {
        let closed = closed.iter().map(|path| (*path).to_owned()).collect();
        let nodes = outline(files.iter().copied(), &closed);
        nodes.iter().map(|node| (node.depth, node.label.clone(), node.file)).collect()
    }

    fn named(list: &[(usize, &str, usize)]) -> Vec<(usize, String, usize)> {
        list.iter().map(|(depth, label, file)| (*depth, (*label).to_owned(), *file)).collect()
    }

    #[test]
    fn folders_with_one_folder_inside_share_a_row() {
        let files = ["apps/web/src/a.ts", "apps/web/src/ui/b.ts", "apps/web/test.ts", "readme.md"];
        let open = [
            (0, "apps/web", 0),
            (1, "src", 0),
            (2, "a.ts", 0),
            (2, "ui", 1),
            (3, "b.ts", 1),
            (1, "test.ts", 2),
            (0, "readme.md", 3),
        ];
        assert_eq!(rows(&files, &[]), named(&open));
        let closed = [(0, "apps/web", 0), (1, "src", 0), (1, "test.ts", 2), (0, "readme.md", 3)];
        assert_eq!(rows(&files, &["apps/web/src"]), named(&closed));
    }

    #[test]
    fn a_folder_shows_once_with_its_tests_after_its_files() {
        let files = ["web/src/a.ts", "web/src/ui/b.ts", "readme.md", "web/src/a.test.ts"];
        let shown = [
            (0, "web/src", 0),
            (1, "a.ts", 0),
            (1, "ui", 1),
            (2, "b.ts", 1),
            (1, "a.test.ts", 3),
            (0, "readme.md", 2),
        ];
        assert_eq!(rows(&files, &[]), named(&shown));
        let all = folders(files.iter().copied());
        assert_eq!(all, ["web/src", "web/src/ui"].map(str::to_owned).into());
    }
}
