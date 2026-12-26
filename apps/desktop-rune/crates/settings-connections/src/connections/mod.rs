//! The machines this app connects to, and the ones those are linked with.

mod add;
mod address;
mod balance;
mod link_dialog;
pub use link_dialog::dialog as link_dialog;
pub mod linked;
mod row;

use std::collections::HashSet;

use rune::{Cx, El, Tx, col, row as line, text};
use t3_backend::{ConnectionInfo, ConnectionKind, LOCAL};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Empty, Icon, SettingsRow, SettingsSection, Toggle,
    font, motion,
};

use crate::machine;

#[derive(Default)]
struct Connections {
    add: add::Add,
    address: address::Edit,
    links: linked::Links,
    link: link_dialog::Form,
    /// Rows whose permissions are unfolded.
    unfolded: HashSet<String>,
}

pub fn register(app: &mut App) {
    app.insert(Connections::default());
}

fn state(app: &mut App) -> &mut Connections {
    app.get_mut::<Connections>()
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    add::dialog(app);
    address::dialog(app);
    link_dialog::dialog(app);
    machine::rename_dialog(app);
    let hosts = linked::hosts(app);
    let several = hosts.len() > 1;
    col()
        .key("connections-page")
        .w_full()
        .gap(28.0)
        .children(this_app(app))
        .child(environments(app))
        .children((!hosts.is_empty()).then(|| {
            let sections = hosts.iter().map(|host| linked::section(app, host, several));
            col().key("linked-environments").w_full().gap(28.0).children(sections)
        }))
        .children(balance::section(app))
}

fn this_app(app: &App) -> Option<El> {
    let on = t3_backend::connection(app, LOCAL)?.enabled;
    let title = t(app, "Local environment", &[]);
    let words = if on {
        "Run agents on this computer. Turn off to use T3 Code only with remote environments."
    } else {
        "Turned off. Agents only run in remote environments."
    };
    let switch = Toggle::new("local-environment-switch", title.clone(), on)
        .on_change(|app, on, tx| {
            if on {
                t3_backend::set_enabled(app, tx, LOCAL, true);
                return;
            }
            let words = "Any agents and terminals running here will stop, and other devices will no longer be able to connect to this computer. Your projects, history, and remote environments are unaffected.";
            let question = Confirm::new(t(app, "Turn off local environment?", &[]))
                .body(t(app, words, &[]))
                .action(t(app, "Turn off", &[]))
                .cancel_label(t(app, "Cancel", &[]))
                .danger()
                .on_confirm(|app, tx| t3_backend::set_enabled(app, tx, LOCAL, false));
            t3_ui::confirm(app, tx, question);
        })
        .switch(app);
    let row = SettingsRow::new("local-environment", title).description(t(app, words, &[]));
    Some(
        SettingsSection::new(t(app, "This app", &[]))
            .row(row.control(switch).build(app))
            .build(app),
    )
}

/// Pinned ones first, then by name.
fn saved(app: &App) -> Vec<&ConnectionInfo> {
    let listed = |info: &&ConnectionInfo| info.kind != ConnectionKind::Local;
    let mut saved: Vec<_> = t3_backend::connections(app).filter(listed).collect();
    saved.sort_by_cached_key(|info| {
        (!row::is_pinned(app, info), row::label(app, info).to_lowercase())
    });
    saved
}

fn environments(app: &App) -> El {
    let add = Button::new(t(app, "Add environment", &[]))
        .key("add-environment")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .on_press(add::open)
        .build(app);
    let actions = line().gap(4.0).children(t3_server_updates::update_all(app)).child(add);
    let section = SettingsSection::new(t(app, "Environments", &[])).action(actions);
    // The account's other machines, once somebody is signed in.
    let signed_in = t3_cloud::account(app).is_some();
    let offered = if signed_in { t3_cloud::connect_items(app) } else { Vec::new() };
    let check = move |section: El| {
        let section = section.key(format!("remote-environments-{signed_in}"));
        let section =
            if signed_in { section.on_mount(t3_cloud::check_environments) } else { section };
        col().key("remote-environments").w_full().child(section)
    };
    let saved = saved(app);
    if saved.is_empty() && offered.is_empty() {
        if let Some(problem) = signed_in.then(|| t3_cloud::connect_problem(app)).flatten() {
            return check(section.row(problem).build(app));
        }
        let words = if t3_cloud::is_configured(app) {
            "Click “Add environment” to pair another environment, or connect one from T3 Connect."
        } else {
            "Click “Add environment” to pair another environment."
        };
        let empty = Empty::new(t(app, "No saved remote environments", &[]))
            .description(t(app, words, &[]))
            .icon(Icon::Server)
            .compact();
        return check(section.row(empty.build(app)).build(app));
    }
    let pinned = saved.iter().filter(|info| row::is_pinned(app, info)).count();
    let mut rows = Vec::new();
    for (index, info) in saved.into_iter().enumerate() {
        if pinned > 0 && index == 0 {
            let words = t_in(app, "section heading for pinned environments", "Pinned", &[]);
            rows.push(heading(app, "pinned", words));
        } else if pinned > 0 && index == pinned {
            let context = "section heading for unpinned environments";
            rows.push(heading(app, "others", t_in(app, context, "Other environments", &[])));
        }
        rows.push(motion::list_item(row::view(app, info), index).key(format!("row-{}", info.id)));
    }
    check(section.rows(rows).rows(offered).build(app))
}

fn heading(app: &App, key: &str, words: String) -> El {
    let words = text(words).font(font::SMALL_MEDIUM).color(app.colors.text_muted);
    line().key(format!("heading-{key}")).w_full().px(16.0).py(6.0).child(words).role("heading")
}

/// A field with its label above it.
fn field(
    app: &App,
    (key, label): (&'static str, &str),
    placeholder: String,
    edit: &rune::TextEdit,
    disabled: bool,
    at: fn(&mut App) -> &mut rune::TextEdit,
    submit: fn(&mut App, &mut Tx),
) -> El {
    let label = t(app, label, &[]);
    let input = t3_ui::input(edit, label.clone(), t3_ui::FieldSize::Md)
        .placeholder(placeholder)
        .disabled(disabled)
        .on_edit(at)
        .on_submit(submit)
        .build(&app.kit)
        .key(key);
    t3_ui::labelled(app, label, input, None)
}

fn problem(app: &App, words: Option<&String>) -> Option<El> {
    words.map(|words| {
        text(words.clone())
            .font(font::SMALL)
            .color(app.colors.error)
            .wrap()
            .selectable(true)
            .role("alert")
            .transition(motion::rise())
    })
}
