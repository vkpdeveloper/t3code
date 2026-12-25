//! Proposed plans: read, copy, save and carry out.

use rune::{Cx, El, TextEdit, Tx, col, el, row, text};
use serde_json::json;
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_store::{Id, InteractionMode, Item, NewMessage, NewThread, ProposedPlan, Store, Workspace};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, MenuItem, Toast, Tone, badge, font,
    input, is_copied, labelled, menu, toast,
};

use crate::plan_text;
use crate::state::{self, cards};

const FOLDED_HEIGHT: f32 = 416.0;
const DIALOG: &str = "save-plan";

/// The plan being saved to the workspace.
pub(crate) struct Save {
    thread: ThreadRef,
    markdown: String,
    root: String,
    path: TextEdit,
    saving: bool,
}

pub(crate) fn card(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    item: &Item,
    plan: &ProposedPlan,
) -> El {
    let c = &app.colors;
    let key = format!("plan-{}", item.id);
    let title = plan_text::title(&plan.markdown).unwrap_or_else(|| t(app, "Proposed plan", &[]));
    let marks = t3_thread_find::marks(app, thread, &item.id);
    let in_title = marks.as_ref().map(|marks| marks.highlight(&title)).unwrap_or_default();
    let named = text(title.clone()).text_highlights(in_title);
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(badge(app, t(app, "Plan", &[]), Tone::Neutral))
        .child(named.font(font::BODY_MEDIUM).color(c.text_strong).truncate().shrink())
        .child(el().grow(1.0))
        .child(actions(app, thread, &key, plan));

    let long = plan_text::is_long(&plan.markdown);
    let folded = long && marks.is_none() && !state::is_open(app, &key, false);
    let full = plan_text::body(&plan.markdown);
    let shown = if folded { plan_text::preview(&full) } else { full };
    let (streaming, here) = (plan.streaming, Some(thread));
    let content = t3_markdown::searched(app, cx, &key, &shown, streaming, here, marks.as_ref());
    let content = col().key(format!("{key}-body")).w_full().child(content);
    let content =
        if folded { content.max_h(FOLDED_HEIGHT).clip_fade(0.0, 0.0, 0.0, 48.0) } else { content };

    let fold = long.then(|| {
        let label = if folded { t(app, "Expand plan", &[]) } else { t(app, "Collapse plan", &[]) };
        let toggled = key.clone();
        Button::new(label)
            .key(format!("{key}-fold"))
            .size(ButtonSize::Sm)
            .expanded(!folded)
            .on_press(move |app, tx| state::set_open(app, tx, &toggled, folded))
            .build(app)
    });
    let implement = can_implement(app, thread, plan).then(|| implement(app, thread, &key, plan));
    let foot = (fold.is_some() || implement.is_some()).then(|| {
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .children(fold)
            .child(el().grow(1.0))
            .children(implement)
    });
    t3_ui::card(app)
        .key(key)
        .role("group")
        .label(title)
        .padding(16.0)
        .gap(12.0)
        .child(head)
        .child(content)
        .children(foot)
}

/// The folder a plan can be saved in: the thread's worktree, or its project's folder.
fn workspace_root(app: &App, thread: &ThreadRef) -> Option<String> {
    let store = app.get::<Store>();
    let shell = store.thread(thread)?;
    shell.worktree_path.clone().or_else(|| {
        let project = store.project(&thread.environment, &shell.project_id)?;
        Some(project.workspace_root.clone()).filter(|root| !root.is_empty())
    })
}

fn actions(app: &App, thread: &ThreadRef, key: &str, plan: &ProposedPlan) -> El {
    let copy_key = format!("{key}-copy");
    let copied = is_copied(app, &copy_key);
    let label = t(app, "Plan actions", &[]);
    let trigger = Button::icon(Icon::Ellipsis, label)
        .key(format!("{key}-actions"))
        .ghost()
        .size(ButtonSize::Sm)
        .build(app);
    menu(app, &format!("{key}-menu"), trigger, |menu| {
        let (copy_text, file_text, save_text) =
            (plan.markdown.clone(), plan.markdown.clone(), plan.markdown.clone());
        let copy = if copied { t(app, "Copied!", &[]) } else { t(app, "Copy to clipboard", &[]) };
        let root = workspace_root(app, thread);
        let thread = thread.clone();
        menu.item(
            MenuItem::new(copy)
                .key("copy")
                .icon(if copied { Icon::Check } else { Icon::Copy })
                .keep_open()
                .on_select(move |app, tx| {
                    t3_ui::copy_marked(app, tx, &copy_key, plan_text::export(&copy_text));
                }),
        )
        .item(
            MenuItem::new(t(app, "Download as markdown", &[]))
                .icon(Icon::Download)
                .on_select(move |app, tx| download(app, tx, &file_text)),
        )
        .item(
            MenuItem::new(t(app, "Save to workspace", &[]))
                .icon(Icon::Folder)
                .disabled(root.is_none())
                .on_select(move |app, tx| ask_where(app, tx, &thread, &save_text)),
        )
    })
}

fn download(app: &mut App, tx: &mut Tx, markdown: &str) {
    let title = t(app, "Download as markdown", &[]);
    let contents = plan_text::export(markdown);
    t3_ui::choose_save_path(tx, &title, &plan_text::file_name(markdown), move |app, path, _| {
        let Some(handle) = app.handle.clone() else { return };
        let _ = rune::task::spawn("save-plan", move || {
            if let Err(error) = std::fs::write(&path, contents) {
                handle.update(move |app: &mut App, tx: &mut Tx| {
                    let title = t(app, "Could not save plan", &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                });
            }
        });
    });
}

fn ask_where(app: &mut App, tx: &mut Tx, thread: &ThreadRef, markdown: &str) {
    let Some(root) = workspace_root(app, thread) else {
        let title = t(app, "Workspace path is unavailable", &[]);
        let why = t(app, "This thread does not have a workspace path to save into.", &[]);
        return toast(app, tx, Toast::error(title).description(why));
    };
    cards(app).save = Some(Save {
        thread: thread.clone(),
        markdown: markdown.to_owned(),
        root,
        path: TextEdit::new(plan_text::file_name(markdown)),
        saving: false,
    });
    t3_ui::open(app, tx, DIALOG);
}

pub(crate) fn save_dialog(app: &App, _: &mut Cx<App>) -> El {
    let Some(save) = &app.get::<state::Cards>().save else { return el() };
    let about = t(
        app,
        "Enter a path relative to {workspaceRoot}.",
        &[("workspaceRoot", (&save.root).into())],
    );
    Dialog::new(DIALOG, t(app, "Save plan to workspace", &[]))
        .description(about)
        .locked(save.saving)
        .on_close(|app, _| cards(app).save = None)
        .build(app, |dialog| {
            let label = t(app, "Workspace path", &[]);
            let field = input(&save.path, label.clone(), FieldSize::Md)
                .disabled(save.saving)
                .autofocus()
                .on_edit(|app: &mut App| match &mut cards(app).save {
                    Some(save) => &mut save.path,
                    None => unreachable!("the field is drawn only while a plan is being saved"),
                })
                .build(&app.kit)
                .key("save-plan-path");
            let action = if save.saving { t(app, "Saving...", &[]) } else { t(app, "Save", &[]) };
            dialog.child(labelled(app, label, field, None)).cancel(t(app, "Cancel", &[])).action(
                Button::new(action)
                    .key("save-plan-confirm")
                    .primary()
                    .disabled(save.saving)
                    .on_press(write),
            )
        });
    el()
}

fn write(app: &mut App, tx: &mut Tx) {
    let Some(save) = &mut cards(app).save else { return };
    if save.saving {
        return;
    }
    let path = save.path.text.trim().to_owned();
    if path.is_empty() {
        let title = t(app, "Enter a workspace path", &[]);
        return toast(app, tx, Toast::warning(title));
    }
    let thread = save.thread.clone();
    let payload = json!({
        "cwd": save.root,
        "relativePath": path,
        "contents": plan_text::export(&save.markdown),
    });
    if !app.environments.contains_key(&thread.environment) {
        let title = t(app, "Could not save plan", &[]);
        return toast(app, tx, Toast::error(title).description("Not connected"));
    }
    if let Some(save) = &mut cards(app).save {
        save.saving = true;
    }
    tx.animated();
    app.call(&thread.environment, "projects.writeFile", payload, move |app, tx, result| {
        if let Some(save) = &mut cards(app).save {
            save.saving = false;
        }
        match result {
            Ok(saved) => {
                let path = saved["relativePath"].as_str().unwrap_or(&path).to_owned();
                t3_ui::close(app, tx, DIALOG);
                let title = t(app, "Plan saved to workspace", &[]);
                toast(app, tx, Toast::success(title).description(path));
            }
            Err(error) => {
                let title = t(app, "Could not save plan", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        }
    });
}

/// A finished plan nobody has acted on, in a thread that is free to start on it.
fn can_implement(app: &App, thread: &ThreadRef, plan: &ProposedPlan) -> bool {
    let store = app.get::<Store>();
    let waits = store.detail(thread).and_then(|detail| detail.plan(&plan.plan_id));
    let free = store.thread(thread).is_some_and(|shell| !shell.is_working());
    !plan.streaming && free && waits.is_some_and(|plan| &*plan.status == "active")
}

fn implement(app: &App, thread: &ThreadRef, key: &str, plan: &ProposedPlan) -> El {
    let busy_key = format!("{key}-implement");
    let busy = state::is_busy(app, &busy_key);
    let label = if busy { t(app, "Sending...", &[]) } else { t(app, "Implement", &[]) };
    let source = (thread.thread.clone(), plan.plan_id.clone());
    let here = {
        let (thread, key) = (thread.clone(), busy_key.clone());
        let (markdown, source) = (plan.markdown.clone(), source.clone());
        move |app: &mut App, tx: &mut Tx| implement_here(app, tx, &thread, &key, &markdown, &source)
    };
    let elsewhere = {
        let (thread, key, markdown) = (thread.clone(), busy_key.clone(), plan.markdown.clone());
        move |app: &mut App, tx: &mut Tx| implement_new(app, tx, &thread, &key, &markdown, &source)
    };
    let main = Button::new(label)
        .key(busy_key.clone())
        .primary()
        .size(ButtonSize::Sm)
        .disabled(busy)
        .on_press(here)
        .build(app);
    let trigger = Button::icon(Icon::ChevronDown, t(app, "Implementation actions", &[]))
        .key(format!("{busy_key}-more"))
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(busy)
        .build(app);
    let more = menu(app, &format!("{busy_key}-menu"), trigger, |menu| {
        menu.item(MenuItem::new(t(app, "Implement in a new thread", &[])).on_select(elsewhere))
    });
    row().gap(4.0).child(main).child(more)
}

fn message(markdown: &str, source: &(Id, Id)) -> NewMessage {
    NewMessage {
        source_plan: Some(source.clone()),
        ..NewMessage::text(plan_text::implement_prompt(markdown))
    }
}

fn implement_here(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    key: &str,
    markdown: &str,
    source: &(Id, Id),
) {
    if !state::begin(app, tx, key) {
        return;
    }
    let key = key.to_owned();
    t3_store::send_message(app, tx, thread, message(markdown, source), move |app, tx, result| {
        state::end(app, tx, &key);
        if let Err(error) = result {
            let title = t(app, "Could not send message", &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}

fn implement_new(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    key: &str,
    markdown: &str,
    source: &(Id, Id),
) {
    let Some(shell) = app.get::<Store>().thread(thread).cloned() else { return };
    if !state::begin(app, tx, key) {
        return;
    }
    let title = match plan_text::title(markdown) {
        Some(title) => t(app, "Implement {title}", &[("title", title.into())]),
        None => t(app, "Implement plan", &[]),
    };
    let workspace = match &shell.worktree_path {
        Some(path) => Workspace::ExistingWorktree {
            worktree_path: path.clone(),
            branch: shell.branch.clone(),
        },
        None => Workspace::Root { branch: shell.branch.clone() },
    };
    let new = NewThread {
        project: shell.project_id.clone(),
        title,
        model_selection: shell.model_selection.clone(),
        runtime_mode: shell.runtime_mode,
        interaction_mode: InteractionMode::Default,
        workspace,
        message: Some(message(markdown, source)),
        ..NewThread::default()
    };
    let key = key.to_owned();
    let created =
        t3_store::launch_thread(app, tx, &thread.environment, new, move |app, tx, result| {
            state::end(app, tx, &key);
            if let Err(error) = result {
                let title = t(app, "Could not start implementation thread", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        });
    app.emit(tx, Navigate(Route::Thread(created)));
}
