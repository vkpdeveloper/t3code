//! The Filters menu, its author and label pickers, and the host button.

use std::collections::HashSet;

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_store::{Project, Store};
use t3_ui::{
    Button, ButtonSize, FieldSize, Icon, Menu, MenuItem, Placement, Popover, busy, close,
    count_badge, font, host_icon, icon, menu, open, search_input, separator, status_dot,
};

use crate::facets;
use crate::header::tool;
use crate::hosts;
use crate::load::{self, environment_label, environments};
use crate::model::{Checks, Draft, Involvement, ListState, Provider, Review, Row};
use crate::query::{self, Filters};
use crate::read::{Kind, Read};
use crate::row::label_color;
use crate::state::{Picker, set_prefs, state, state_mut};

const MENU: &str = "pull-request-filters";
const PICKER: &str = "pull-request-picker";
const MOST_LABELS: usize = 10;
const MOST_CHOICES: usize = 30;

/// What the menu shows as chosen: its own values under what is typed.
fn shown(app: &App) -> Filters {
    let list = state(app);
    query::shown(&list.typed().filters, &list.prefs.menu())
}

fn change(app: &mut App, tx: &mut Tx, edit: impl FnOnce(&mut Filters)) {
    let mut next = shown(app);
    edit(&mut next);
    let list = state_mut(app);
    let (text, filters) = query::change(&list.search.text, &list.prefs.menu(), next, false);
    if text != list.search.text {
        list.search = rune::TextEdit::new(&text);
        list.sent = text.trim().to_owned();
        list.turn += 1;
    }
    let sent = list.sent.clone();
    set_prefs(app, tx, |prefs| {
        prefs.q = sent;
        prefs.set_menu(filters);
    });
}

fn count(app: &App) -> usize {
    let (prefs, chosen) = (&state(app).prefs, shown(app));
    let on = [
        prefs.state != ListState::Open,
        prefs.involvement != Involvement::All,
        prefs.host.is_some(),
        prefs.environment_id.is_some() && prefs.project_id.is_none(),
        prefs.project_id.is_some(),
        chosen.draft.is_some(),
        chosen.review.is_some(),
        chosen.checks.is_some(),
        chosen.author.is_some(),
    ];
    on.into_iter().filter(|on| *on).count() + chosen.labels.len()
}

/// One of several values, `None` being all of them.
fn choice<T: Copy + PartialEq + 'static>(
    app: &App,
    name: &str,
    mark: Icon,
    options: &[(T, &str)],
    now: T,
    pick: impl Fn(&mut App, &mut Tx, T) + Copy + 'static,
) -> MenuItem {
    let current = options.iter().find(|(value, _)| *value == now).map(|(_, label)| *label);
    MenuItem::new(t(app, name, &[]))
        .icon(mark)
        .detail(t(app, current.unwrap_or_default(), &[]))
        .submenu(|menu| {
            menu.items(options.iter().map(|&(value, label)| {
                MenuItem::new(t(app, label, &[]))
                    .radio(value == now)
                    .on_select(move |app, tx| pick(app, tx, value))
            }))
        })
}

pub fn button(app: &App, words: bool) -> El {
    let on = count(app);
    let mut trigger = tool(app, Icon::ListFilter, "Filters", words).pressed(on > 0);
    if on > 0 && words {
        trigger = trigger.trail_el(count_badge(app, on));
    }
    pickers(app);
    menu(app, MENU, trigger.build(app), |menu| fill(app, menu.placement(Placement::BottomEnd)))
}

fn fill(app: &App, menu: Menu) -> Menu {
    let (prefs, chosen) = (&state(app).prefs, shown(app));
    let states = [
        (ListState::All, "All"),
        (ListState::Open, "Open"),
        (ListState::Closed, "Closed"),
        (ListState::Merged, "Merged"),
    ];
    let involvements = [
        (Involvement::All, "All"),
        (Involvement::Reviewing, "Reviewing"),
        (Involvement::Authored, "Authored"),
    ];
    let drafts =
        [(None, "All"), (Some(Draft::Only), "Drafts only"), (Some(Draft::Hide), "Hide drafts")];
    let reviews = [
        (None, "All"),
        (Some(Review::Approved), "Approved"),
        (Some(Review::ChangesRequested), "Changes requested"),
        (Some(Review::Required), "Review required"),
        (Some(Review::None), "No reviews"),
    ];
    let checks =
        [(None, "All"), (Some(Checks::Passing), "Passing"), (Some(Checks::Failing), "Failing")];
    let labels = match chosen.labels.len() {
        0 => t(app, "Any", &[]),
        count => t(app, "{count} selected", &[("count", (count as i64).into())]),
    };
    let author = chosen.author.clone().unwrap_or_else(|| t(app, "Anyone", &[]));
    menu.min_width(240.0)
        .item(choice(
            app,
            "State",
            Icon::GitPullRequestArrow,
            &states,
            prefs.state,
            |app, tx, to| {
                set_prefs(app, tx, |prefs| prefs.state = to);
            },
        ))
        .item(choice(
            app,
            "Involvement",
            Icon::UserCheck,
            &involvements,
            prefs.involvement,
            |app, tx, to| set_prefs(app, tx, |prefs| prefs.involvement = to),
        ))
        .separator()
        .item(
            MenuItem::new(t(app, "Author", &[]))
                .icon(Icon::UserRound)
                .detail(author)
                .on_select(|app, tx| start_picking(app, tx, Picker::Authors)),
        )
        .item(
            MenuItem::new(t(app, "Labels", &[]))
                .icon(Icon::Tag)
                .detail(labels)
                .on_select(|app, tx| start_picking(app, tx, Picker::Labels)),
        )
        .item(choice(
            app,
            "Draft",
            Icon::GitPullRequestDraft,
            &drafts,
            chosen.draft,
            |app, tx, to| change(app, tx, |filters| filters.draft = to),
        ))
        .item(choice(app, "Review", Icon::Eye, &reviews, chosen.review, |app, tx, to| {
            change(app, tx, |filters| filters.review = to);
        }))
        .item(choice(app, "Checks", Icon::ListChecks, &checks, chosen.checks, |app, tx, to| {
            change(app, tx, |filters| filters.checks = to);
        }))
        .separator()
        .maybe(host(app))
        .maybe(server(app))
        .item(project(app))
}

fn providers(app: &App) -> &[Provider] {
    state(app).overview().map(|merged| merged.providers.as_slice()).unwrap_or_default()
}

fn host_items(app: &App) -> Vec<MenuItem> {
    let (providers, now) = (providers(app), state(app).prefs.host.as_deref());
    let all = MenuItem::new(t(app, "All", &[]))
        .icon(Icon::Plug2)
        .radio(now.is_none())
        .on_select(|app, tx| set_prefs(app, tx, |prefs| prefs.host = None));
    let hosts = providers.iter().map(|provider| {
        let twice = providers.iter().filter(|other| other.kind == provider.kind).count() > 1;
        let name = match hosts::label(&provider.kind) {
            "host" => provider.host.clone(),
            name => name.to_owned(),
        };
        let id = provider.host.clone();
        let mut item = MenuItem::new(name)
            .key(provider.host.clone())
            .lead(host_icon(app, &provider.kind, 16.0))
            .radio(now == Some(&provider.host))
            .on_select(move |app, tx| {
                let id = id.clone();
                set_prefs(app, tx, |prefs| prefs.host = Some(id));
            });
        if twice {
            item = item.detail(provider.host.clone());
        }
        if !provider.configured {
            let why = provider.detail.clone().filter(|why| !why.trim().is_empty());
            item = item.detail(t(app, "Unavailable", &[])).disabled_because(
                why.unwrap_or_else(|| t(app, "This host could not be read.", &[])),
            );
        }
        item
    });
    std::iter::once(all).chain(hosts).collect()
}

fn chosen_host(app: &App) -> Option<&Provider> {
    let host = state(app).prefs.host.as_deref()?;
    providers(app).iter().find(|provider| provider.host == host)
}

fn host(app: &App) -> Option<MenuItem> {
    (providers(app).len() > 1 || state(app).prefs.host.is_some()).then(|| {
        let now = chosen_host(app).map(|provider| hosts::label(&provider.kind).to_owned());
        MenuItem::new(t(app, "Host", &[]))
            .icon(Icon::Plug2)
            .detail(now.unwrap_or_else(|| t(app, "All", &[])))
            .submenu(|menu| menu.items(host_items(app)))
    })
}

/// Its own button in the header, for people who work on more than one host.
pub fn host_button(app: &App, words: bool) -> Option<El> {
    if providers(app).len() < 2 {
        return None;
    }
    let tip = t(app, "Filter by provider", &[]);
    let trigger = match chosen_host(app) {
        Some(provider) => Button::icon(Icon::Plug2, tip)
            .lead_el(host_icon(app, &provider.kind, 16.0))
            .size(ButtonSize::Sm),
        None => tool(app, Icon::Plug2, "All", words).tooltip(tip),
    };
    Some(menu(app, "pull-request-hosts", trigger.build(app), |menu| {
        menu.placement(Placement::BottomEnd).items(host_items(app))
    }))
}

fn server(app: &App) -> Option<MenuItem> {
    let environments = environments(app);
    let now = state(app).prefs.environment();
    (environments.len() > 1).then(|| {
        let all = t(app, "All servers", &[]);
        let current = now.as_ref().map(|id| environment_label(app, id));
        MenuItem::new(t(app, "Server", &[]))
            .icon(Icon::Server)
            .detail(current.unwrap_or_else(|| all.clone()))
            .submenu(|menu| {
                let pick = |to: Option<EnvironmentId>| {
                    move |app: &mut App, tx: &mut Tx| {
                        let to = to.as_ref().map(ToString::to_string);
                        set_prefs(app, tx, |prefs| {
                            prefs.environment_id = to;
                            prefs.project_id = None;
                        });
                    }
                };
                menu.item(MenuItem::new(all).radio(now.is_none()).on_select(pick(None))).items(
                    environments.iter().map(|id| {
                        MenuItem::new(environment_label(app, id))
                            .key(id.to_string())
                            .radio(now.as_ref() == Some(id))
                            .on_select(pick(Some(id.clone())))
                    }),
                )
            })
    })
}

/// One project for each repository of each server, with what tells two of the same name apart.
fn projects(app: &App) -> Vec<(EnvironmentId, String, String)> {
    let mut seen = HashSet::new();
    let scope = state(app).prefs.environment();
    let mut found: Vec<(&EnvironmentId, &Project)> = app
        .get::<Store>()
        .projects()
        .map(|(environment, project)| (environment, &**project))
        .filter(|(environment, _)| scope.as_ref().is_none_or(|scope| scope == *environment))
        .filter(|(environment, project)| {
            let identity = project.repository_identity.as_ref();
            identity.is_none_or(|held| {
                seen.insert(((*environment).clone(), held.canonical_key.to_string()))
            })
        })
        .collect();
    found.sort_by_cached_key(|(environment, project)| {
        (project.title.to_lowercase(), environment.to_string())
    });
    let name = |(environment, project): &(&EnvironmentId, &Project)| {
        let twins = || {
            found.iter().filter(|(_, other)| other.title == project.title && other.id != project.id)
        };
        let mut name = project.title.to_string();
        if twins().any(|(other, _)| other != environment) {
            name = format!("{name} · {}", environment_label(app, environment));
        }
        if twins().any(|(other, _)| other == environment) {
            name = format!("{name} · {}", project.workspace_root);
        }
        ((*environment).clone(), project.id.to_string(), name)
    };
    found.iter().map(name).collect()
}

fn project(app: &App) -> MenuItem {
    let prefs = &state(app).prefs;
    let projects = projects(app);
    let is_now = |environment: &EnvironmentId, id: &str| {
        prefs.project_id.as_deref() == Some(id)
            && prefs.environment_id.as_deref().is_none_or(|held| held == &**environment)
    };
    let all = t(app, "All projects", &[]);
    let now = projects.iter().find(|(environment, id, _)| is_now(environment, id));
    let now = now.map(|(_, _, name)| name.clone());
    MenuItem::new(t(app, "Project", &[]))
        .icon(Icon::Folder)
        .detail(now.unwrap_or_else(|| all.clone()))
        .submenu(|menu| {
            let every = MenuItem::new(all)
                .icon(Icon::Layers)
                .radio(prefs.project_id.is_none())
                .on_select(|app, tx| {
                    set_prefs(app, tx, |prefs| {
                        prefs.project_id = None;
                        prefs.environment_id = None;
                    });
                });
            menu.max_width(360.0).item(every).items(projects.into_iter().map(
                |(environment, id, name)| {
                    MenuItem::new(name)
                        .key(format!("{environment}:{id}"))
                        .radio(is_now(&environment, &id))
                        .on_select(move |app, tx| {
                            let (environment, id) = (environment.to_string(), id.clone());
                            set_prefs(app, tx, |prefs| {
                                prefs.environment_id = Some(environment);
                                prefs.project_id = Some(id);
                            });
                        })
                },
            ))
        })
}

fn start_picking(app: &mut App, tx: &mut Tx, which: Picker) {
    let picking = &mut state_mut(app).picking;
    picking.which = Some(which);
    picking.search = rune::TextEdit::new("");
    close(app, tx, MENU);
    open(app, tx, PICKER);
    load::look_up(app, tx, false);
    load::sync(app, tx);
}

fn loaded(app: &App) -> &[Row] {
    let list = state(app);
    let read = |kind| list.reads.get(&kind).and_then(Read::shown);
    let merged = read(Kind::Facets).or_else(|| read(Kind::Browse));
    merged.map(|merged| merged.rows.as_slice()).unwrap_or_default()
}

fn pickers(app: &App) {
    let picking = &state(app).picking;
    let Some(which) = picking.which else { return };
    let (name, hint) = match which {
        Picker::Authors => ("Author", "Search authors"),
        Picker::Labels => ("Labels", "Search labels"),
    };
    Popover::new(PICKER)
        .label(t(app, name, &[]))
        .placement(Placement::BottomEnd)
        .padding(0.0)
        .width(280.0)
        .build_beside(app, &format!("{MENU}-trigger"), || {
            let field = search_input(&picking.search, t(app, hint, &[]), FieldSize::Sm)
                .on_edit(|app: &mut App| &mut state_mut(app).picking.search)
                .on_change(|app: &mut App, tx: &mut Tx| load::look_up(app, tx, true))
                .autofocus()
                .build(&app.kit)
                .key("pull-request-picker-search")
                .w_full();
            let (choices, none, failed) = match which {
                Picker::Authors => {
                    (authors(app), "No authors found", "Couldn't search authors on the host")
                }
                Picker::Labels => {
                    (labels(app), "No labels found", "Couldn't search labels on the host")
                }
            };
            let faint = |words: &str| {
                text(t(app, words, &[])).font(font::SMALL).color(app.colors.text_muted).wrap()
            };
            let note = if picking.failed {
                Some(faint(failed))
            } else if !choices.is_empty() {
                None
            } else if picking.waiting > 0 {
                Some(busy(app, t(app, "Searching…", &[])))
            } else {
                Some(faint(none))
            };
            let list = col()
                .key("pull-request-picker-list")
                .w_full()
                .max_h(320.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(col().w_full().padding(4.0).children(choices))
                .children(note.map(|note| el().w_full().px(12.0).py(10.0).child(note)));
            col()
                .w_full()
                .child(el().w_full().padding(8.0).child(field))
                .child(separator(app))
                .child(list)
        });
}

fn option(
    app: &App,
    key: String,
    lead: Option<El>,
    name: String,
    detail: Option<String>,
    on: bool,
    pick: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let faint = |words: String| text(words).font(font::TINY).color(c.text_muted);
    row()
        .key(key)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.row_hover)
        .focusable(true)
        .role("option")
        .label(name.clone())
        .children(lead)
        .child(text(name).font(font::ROW).color(c.text).truncate().shrink())
        .child(el().grow(1.0))
        .children(detail.map(faint))
        .child(el().size(14.0, 14.0).children(on.then(|| icon(Icon::Check, 14.0).color(c.text))))
        .on_press(pick)
}

fn authors(app: &App) -> Vec<El> {
    let picking = &state(app).picking;
    let now = shown(app).author;
    let is_now = |login: &str| now.as_deref().is_some_and(|now| now.eq_ignore_ascii_case(login));
    let known = facets::authors(loaded(app), state(app).prefs.state);
    let found = facets::author_choices(&known, &picking.authors, &picking.search.text);
    let pick = |author: Option<String>| {
        move |app: &mut App, tx: &mut Tx| {
            let author = author.clone();
            change(app, tx, |filters| filters.author = author);
            close(app, tx, PICKER);
        }
    };
    let anyone = picking.search.text.trim().is_empty().then(|| {
        let lead = icon(Icon::Users, 16.0).color(app.colors.text_muted);
        let name = t(app, "Anyone", &[]);
        option(app, "author:".into(), Some(lead), name, None, now.is_none(), pick(None))
    });
    let people = found.into_iter().take(MOST_CHOICES).map(|author| {
        let login = author.actor.login;
        let merged = (author.merged > 0).then(|| {
            let words = if author.merged == 1 { "{count} merge" } else { "{count} merges" };
            t(app, words, &[("count", (author.merged as i64).into())])
        });
        let lead = t3_images::person(app, &login, author.actor.avatar_url.as_deref(), 16.0);
        let key = format!("author:{login}");
        option(app, key, Some(lead), login.clone(), merged, is_now(&login), pick(Some(login)))
    });
    anyone.into_iter().chain(people).collect()
}

fn labels(app: &App) -> Vec<El> {
    let picking = &state(app).picking;
    let chosen: Vec<String> = shown(app).labels.into_iter().flatten().collect();
    let is_on = |name: &str| chosen.iter().any(|held| held.to_lowercase() == name.to_lowercase());
    let known = facets::labels(loaded(app), state(app).prefs.state);
    let mut found = facets::label_choices(&known, &picking.labels, &picking.search.text);
    // The chosen ones lead, so they can always be taken away again.
    found.sort_by_key(|label| !is_on(&label.label.name));
    let row = |label: facets::Counted| {
        let name = label.label.name.clone();
        let dot = status_dot(label_color(app, &label.label), 8.0);
        let count = (label.count > 0).then(|| tr(app).count(label.count as i64));
        let on = is_on(&name);
        let pick = {
            let name = name.clone();
            move |app: &mut App, tx: &mut Tx| {
                change(app, tx, |filters| {
                    let before = filters.labels.len();
                    filters.labels.retain(|group| {
                        !group.iter().any(|held| held.to_lowercase() == name.to_lowercase())
                    });
                    if filters.labels.len() == before && before < MOST_LABELS {
                        filters.labels.push(vec![name.clone()]);
                    }
                });
            }
        };
        option(app, format!("label:{name}"), Some(dot), name, count, on, pick)
    };
    found.into_iter().take(MOST_CHOICES).map(row).collect()
}
