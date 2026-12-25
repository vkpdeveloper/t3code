//! In place of a page whose target is gone, or that a searched setting cannot be changed for.

use rune::{Cursor, El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_sidebar_chrome as chrome;
use t3_ui::{Icon, font, icon, settings_card};

use crate::index::{self, Scope};
use crate::scope::{self, Kind, Selection};
use crate::{jump, scope_menus, sections};

struct Choice {
    mark: El,
    label: String,
    details: String,
    selection: Selection,
}

pub fn view(app: &App, section: &str) -> Option<El> {
    if sections::is_device_only(section) {
        return None;
    }
    let found = scope::scope(app);
    if found.kind == Kind::Unavailable {
        return Some(notice(app, found.reason.unwrap_or_default(), vec![everything(app)]));
    }
    let entry = jump::held_back(app).filter(|entry| entry.section == section)?;
    let title = index::title(app, entry.id);
    let message =
        "{title} is not available for the selected target. Choose its owning scope to continue.";
    let message = t(app, message, &[("title", title.into())]);
    let choices = match entry.scope()? {
        Scope::Environment | Scope::EnvironmentDefaults => environments(app),
        Scope::Project => projects(app),
        Scope::ProjectDefaults | Scope::Connections => vec![everything(app)],
    };
    Some(notice(app, message, choices))
}

fn everything(app: &App) -> Choice {
    Choice {
        mark: icon(Icon::Layers, 16.0).color(app.colors.text_muted),
        label: t(app, "Open all environments", &[]),
        details: String::new(),
        selection: Selection::default(),
    }
}

fn environments(app: &App) -> Vec<Choice> {
    let each = chrome::environments(app).into_iter().map(|environment| Choice {
        mark: icon(Icon::Server, 16.0).color(app.colors.text_muted),
        label: environment.label,
        details: String::new(),
        selection: Selection { environment: Some(environment.id), ..Selection::default() },
    });
    std::iter::once(everything(app)).chain(each).collect()
}

fn projects(app: &App) -> Vec<Choice> {
    let groups = scope::projects(app);
    let each = groups.iter().map(|group| Choice {
        mark: chrome::group_icon(app, group, 16.0),
        label: group.title.clone(),
        details: scope::project_details(app, group, &groups, true),
        selection: Selection { project: Some(group.key.clone()), ..Selection::default() },
    });
    each.collect()
}

fn notice(app: &App, message: String, choices: Vec<Choice>) -> El {
    let c = &app.colors;
    let rows = choices.into_iter().enumerate().map(|(at, choice)| {
        let selection = choice.selection;
        row()
            .key(format!("settings-scope-choice-{at}"))
            .w_full()
            .min_h(44.0)
            .px(16.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .role("button")
            .label(choice.label.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .hover_fill(c.hover())
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                scope_menus::choose(app, tx, selection.clone());
            })
            .child(choice.mark)
            .child(text(choice.label).font(font::BODY_MEDIUM).color(c.text).truncate().shrink())
            .child(
                text(choice.details)
                    .grow(1.0)
                    .w(0.0)
                    .font(font::SMALL)
                    .color(c.text_muted)
                    .truncate(),
            )
            .child(icon(Icon::ChevronRight, 16.0).color(c.text_faint))
    });
    let message = text(message).px(16.0).font(font::BODY).color(c.text_muted).wrap();
    let list = settings_card(app).padding(4.0).children(rows);
    col().key("settings-scope-notice").w_full().gap(16.0).child(message).child(list)
}
