//! One machine in the list: how it is, how busy it is and what runs on it.

use std::cmp::Reverse;

use rune::{Color, Cursor, El, Tx, col, el, row, text};
use serde_json::json;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::server::{self, ServerProvider};
use t3_prefs::{t, t_in};
use t3_store::{Store, Thread, ThreadStatus};
use t3_ui::{
    Button, ButtonSize, Confirm, Icon, MenuItem, Placement, Toast, agent_icon, confirm, font,
    machine_icon, menu, settings_card, status_dot, toast,
};

use crate::health::{Level, Vital, vitals};
use crate::live::{Machine, Machines};
use crate::look::{bar, level_color, level_icon, severity_color};
use crate::state::EntryKind;
use crate::{details, words};

const MOST_PROBLEMS: usize = 3;
const MOST_THREADS: usize = 4;

pub fn view(app: &App, machine: &Machine) -> El {
    let entry = &machine.entry;
    let is_server = is_server(machine);
    let card = settings_card(app)
        .gap(16.0)
        .padding(16.0)
        .child(heading(app, machine))
        .children(notes(app, machine).map(|notes| notes.key("notes")))
        .children(is_server.then(|| t3_server_updates::line(app, &entry.environment)).flatten())
        .children(
            vitals(entry, &machine.health).map(|vitals| vital_row(app, vitals).key("vitals")),
        );
    if app.get::<Machines>().removing.contains(&entry.key) {
        card.opacity(0.5).disabled(true)
    } else if entry.is_own() && entry.reachable {
        card.child(running_here(app, &entry.environment).key("running"))
    } else {
        card
    }
}

/// A server this app is connected to, not something another one reaches.
fn is_server(machine: &Machine) -> bool {
    machine.entry.kind == EntryKind::Environment && machine.entry.is_own()
}

fn tile(app: &App, machine: &Machine) -> El {
    let c = &app.colors;
    let kit = &app.kit.c;
    let (fill, ink) = match machine.health.level {
        Level::Critical => (kit.danger.bg, c.error),
        Level::Warning => (kit.warning.bg, c.attention),
        Level::Good => (c.hover(), c.text_muted),
        _ => (c.hover(), c.text_faint),
    };
    row()
        .size(32.0, 32.0)
        .center()
        .radius(8.0)
        .fill(fill)
        .child(machine_icon(app, &machine.icon, 16.0).color(ink))
}

fn heading(app: &App, machine: &Machine) -> El {
    let c = &app.colors;
    let entry = &machine.entry;
    let is_this = entry.kind == EntryKind::Environment
        && server::primary_environment(app).is_some_and(|id| id == entry.environment);
    let summary = [
        is_this.then(|| t!(app, "This computer")),
        Some(words::summary(app, entry)).filter(|text| !text.is_empty()),
    ];
    let summary = summary.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let has_summary = !summary.is_empty();

    let mut name = row().shrink().min_w(0.0).grow(1.0).gap(6.0).items_start().child(
        text(entry.label.clone())
            .font(font::ROW_MEDIUM)
            .color(c.text)
            .wrap_anywhere()
            .max_lines(3)
            .shrink()
            .min_w(0.0)
            .role("heading"),
    );
    if machine.health.level == Level::Good {
        let healthy = words::level(app, Level::Good);
        name = name
            .child(level_icon(app, Level::Good, 14.0).mt(3.0).label(healthy.clone()).help(healthy));
    }
    let key = entry.key.clone();
    let details = Button::new(t!(app, "Details"))
        .key(format!("machine-details-{key}"))
        .size(ButtonSize::Compact)
        .ghost()
        .on_press(move |app, tx| details::show(app, tx, &key))
        .build(app)
        .label(t!(app, "Details for {name}", name = &entry.label));
    // The buttons are taller than the line they sit on.
    let update =
        is_server(machine).then(|| t3_server_updates::action(app, &entry.environment)).flatten();
    let buttons = row().h(20.0).gap(4.0).items_center().children(update).child(details);
    let buttons = buttons.children(options(app, machine));
    let words =
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(row().w_full().gap(12.0).items_start().child(name).child(buttons))
            .children(has_summary.then(|| {
                text(summary).font(font::SMALL).color(c.text_muted).w_full().wrap_anywhere()
            }));
    let line = row().w_full().gap(12.0).child(tile(app, machine)).child(words);
    if has_summary { line.items_start() } else { line.items_center() }
}

/// SSH machines are removed here; an environment is, in the connection settings.
fn options(app: &App, machine: &Machine) -> Option<El> {
    let entry = &machine.entry;
    let id = entry.card.as_ref()?.id.clone();
    let may = app.get::<Machines>().grants(&entry.environment).change_settings;
    if entry.kind != EntryKind::Ssh || entry.via.is_some() || !may {
        return None;
    }
    let trigger = Button::icon(Icon::Ellipsis, t!(app, "Machine options"))
        .key(format!("machine-options-{}", entry.key))
        .size(ButtonSize::Sm)
        .ghost()
        .build(app);
    let (environment, label) = (entry.environment.clone(), entry.label.clone());
    let key = entry.key.clone();
    Some(menu(app, &format!("machine-menu-{}", entry.key), trigger, |menu| {
        menu.placement(Placement::BottomEnd).item(
            MenuItem::new(t!(app, "Remove")).danger().on_select(move |app, tx| {
                let question = Confirm::new(t!(app, "Remove {name}?", name = &label))
                    .cancel_label(t!(app, "Cancel"))
                    .action(t!(app, "Remove"))
                    .danger();
                let (environment, id, key) = (environment.clone(), id.clone(), key.clone());
                let question =
                    question.on_confirm(move |app, tx| remove(app, tx, &environment, &id, &key));
                confirm(app, tx, question);
            }),
        )
    }))
}

fn remove(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &str, key: &str) {
    app.get_mut::<Machines>().removing.insert(key.to_owned());
    tx.animated();
    let key = key.to_owned();
    app.call(environment, "machines.remove", json!({ "id": id }), move |app, tx, result| {
        app.get_mut::<Machines>().removing.remove(&key);
        if let Err(error) = result {
            let title = t!(app, "That did not work.");
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    });
}

/// What is wrong, or why it says nothing.
fn notes(app: &App, machine: &Machine) -> Option<El> {
    let c = &app.colors;
    let health = &machine.health;
    let note = |key: String, level: Level, words: String| {
        let color = level_color(app, level, c.text_muted);
        row()
            .key(key)
            .w_full()
            .gap(6.0)
            .items_start()
            .child(level_icon(app, level, 14.0).mt(3.0))
            .child(
                text(words)
                    .font(font::ROW)
                    .color(color)
                    .wrap_anywhere()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
    };
    let problems = health.problems.iter().take(MOST_PROBLEMS);
    let problems = problems
        .map(|problem| note(problem.key(), problem.severity.into(), words::problem(app, problem)));
    let hidden = health.problems.len().saturating_sub(MOST_PROBLEMS);
    let more = (hidden > 0).then(|| {
        let more = t!(app, "{count} more", count = hidden);
        text(more).key("more").font(font::SMALL).color(c.text_muted).pl(20.0)
    });
    let silence = health.silence.as_ref();
    let silence = silence.map(|it| note("silence".into(), health.level, words::silence(app, it)));
    let list = col().w_full().gap(4.0).children(problems).children(more).children(silence);
    (!health.problems.is_empty() || health.silence.is_some()).then_some(list)
}

/// The same three columns in every card, so machines compare at a glance.
fn vital_row(app: &App, [cpu, memory, disk]: [Vital; 3]) -> El {
    let load = |label| t_in(app, "machine load row label", label, &[]);
    let ram = t_in(app, "short label for a computer's memory", "RAM", &[]);
    let vitals = [(load("CPU"), cpu), (ram, memory), (load("Disk"), disk)];
    let vitals = vitals.into_iter().map(|(label, vital)| vital_column(app, label, vital));
    row().w_full().gap(16.0).children(vitals)
}

fn vital_column(app: &App, label: String, vital: Vital) -> El {
    let c = &app.colors;
    let value = vital.percent.map_or_else(|| "…".to_owned(), |percent| format!("{percent}%"));
    let (style, color): (_, Color) = match vital.severity {
        Some(severity) => (font::SMALL_MEDIUM, severity_color(app, severity)),
        None => (font::SMALL, c.text.alpha(0.8)),
    };
    col()
        .flex_basis(0.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .label(format!("{label}: {value}"))
        .child(
            row()
                .w_full()
                .gap(4.0)
                .child(
                    text(label)
                        .font(font::SMALL)
                        .color(c.text_muted)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(text(value).font(style.features("'tnum' 1")).color(color)),
        )
        .child(bar(app, vital.percent.unwrap_or(0) as f32, vital.severity))
}

/// What runs on the machine, and the agents it has.
fn running_here(app: &App, environment: &EnvironmentId) -> El {
    let c = &app.colors;
    let mut threads = running_threads(app, environment);
    // Threads waiting on the user lead: they are the ones to act on.
    threads.sort_by_key(|(_, needs_user)| Reverse(*needs_user));
    let title =
        if threads.is_empty() { t!(app, "No threads running") } else { t!(app, "Running here") };
    let agents = server::providers(app, environment).iter().filter(|it| is_ready(it)).map(|it| {
        let name = agent_name(it);
        agent_icon(app, &it.driver, 14.0).key(it.instance_id.clone()).label(name.clone()).help(name)
    });
    let heading = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(text(title).font(font::SMALL).color(c.text_muted).grow(1.0))
        .child(row().flex_wrap().gap(6.0).items_center().shrink().justify_end().children(agents));
    let hidden = threads.len().saturating_sub(MOST_THREADS);
    let rows =
        threads.iter().take(MOST_THREADS).enumerate().map(|(index, (thread, needs_user))| {
            crate::look::list_item(thread_row(app, environment, thread, *needs_user), index)
                .key(thread.id.to_string())
        });
    let more = (hidden > 0).then(|| {
        let more = t!(app, "{count} more", count = hidden);
        text(more).key("more").font(font::SMALL).color(c.text_faint).px(6.0)
    });
    let list = (!threads.is_empty()).then(|| col().w_full().px(0.0).children(rows).children(more));
    col().w_full().gap(6.0).child(heading).children(list)
}

/// Threads at work or waiting on the user, and which of the two.
fn running_threads<'a>(app: &'a App, environment: &str) -> Vec<(&'a Thread, bool)> {
    let Some(shell) = app.get::<Store>().shell(environment) else { return Vec::new() };
    let running = shell.threads().filter(|thread| !thread.is_archived()).filter_map(|thread| {
        let status = shell.status(thread);
        // A guest's message waits on the user, but the thread itself is neither.
        let needs_user = status.needs_user() && status != ThreadStatus::Request;
        (needs_user || status.is_busy()).then_some((&**thread, needs_user))
    });
    running.collect()
}

fn thread_row(app: &App, environment: &EnvironmentId, thread: &Thread, needs_user: bool) -> El {
    let c = &app.colors;
    let (color, ink, status) = if needs_user {
        let status = t_in(app, "thread status, waiting on the user", "Needs you", &[]);
        (c.attention, c.attention, status)
    } else {
        (c.accent, c.text_muted, t_in(app, "thread status", "Working", &[]))
    };
    let target = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
    row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.hover())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .cursor(Cursor::Pointer)
        .role("link")
        .label(format!("{}, {status}", thread.title))
        .child(status_dot(color, 6.0))
        .child(
            text(thread.title.clone())
                .font(font::ROW)
                .color(c.text)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(el().child(text(status).font(font::SMALL).color(ink)))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(target.clone())));
        })
}

/// Whether the provider can be picked for a thread. A check that only failed or ran late keeps the
/// models an earlier one found.
fn is_ready(provider: &ServerProvider) -> bool {
    use server::{AuthStatus, ProviderStatus};
    if !provider.enabled || provider.availability.as_deref() == Some("unavailable") {
        return false;
    }
    if provider.status == ProviderStatus::Ready {
        return true;
    }
    let is_warning = provider.status == ProviderStatus::Warning;
    let parts = provider.rest.get("subProviders").and_then(|parts| parts.as_array());
    if let Some(parts) = parts {
        let is_usable = |name: &str| {
            parts.iter().any(|it| it["name"] == name && it.get("unavailableReason").is_none())
        };
        let mut names = provider.models.iter().filter_map(|model| model.sub_provider.as_deref());
        return is_warning && names.any(is_usable);
    }
    provider.rest.get("modelsRetained").is_some_and(|it| it == true)
        || (is_warning
            && provider.installed
            && provider.auth.status == AuthStatus::Authenticated
            && !provider.models.is_empty())
}

fn agent_name(provider: &ServerProvider) -> String {
    let driver = match provider.driver.as_str() {
        "antigravity" => "Antigravity".to_owned(),
        "codex" => "Codex".to_owned(),
        "claudeAgent" => "Claude".to_owned(),
        "cursor" => "Grok Build".to_owned(),
        "grok" => "Grok Build (legacy ACP)".to_owned(),
        "fx" => "fx".to_owned(),
        "githubCopilot" => "GitHub Copilot".to_owned(),
        "kiro" => "Kiro".to_owned(),
        "muse" => "Muse Code".to_owned(),
        "acpRegistry" => "ACP Registry".to_owned(),
        "pi" => "Pi".to_owned(),
        "opencode" => "OpenCode".to_owned(),
        other => humanize(other),
    };
    let chosen = provider.display_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    if let Some(name) = chosen.filter(|name| *name != driver) {
        return name.to_owned();
    }
    if provider.instance_id != provider.driver && !provider.instance_id.is_empty() {
        return humanize(&provider.instance_id);
    }
    driver
}

/// `work-laptop` and `workLaptop` as `Work Laptop`.
fn humanize(slug: &str) -> String {
    let mut spaced = String::with_capacity(slug.len());
    for letter in slug.chars() {
        if letter.is_ascii_uppercase() && spaced.ends_with(|it: char| it.is_ascii_lowercase()) {
            spaced.push(' ');
        }
        spaced.push(letter);
    }
    let words = spaced.split(['-', '_', ' ']).filter(|word| !word.is_empty()).map(|word| {
        let (first, rest) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
        first.to_uppercase() + rest
    });
    words.collect::<Vec<_>>().join(" ")
}
