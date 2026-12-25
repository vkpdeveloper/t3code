//! The list of workflow files, and one of them in an editor.

use rune::{Cx, El, Key, KeyEvent, TextStyle, Tx, col, el, row, text};
use rune_kit::CodeEditor;
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, card, font, icon, input, motion};

use crate::common::{environment_label, is_connected, scroller};
use crate::definitions::{self, Definitions, Draft, File, Folder, Problem};
use crate::workflows::change;

const CODE: TextStyle = TextStyle::new(12.0, 400.0).lh(18.0).mono();
const BODY: &str = "workflow-file-body";

/// The open file's state and what can be done with it, for the page's header.
pub fn actions(app: &App, open: &Definitions) -> Option<El> {
    let draft = open.open.as_ref()?;
    let c = &app.colors;
    let online = is_connected(app, &open.environment);
    let on_disk = open.file();
    let clean = draft.problems.is_empty()
        && draft.failure.is_none()
        && on_disk.is_none_or(|file| file.problems.is_empty());
    let status = match () {
        () if !online => Some("Not connected"),
        () if draft.saving.is_some() => Some("Checking…"),
        () if draft.is_dirty() => Some("Unsaved changes"),
        () if draft.saved && clean => Some("Saved and running"),
        () => None,
    };
    let status = status
        .map(|status| text(t(app, status, &[])).key(status).font(font::SMALL).color(c.text_muted));
    let busy = draft.saving.is_some() || draft.deleting || !online;
    let single = open.folder.as_ref().is_some_and(|folder| folder.single);
    let remove = (!single && on_disk.is_some()).then(|| {
        Button::new(t_in(app, "verb, delete the workflow file", "Delete", &[]))
            .key("delete-file")
            .ghost()
            .size(ButtonSize::Sm)
            .disabled(busy)
            .on_press(definitions::delete)
            .build(app)
    });
    let save = Button::new(t_in(app, "verb, save the workflow file", "Save", &[]))
        .key("save-file")
        .primary()
        .size(ButtonSize::Sm)
        .shortcut("mod+s")
        .disabled(busy || !draft.is_dirty())
        .on_press(definitions::save)
        .build(app);
    Some(row().gap(8.0).items_center().children(status).children(remove).child(save))
}

pub fn view(app: &App, cx: &mut Cx<App>, open: &Definitions) -> El {
    let c = &app.colors;
    let quiet = |line: String| {
        let line = text(line).font(font::ROW).color(c.text_muted).wrap();
        col().w_full().padding(24.0).child(line)
    };
    let Some(folder) = &open.folder else {
        return match &open.error {
            Some(error) => {
                let title = t(app, "Could not read the workflow files", &[]);
                t3_ui::error_state(app, &title, error, |app, _| definitions::read(app))
            }
            None => quiet(t(app, "Loading the workflow files…", &[])),
        };
    };
    let mut page = col().w_full().grow(1.0).min_h(0.0).children(between(app, open, folder));
    page = match &open.open {
        Some(draft) => page.child(editor(app, cx, draft, open.file())),
        None => page.child(list(app, open, folder)),
    };
    page
}

/// What is said above either: that the server is away, and what is wrong with the folder.
fn between(app: &App, open: &Definitions, folder: &Folder) -> Vec<El> {
    let mut parts = Vec::new();
    let online = is_connected(app, &open.environment);
    if !online {
        let name = environment_label(app, &open.environment);
        let line = t(
            app,
            "{name} is not connected. What you write here stays, and saves once it is back.",
            &[("name", name.into())],
        );
        parts.push(bar(app, "away", line, None));
    }
    if let Some(error) = open.error.as_ref().filter(|_| online) {
        let title = t(app, "Could not read the workflow files", &[]);
        let problem = Problem { message: error.clone(), line: None };
        parts.push(problems(app, "unread", title, &[problem]));
    }
    let here = open.open.as_ref().map(|draft| &draft.name);
    let refused = open.refusal.as_ref().filter(|refusal| refusal.at.as_ref() == here);
    if let Some(refused) = refused {
        let title = match refused.at {
            None => t(app, "Deleted, but what runs has not caught up yet.", &[]),
            Some(_) => t(app, "Not deleted. Nothing changed on the server.", &[]),
        };
        parts.push(problems(app, "refused", title, &refused.problems));
    } else if !folder.problems.is_empty() {
        let title = "These files do not fit together. What ran before keeps running.";
        parts.push(problems(app, "together", t(app, title, &[]), &folder.problems));
    }
    parts
}

fn bar(app: &App, key: &str, line: String, action: Option<Button>) -> El {
    let c = &app.colors;
    row()
        .key(key.to_owned())
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(
            col().grow(1.0).w(0.0).child(text(line).font(font::SMALL).color(c.text_muted).wrap()),
        )
        .children(action.map(|action| action.build(app)))
        .transition(motion::rise())
}

fn problems(app: &App, key: &str, title: String, problems: &[Problem]) -> El {
    let c = &app.colors;
    let line = |problem: &Problem| {
        let at = problem.line.map(|line| {
            let line = t(app, "Line {line}:", &[("line", line.into())]);
            text(line).font(font::MONO).color(c.text)
        });
        let message = text(problem.message.clone()).font(font::SMALL).color(c.text_muted).wrap();
        row()
            .w_full()
            .gap(6.0)
            .children(at)
            .child(col().grow(1.0).w(0.0).child(message.selectable(true)))
    };
    col()
        .key(format!("problems-{key}"))
        .w_full()
        .px(16.0)
        .py(8.0)
        .gap(4.0)
        .role("alert")
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(text(title).font(font::SMALL_MEDIUM).color(c.error).wrap())
        .children(problems.iter().map(line))
        .transition(motion::rise())
}

fn list(app: &App, open: &Definitions, folder: &Folder) -> El {
    let c = &app.colors;
    let about = t(
        app,
        "Every file in {directory} defines workflows. A change to one is picked up without a restart.",
        &[("directory", (&folder.directory).into())],
    );
    let about = text(about).font(font::SMALL).color(c.text_muted).wrap();
    let add = match &open.naming {
        _ if folder.single => None,
        None => Some(
            Button::new(t(app, "New file", &[]))
                .key("new-file")
                .lead(Icon::Plus)
                .size(ButtonSize::Sm)
                .on_press(|app, tx| {
                    if let Some(open) = &mut change(app).definitions {
                        open.naming = Some(rune::TextEdit::default());
                    }
                    tx.animated();
                })
                .build(app),
        ),
        Some(name) => {
            let field = input(name, t(app, "File name", &[]), FieldSize::Sm)
                .placeholder("release.ts")
                .on_edit(|app: &mut App| {
                    let open = change(app).definitions.as_mut().expect("the list is open");
                    open.naming.get_or_insert_default()
                })
                .on_submit(definitions::create)
                .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                    let cancel = event.key == Key::Escape;
                    if cancel && let Some(open) = &mut change(app).definitions {
                        open.naming = None;
                        tx.animated();
                    }
                    cancel
                })
                .autofocus()
                .build(&app.kit)
                .key("file-name");
            let create = Button::new(t_in(app, "verb, create the workflow file", "Create", &[]))
                .key("create-file")
                .size(ButtonSize::Sm)
                .disabled(name.text.trim().is_empty())
                .on_press(definitions::create)
                .build(app);
            let field = el().w(200.0).child(field.w_full());
            Some(row().key("naming").gap(6.0).items_center().child(field).child(create))
        }
    };
    let head = row()
        .w_full()
        .gap(16.0)
        .items_center()
        .child(col().grow(1.0).w(0.0).child(about))
        .children(add);
    let files = if folder.files.is_empty() {
        let line = "No workflows yet. Make the first file here, or ask an agent to write one in that folder.";
        let line = text(t(app, line, &[])).font(font::ROW).color(c.text_muted).wrap();
        card(app).key("no-files").padding(24.0).child(line)
    } else {
        let count = folder.files.len();
        let rows = folder.files.iter().enumerate();
        let rows = rows
            .map(|(index, file)| motion::list_item(file_row(app, file, index + 1 == count), index));
        card(app).key("files").clip_rounded(12.0).children(rows)
    };
    let content = col().w_full().max_w(768.0).gap(12.0).child(head).child(files);
    scroller("workflow-files").child(col().w_full().padding(24.0).items_center().child(content))
}

fn file_row(app: &App, file: &File, last: bool) -> El {
    let c = &app.colors;
    let names: Vec<_> =
        file.workflows.iter().map(|tag| tag.split('@').next().unwrap_or(tag)).collect();
    let names = match names.is_empty() {
        true => t(app, "Defines no workflows", &[]),
        false => names.join(", "),
    };
    let broken = (!file.problems.is_empty())
        .then(|| text(t(app, "Does not load", &[])).font(font::SMALL_MEDIUM).color(c.error));
    let name = file.name.clone();
    let about = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(&file.name).font(font::MONO).color(c.text).truncate())
        .child(text(names).font(font::SMALL).color(c.text_muted).truncate());
    row()
        .key(format!("file-{}", file.name))
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, if last { 0.0 } else { 1.0 }, 0.0], c.hairline)
        .hover_fill(c.row_hover)
        .role("button")
        .label(file.name.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| definitions::open(app, tx, name.clone()))
        .child(icon(Icon::FileCode2, 16.0).color(c.text_muted))
        .child(about)
        .children(broken)
}

fn editor(app: &App, cx: &mut Cx<App>, draft: &Draft, file: Option<&File>) -> El {
    let mut parts = Vec::new();
    if draft.stale.is_some() {
        let line = "The file changed on disk while you were editing. Saving replaces that change.";
        let load = Button::new(t(app, "Load the file and drop my changes", &[]))
            .key("load-file")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(draft.saving.is_some())
            .on_press(definitions::reload);
        parts.push(bar(app, "stale", t(app, line, &[]), Some(load)));
    }
    let on_disk = file.map(|file| file.problems.as_slice()).unwrap_or_default();
    if !draft.problems.is_empty() {
        let title = match draft.written {
            true => "Saved, but it does not run yet.",
            false => "Not saved. Nothing changed on the server.",
        };
        parts.push(problems(app, "draft", t(app, title, &[]), &draft.problems));
    } else if !on_disk.is_empty() {
        let title = "The file on disk does not load. The last version that did keeps running.";
        parts.push(problems(app, "disk", t(app, title, &[]), on_disk));
    }
    if let Some(failure) = &draft.failure {
        let failure = Problem { message: failure.clone(), line: None };
        parts.push(problems(app, "failure", t(app, "Could not save", &[]), &[failure]));
    }
    let mut code = CodeEditor::new(&draft.edit)
        .key(format!("workflow-file-{}", draft.name))
        .label(draft.name.clone())
        .language("typescript")
        .style(CODE)
        .line_numbers(true)
        .plain()
        .padding(12.0, 8.0)
        .scroll_bar(true)
        .highlight_active_line(false)
        .spellcheck(false)
        .on_edit_opt(|app: &mut App| {
            Some(&mut change(app).definitions.as_mut()?.open.as_mut()?.edit)
        })
        .on_change(definitions::edited)
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let save = event.is_command('s') && !event.mods.shift && !event.mods.alt;
            if save {
                definitions::save(app, tx);
            }
            save
        });
    if let Some([width, height]) = cx.layout_size(BODY) {
        code = code.width(Some(width)).height(height);
    }
    // The editor keeps the pane's height when notes come above it, and the pane scrolls. Measuring
    // what is left under them instead makes rune lay out twice in the frame they come in, which
    // its debug builds do not survive when another element leaves in that frame.
    let content = col().w_full().children(parts).child(code.build(&app.kit));
    let pane = scroller("workflow-file").child(content);
    el().key(BODY).w_full().grow(1.0).min_h(0.0).child(pane)
}
