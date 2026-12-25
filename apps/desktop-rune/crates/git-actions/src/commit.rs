//! The commit dialog: which files go in, and the message.

use std::collections::HashSet;
use std::sync::Arc;

use rune::{El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, RpcError, StreamEvent, Subscription};
use t3_prefs::{t, t_in, tr};
use t3_store::Store;
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, Toggle, Tone, close, font, open};

use crate::logic::Step;
use crate::repos::{Checkout, Git, Target, ticket};
use crate::run::{Request, request};
use crate::status::{ChangedFile, Status};
use crate::words;

const KEY: &str = "git-commit";
const ROW: f32 = 26.0;

pub(crate) struct Commit {
    target: Target,
    folder: String,
    /// With every file, which the header's own status leaves out.
    status: Option<Arc<Status>>,
    error: Option<String>,
    stream: Option<Subscription>,
    ticket: u64,
    /// The branch the choice of files was made on.
    branch: Option<String>,
    excluded: HashSet<String>,
    editing: bool,
}

impl Commit {
    pub(crate) fn new(target: Target, folder: String) -> Self {
        Self {
            target,
            folder,
            status: None,
            error: None,
            stream: None,
            ticket: 0,
            branch: None,
            excluded: HashSet::new(),
            editing: false,
        }
    }

    pub(crate) fn news(&mut self, status: Status) {
        if self.branch != status.local.ref_name {
            self.branch.clone_from(&status.local.ref_name);
            self.excluded.clear();
        }
        (self.status, self.error) = (Some(Arc::new(status)), None);
    }

    /// None until the whole list is here.
    fn files(&self) -> Option<&[ChangedFile]> {
        let tree = &self.status.as_ref()?.local.working_tree;
        (!tree.files_omitted).then_some(&tree.files)
    }

    fn selected(&self) -> impl Iterator<Item = &ChangedFile> {
        self.files().unwrap_or_default().iter().filter(|file| !self.excluded.contains(&file.path))
    }

    fn toggle(&mut self, path: &str) {
        if !self.excluded.remove(path) {
            self.excluded.insert(path.to_owned());
        }
    }

    /// What pressing Commit sends. None while there is nothing to commit.
    fn request(&self, message: &str, new_branch: bool) -> Option<Request> {
        let total = self.files()?.len();
        let files: Vec<_> = self.selected().map(|file| file.path.clone()).collect();
        if files.is_empty() {
            return None;
        }
        let message = message.trim();
        Some(Request {
            message: (!message.is_empty()).then(|| message.to_owned()),
            new_branch,
            expected_branch: self.status.as_ref()?.local.ref_name.clone(),
            files: (files.len() < total).then_some(files),
            confirmed: false,
        })
    }
}

fn state(app: &mut App) -> Option<&mut Commit> {
    app.get_mut::<Git>().commit.as_mut()
}

/// Opens the dialog. What was chosen or typed for a commit that failed is still there.
pub(crate) fn show(app: &mut App, tx: &mut Tx, target: Target) {
    let store = app.get::<Store>();
    let environment = &target.thread.environment;
    let project = store
        .thread(&target.thread)
        .and_then(|thread| store.project(environment, &thread.project_id));
    let folder = project.map(|project| project.title.clone()).unwrap_or_default();
    let git = app.get_mut::<Git>();
    let same = git.commit.take().filter(|commit| commit.target.checkout == target.checkout);
    let commit = same.unwrap_or_else(|| {
        git.message = TextEdit::default();
        Commit::new(target.clone(), String::new())
    });
    git.commit = Some(Commit { target, folder, editing: false, ..commit });
    follow(app);
    open(app, tx, KEY);
}

fn follow(app: &mut App) {
    let Some(commit) = state(app) else { return };
    let mine = ticket();
    (commit.ticket, commit.error) = (mine, None);
    let at = commit.target.checkout.clone();
    let payload = json!({ "cwd": at.cwd, "omitWorkingTreeFiles": false });
    let on = move |app: &mut App, _: &mut Tx, event| {
        let failed = match &event {
            StreamEvent::End(Err(error)) => Some(words::error(app, error)),
            _ => None,
        };
        let Some(commit) = state(app).filter(|commit| commit.ticket == mine) else { return };
        match event {
            StreamEvent::Values(events) => {
                for event in events {
                    if let Some(status) = Status::after(commit.status.as_deref(), event) {
                        commit.news(status);
                    }
                }
            }
            StreamEvent::End(_) => commit.error = failed,
        }
    };
    let stream = app.subscribe(&at.environment, "subscribeVcsStatus", payload, on);
    let Some(commit) = state(app) else { return };
    if stream.is_none() && commit.status.is_none() {
        commit.error = Some(RpcError::Disconnected("not connected".into()).to_string());
    }
    commit.stream = stream;
}

fn cancel(app: &mut App, tx: &mut Tx) {
    close(app, tx, KEY);
    app.get_mut::<Git>().message = TextEdit::default();
    if let Some(commit) = state(app) {
        commit.stream = None;
        commit.excluded.clear();
    }
}

fn submit(app: &mut App, tx: &mut Tx, new_branch: bool) {
    let Git { commit: Some(commit), message, .. } = app.get_mut::<Git>() else { return };
    let Some(sent) = commit.request(&message.text, new_branch) else { return };
    let target = commit.target.clone();
    (commit.stream, *message) = (None, TextEdit::default());
    close(app, tx, KEY);
    request(app, tx, target, Step::Commit, sent);
}

/// The commit was made, so the choice of files is used up.
pub(crate) fn committed(app: &mut App, checkout: &Checkout) {
    if let Some(commit) = state(app).filter(|commit| commit.target.checkout == *checkout) {
        commit.excluded.clear();
    }
}

/// Puts a failed commit's message back for another try, unless a new one was started.
pub(crate) fn restore(app: &mut App, target: &Target, sent: &Request, branch: Option<String>) {
    let Git { commit: Some(commit), message, .. } = app.get_mut::<Git>() else { return };
    if commit.target.checkout != target.checkout {
        return;
    }
    if let Some(sent) = sent.message.as_ref().filter(|_| message.text.is_empty()) {
        *message = TextEdit::new(sent);
    }
    // The files were chosen for this commit, so a branch made for it does not clear them.
    commit.branch = branch.or(commit.branch.take());
}

pub(crate) fn draw(app: &App) {
    let Git { commit: Some(commit), message, .. } = app.get::<Git>() else { return };
    let dialog = Dialog::new(KEY, t!(app, "Commit changes"))
        .description(t!(
            app,
            "Review and confirm your commit. Leave the message blank to auto-generate one."
        ))
        .on_close(cancel);
    dialog.build(app, |dialog| {
        let nothing = commit.selected().next().is_none();
        let message = t3_ui::text_area(message, t!(app, "Commit message (optional)"), 3, 8)
            .placeholder(t!(app, "Leave empty to auto-generate"))
            .on_edit(|app: &mut App| &mut app.get_mut::<Git>().message)
            .build(&app.kit);
        dialog
            .child(summary(app, commit))
            .child(t3_ui::labelled(app, t!(app, "Commit message (optional)"), message, None))
            .action(Button::new(t!(app, "Cancel")).key("git-commit-cancel").on_press(cancel))
            .action(
                Button::new(t!(app, "Commit on new branch"))
                    .key("git-commit-new-branch")
                    .disabled(nothing)
                    .on_press(|app, tx| submit(app, tx, true)),
            )
            .action(
                Button::new(t_in(app, "verb", "Commit", &[]))
                    .key("git-commit-go")
                    .primary()
                    .disabled(nothing)
                    .on_press(|app, tx| submit(app, tx, false)),
            )
    });
}

fn summary(app: &App, commit: &Commit) -> El {
    let c = &app.colors;
    let fact = |label: String, value: El| {
        let label = text(label).font(font::ROW).color(c.text_muted);
        row().w_full().gap(12.0).child(label.w(64.0)).child(value)
    };
    let local = commit.status.as_ref().map(|status| &status.local);
    let branch = local.map(|it| it.ref_name.clone().unwrap_or(t!(app, "(detached HEAD)")));
    let on_default = local
        .is_some_and(|it| it.is_default_ref)
        .then(|| text(t!(app, "Default branch")).font(font::ROW).color(c.attention));
    let branch = text(branch.unwrap_or_default()).font(font::ROW_MEDIUM).color(c.text).wrap();
    let branch =
        row().grow(1.0).w(0.0).gap(12.0).child(branch.grow(1.0).w(0.0)).children(on_default);
    let folder = text(&commit.folder).font(font::ROW_MEDIUM).color(c.text).truncate();
    t3_ui::card(app)
        .padding(12.0)
        .gap(6.0)
        .child(fact(
            t_in(app, "the folder Git actions run in", "Folder", &[]),
            folder.grow(1.0).w(0.0),
        ))
        .child(fact(t_in(app, "git branch", "Branch", &[]), branch))
        .child(files_header(app, commit))
        .child(files(app, commit))
}

fn files_header(app: &App, commit: &Commit) -> El {
    let c = &app.colors;
    let total = commit.files().unwrap_or_default().len();
    let selected = commit.selected().count();
    let everything = (commit.editing && total > 0).then(|| {
        Toggle::new("git-files-all", t!(app, "Include all files"), selected == total)
            .mixed(selected > 0 && selected < total)
            .hide_label()
            .on_change(|app, on, _| {
                let Some(commit) = state(app) else { return };
                let files = commit.files().unwrap_or_default();
                let paths = files.iter().map(|file| file.path.clone());
                commit.excluded = if on { HashSet::new() } else { paths.collect() };
            })
            .checkbox(app)
    });
    let count = (!commit.editing && selected < total).then(|| {
        let count =
            t!(app, "({selected} of {total})", selected = selected as i64, total = total as i64);
        text(count).font(font::ROW).color(c.text_muted)
    });
    let edit = (total > 0).then(|| {
        let label = if commit.editing {
            t_in(app, "button, finish editing the file list", "Done", &[])
        } else {
            t_in(app, "verb", "Edit", &[])
        };
        Button::new(label)
            .key("git-files-edit")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(|app, _| {
                if let Some(commit) = state(app) {
                    commit.editing = !commit.editing;
                }
            })
            .build(app)
    });
    row()
        .w_full()
        .h(28.0)
        .gap(8.0)
        .items_center()
        .children(everything)
        .child(text(t!(app, "Files")).font(font::ROW).color(c.text_muted))
        .children(count)
        .child(el().grow(1.0))
        .children(edit)
}

fn files(app: &App, commit: &Commit) -> El {
    let c = &app.colors;
    if let Some(error) = &commit.error {
        let retry = Button::new(t!(app, "Retry"))
            .key("git-files-retry")
            .size(ButtonSize::Xs)
            .on_press(|app, _| follow(app));
        return t3_ui::notice(app, Tone::Error, error, Some(retry));
    }
    let Some(files) = commit.files() else { return t3_ui::busy_mark(app, 14.0) };
    if files.is_empty() {
        let none = t_in(app, "no files", "none", &[]);
        return text(none).font(font::ROW_MEDIUM).color(c.text);
    }
    let list = col().key("git-files").w_full().growth(GrowthSpec::default()).virtual_rows(
        files.len(),
        ROW,
        |app: &App, index| match file_at(app, index) {
            Some((_, file)) => file.path.as_str().into(),
            None => "".into(),
        },
        |app: &App, index| match file_at(app, index) {
            Some((commit, file)) => file_row(app, commit, file),
            None => el(),
        },
    );
    let frame = col()
        .key("git-files-scroll")
        .w_full()
        .h((files.len() as f32 * ROW + 8.0).min(176.0))
        .py(4.0)
        .radius(8.0)
        .border(1.0, c.hairline)
        .scroll(ScrollSpec::default())
        .child(list);
    let (added, removed) = commit
        .selected()
        .fold((0, 0), |(added, removed), file| (added + file.insertions, removed + file.deletions));
    col()
        .w_full()
        .gap(8.0)
        .child(frame)
        .child(row().w_full().px(8.0).justify_end().child(counts(app, added, removed)))
}

fn file_at(app: &App, index: usize) -> Option<(&Commit, &ChangedFile)> {
    let commit = app.get::<Git>().commit.as_ref()?;
    Some((commit, commit.files()?.get(index)?))
}

fn counts(app: &App, added: u32, removed: u32) -> El {
    let c = &app.colors;
    let (tr, say) = (tr(app), |words: String, ink| text(words).font(font::MONO).color(ink));
    let (more, less) = (tr.count(added.into()), tr.count(removed.into()));
    row()
        .gap(6.0)
        .role("group")
        .label(t!(
            app,
            "{additions} additions, {deletions} deletions",
            additions = more.as_str(),
            deletions = less.as_str()
        ))
        .child(say(format!("+{more}"), c.added))
        .child(say(format!("-{less}"), c.removed))
}

fn file_row(app: &App, commit: &Commit, file: &ChangedFile) -> El {
    let c = &app.colors;
    let excluded = commit.excluded.contains(&file.path);
    let ink = if excluded { c.text_faint } else { c.text };
    let path = text(&file.path).font(font::MONO).color(ink).truncate_head();
    let end = if excluded {
        text(t!(app, "Excluded")).font(font::SMALL).color(c.text_faint)
    } else {
        counts(app, file.insertions, file.deletions)
    };
    let line = row().key(file.path.clone()).w_full().h(ROW).px(8.0).gap(10.0).items_center();
    let words = [path.grow(1.0).w(0.0).help_when_truncated(&file.path), end];
    if !commit.editing {
        return line.children(words);
    }
    let label = t!(app, "Include {path}", path = file.path.as_str());
    let toggle = {
        let path = file.path.clone();
        move |app: &mut App| {
            if let Some(commit) = state(app) {
                commit.toggle(&path);
            }
        }
    };
    let press = toggle.clone();
    let mark = Toggle::new(format!("include-{}", file.path), label, !excluded)
        .hide_label()
        .on_change(move |app, _, _| toggle(app))
        .checkbox(app);
    line.radius(6.0)
        .hover_fill(c.row_hover)
        .on_press(move |app: &mut App, _: &mut Tx| press(app))
        .child(mark)
        .children(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_core::ThreadRef;

    fn commit() -> Commit {
        let checkout = Checkout { environment: "local".into(), cwd: "/x".into() };
        let thread = ThreadRef { environment: "local".into(), thread: "one".into() };
        let mut commit = Commit::new(Target { checkout, thread }, "x".into());
        commit.news(on("topic"));
        commit
    }

    fn on(branch: &str) -> Status {
        let mut status = Status::default();
        status.local.ref_name = Some(branch.into());
        status.local.working_tree.files = ["a.rs", "b.rs"]
            .map(|path| ChangedFile { path: path.into(), insertions: 1, deletions: 0 })
            .into();
        status
    }

    #[test]
    fn only_a_partial_choice_names_its_files() {
        let mut commit = commit();
        let all = commit.request("", false).unwrap();
        assert_eq!((all.files, all.message), (None, None));
        assert_eq!(all.expected_branch.as_deref(), Some("topic"));

        commit.toggle("a.rs");
        let some = commit.request("  fix it \n", true).unwrap();
        assert_eq!(some.files, Some(vec!["b.rs".to_owned()]));
        assert_eq!(some.message.as_deref(), Some("fix it"));
        assert!(some.new_branch);

        commit.toggle("b.rs");
        assert!(commit.request("", false).is_none());
    }

    #[test]
    fn a_choice_of_files_belongs_to_its_branch() {
        let mut commit = commit();
        commit.toggle("a.rs");
        commit.news(on("topic"));
        assert_eq!(commit.excluded.len(), 1);
        commit.news(on("other"));
        assert!(commit.excluded.is_empty());
    }
}
