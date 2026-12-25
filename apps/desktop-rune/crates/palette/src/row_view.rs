//! Drawing one row of the list.

use std::ops::Range;

use rune::{Color, El, Span, TextStyle, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Project, Store, Thread};
use t3_ui::{
    Button, ButtonSize, Icon, agent_icon, file_icon, font, host_icon, icon, keycaps, machine_icon,
};

use crate::item::{Item, Lead, Line, Pin, Row, Under};
use crate::keys::choose;
use crate::state::{palette, palette_mut};
use crate::{paths, search};

/// The most that words beside the title or the match take.
const ASIDE: f32 = 230.0;

pub fn row_at(app: &App, at: usize) -> El {
    let state = palette(app);
    let Some(found) = state.rows.get(at) else { return el() };
    let active = state.at == Some(at);
    let inner = match found {
        Row::Heading { label, .. } => heading(app, label),
        Row::File { path, count } => file(app, path, *count),
        Row::Item(item) => choice(app, at, active, !item.disabled, item_row(app, item, active)),
        Row::Line(line) => choice(app, at, active, true, line_row(app, line)),
    };
    row().w_full().h(found.height()).px(8.0).child(inner)
}

fn heading(app: &App, label: &str) -> El {
    let label = text(label).font(font::LABEL).color(app.colors.text_faint).truncate();
    row().w_full().h_full().px(8.0).pb(4.0).items_end().child(label)
}

/// The highlight goes to the pointer when it moves, not when the list moves under it.
fn choice(app: &App, at: usize, active: bool, enabled: bool, content: El) -> El {
    let content =
        content.grow(1.0).min_w(0.0).h_full().px(8.0).gap(10.0).items_center().key("content");
    let row = row()
        .w_full()
        .h_full()
        .radius(8.0)
        .role("option")
        .a11y_selected(active)
        .children(active.then(|| t3_ui::motion::selection(app, "palette", 8.0)))
        .child(content);
    if !enabled {
        return row;
    }
    row.on_pointer_move_local(move |app: &mut App, _, tx: &mut Tx| {
        let state = palette_mut(app);
        if state.at == Some(at) {
            tx.live_only();
        } else {
            (state.at, state.moved) = (Some(at), true);
        }
    })
    .on_press(move |app: &mut App, tx: &mut Tx| choose(app, tx, at))
}

fn item_row(app: &App, item: &Item, active: bool) -> El {
    let c = &app.colors;
    let quiet = |label: &str| text(label).font(font::SMALL).color(c.text_faint);
    let title = marked(&item.title, &item.marks, font::BODY, c.text, app)
        .spans(title_spans(app, item))
        .truncate()
        .shrink();
    let first =
        row().w_full().gap(8.0).items_center().child(title).children(
            item.note.as_deref().map(|note| quiet(note).truncate().max_w(ASIDE).shrink()),
        );
    let words =
        col().grow(1.0).min_w(0.0).shrink().gap(1.0).child(first).children(under(app, &item.under));
    let lead = row().size(16.0, 16.0).center().child(lead(app, &item.lead));
    let mut whole = row().child(lead).child(words);
    if item.disabled {
        whole = row().child(
            row().w_full().gap(10.0).items_center().opacity(0.64).children([whole
                .grow(1.0)
                .min_w(0.0)
                .shrink()
                .gap(10.0)
                .items_center()]),
        );
        whole = whole.children(item.button.as_ref().map(|button| {
            let run = button.run.clone();
            Button::new(button.label.clone())
                .key("setup")
                .size(ButtonSize::Compact)
                .on_press(move |app, tx| run(app, tx))
                .build(app)
        }));
        return whole;
    }
    let shown_pin = item.pin.as_ref().filter(|pin| pin.pinned || active);
    whole
        .children(shown_pin.map(|pin| pin_button(app, pin)))
        .children(item.trail.as_deref().map(quiet))
        .children(item.theme.as_deref().map(crate::themes::swatches))
        .children(item.command.and_then(|command| shortcut(app, command, active)))
        .children(item.more.then(|| icon(Icon::ChevronRight, 14.0).color(c.text_faint)))
}

fn shortcut(app: &App, command: &str, active: bool) -> Option<El> {
    let caps = t3_prefs::keys::keycaps(app, command);
    let rest = if active { 1.0 } else { 0.7 };
    (!caps.is_empty()).then(|| keycaps(app, &caps.join("+")).opacity(rest))
}

fn pin_button(app: &App, pin: &Pin) -> El {
    let (mark, label) =
        if pin.pinned { (Icon::PinOff, "Unpin project") } else { (Icon::Pin, "Pin project") };
    let run = pin.toggle.clone();
    Button::icon(mark, t(app, label, &[]))
        .key("pin")
        .size(ButtonSize::Compact)
        .ghost()
        .tooltip(t(app, label, &[]))
        .on_press(move |app, tx| run(app, tx))
        .build(app)
}

fn marked(words: &str, marks: &[Range<usize>], style: TextStyle, color: Color, app: &App) -> El {
    let ink = app.colors.text_strong;
    let spans: Vec<Span> =
        marks.iter().map(|mark| Span::new(mark.start, mark.end).bold().color(ink)).collect();
    text(words).font(style).color(color).spans(spans)
}

fn title_spans(app: &App, item: &Item) -> Vec<Span> {
    let ink = app.colors.text_strong;
    let parts = item.marks.iter().chain(&item.bold);
    parts.map(|part| Span::new(part.start, part.end).bold().color(ink)).collect()
}

fn machine_kind<'a>(app: &'a App, environment: &str) -> &'a str {
    let config = server::config(app, environment).and_then(|config| config.get("environment"));
    config.and_then(|it| it["platform"]["machine"].as_str()).unwrap_or("server")
}

fn lead(app: &App, lead: &Lead) -> El {
    let ink = app.colors.text_muted;
    match lead {
        Lead::Icon(mark) => icon(*mark, 16.0).color(ink),
        Lead::Host(kind) => host_icon(app, kind, 16.0),
        Lead::Machine(environment) => {
            machine_icon(app, machine_kind(app, environment), 16.0).color(ink)
        }
        Lead::Project(environment, id) => match app.get::<Store>().project(environment, id) {
            Some(project) => t3_images::project(app, environment, project, 16.0),
            None => icon(Icon::Folder, 16.0).color(ink),
        },
        Lead::File(path) => file_icon(path, 16.0),
    }
}

fn under(app: &App, under: &Under) -> Option<El> {
    let c = &app.colors;
    let quiet = |words: String| text(words).font(font::SMALL).color(c.text_faint);
    match under {
        Under::Nothing => None,
        Under::Note(note) => Some(quiet(note.clone()).truncate()),
        Under::Thread { thread, hint: Some(hint) } => {
            let label = quiet(format!("{}:", hint.label));
            let words = marked(&hint.text, &[], font::SMALL, c.text_muted, app);
            let found = row().gap(4.0).min_w(0.0).shrink().child(label);
            let found = found.child(words.truncate().shrink());
            Some(row().w_full().gap(8.0).child(found).children(whereabouts(app, thread)))
        }
        Under::Thread { thread, hint: None } => details(app, thread),
        Under::Message { thread, from_user, snippet, marks } => {
            let who = t(app, if *from_user { "You:" } else { "Agent:" }, &[]);
            let words = marked(snippet, marks, font::SMALL, c.text_muted, app);
            let found = row()
                .gap(4.0)
                .min_w(0.0)
                .shrink()
                .child(quiet(who))
                .child(words.truncate().shrink());
            Some(row().w_full().gap(8.0).child(found).children(whereabouts(app, thread)))
        }
    }
}

fn known<'a>(app: &'a App, id: &ThreadRef) -> Option<(&'a Thread, Option<&'a Project>)> {
    let store = app.get::<Store>();
    let thread = store.thread(id)?;
    let project = store.project(&id.environment, &thread.project_id);
    Some((thread, project.map(|project| &**project)))
}

/// Project and machine in a few words, beside what matched.
fn whereabouts(app: &App, id: &ThreadRef) -> Option<El> {
    let (_, project) = known(app, id)?;
    let machine: Option<String> = search::machine(app, &id.environment);
    let parts: Vec<String> =
        project.map(|it| it.title.clone()).into_iter().chain(machine).collect();
    let words = text(parts.join(" · ")).font(font::SMALL).color(app.colors.text_faint);
    (!parts.is_empty()).then(|| words.truncate().max_w(ASIDE))
}

/// Project, machine, branch and agent of a thread.
fn details(app: &App, id: &ThreadRef) -> Option<El> {
    let c = &app.colors;
    let (thread, project) = known(app, id)?;
    let word = |words: &str| text(words).font(font::SMALL).color(c.text_faint).truncate().shrink();
    let mut parts: Vec<El> = Vec::new();
    if let Some(project) = project {
        let mark = t3_images::project(app, &id.environment, project, 12.0);
        parts.push(
            row()
                .gap(5.0)
                .min_w(0.0)
                .shrink()
                .items_center()
                .child(mark)
                .child(word(&project.title)),
        );
    }
    parts.extend(search::machine(app, &id.environment).map(|name| word(&name)));
    let tree = thread.worktree_path.as_deref().map(paths::name);
    if let Some(branch) = thread.branch.as_deref().or(tree) {
        let mark = if tree.is_some() { Icon::FolderGit2 } else { Icon::GitBranch };
        let mark = icon(mark, 12.0).color(c.text_faint);
        parts.push(
            row().gap(4.0).min_w(0.0).shrink().items_center().child(mark).child(word(branch)),
        );
    }
    if matches!(&app.route, Route::Thread(thread) if thread == id) {
        parts.push(word(&t(app, "Current thread", &[])));
    }
    let agent = agent(app, &id.environment, thread);
    let mut line = row().w_full().gap(6.0).items_center();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            line = line.child(text("·").font(font::SMALL).color(c.text_faint));
        }
        line = line.child(part);
    }
    Some(line.children(agent))
}

fn agent(app: &App, environment: &EnvironmentId, thread: &Thread) -> Option<El> {
    let instance = &*thread.model_selection.instance_id;
    let provider = server::provider(app, environment, instance)?;
    Some(agent_icon(app, &provider.driver, 12.0).opacity(0.8))
}

fn file(app: &App, path: &str, count: usize) -> El {
    let c = &app.colors;
    let folder = paths::split(path).0.trim_end_matches('/');
    let small = |words: &str| text(words).font(font::SMALL).color(c.text_faint);
    row()
        .w_full()
        .h_full()
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(file_icon(path, 16.0))
        .child(text(paths::name(path)).font(font::ROW_MEDIUM).color(c.text).truncate().shrink())
        .child(small(folder).truncate().shrink())
        .child(el().grow(1.0))
        .child(small(&count.to_string()))
}

fn line_row(app: &App, line: &Line) -> El {
    let c = &app.colors;
    let number = text(line.number.to_string()).font(font::MONO).color(c.text_faint);
    let code = marked(&line.text, &line.marks, font::MONO, c.text_muted, app);
    row()
        .child(row().w(40.0).justify_end().child(number))
        .child(code.truncate().shrink().min_w(0.0))
}
