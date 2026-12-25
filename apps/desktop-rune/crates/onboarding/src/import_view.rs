//! The welcome page's projects: the offer to look for them, and the list to pick from.

use std::collections::HashSet;

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Toggle, agent_icon, disclosure_chevron, font, icon,
    motion,
};

use crate::agents;
use crate::import::{self, Candidate, Group, Picks};
use crate::welcome::Welcome;
use crate::welcome_view::{band, row_icon};

const LIST_HEIGHT: f32 = 320.0;

pub fn section(app: &App, picks: &Picks) -> Option<El> {
    let welcome = app.get::<Welcome>();
    let environment = welcome.environment.as_deref()?;
    let import = &welcome.import;
    let sources = import::sources_label(app, environment);
    let content = if !import.asked {
        find(app, &sources?)
    } else if import.candidates().is_empty() {
        nothing_yet(app, sources.as_deref().unwrap_or_default())?
    } else {
        found(app, picks, sources.as_deref().unwrap_or_default())
    };
    Some(band(app, t(app, "Projects", &[]), None, content))
}

fn muted(app: &App, value: impl Into<String>) -> El {
    text(value.into()).font(font::SMALL).color(app.colors.text_muted).wrap()
}

fn find(app: &App, sources: &str) -> El {
    let import = &app.get::<Welcome>().import;
    let why = t(
        app,
        "T3 Code can read your {sources} session history to find the folders you worked in, and their git remotes.",
        &[("sources", sources.into())],
    );
    let title = text(t(app, "Bring in your projects", &[])).font(font::BODY_MEDIUM);
    let offer = row()
        .w_full()
        .min_h(40.0)
        .py(4.0)
        .gap(12.0)
        .items_center()
        .child(row_icon(icon(Icon::FolderSearch, 16.0).color(app.colors.text_muted)))
        .child(
            col().grow(1.0).min_w(0.0).child(title.color(app.colors.text)).child(muted(app, why)),
        )
        .child(
            Button::new(t(app, "Find my projects", &[]))
                .key("find-projects")
                .size(ButtonSize::Sm)
                .kind(ButtonKind::Secondary)
                .disabled(import.busy)
                .on_press(import::find)
                .build(app),
        );
    let usage =
        "Also show my usage stats from these agents, which can read their sign-in to check limits";
    let usage = Toggle::new("usage-access", t(app, usage, &[]), import.include_usage)
        .disabled(import.busy)
        .on_change(|app, on, tx| {
            app.get_mut::<Welcome>().import.include_usage = on;
            tx.animated();
        })
        .checkbox(app)
        .max_w_full();
    col().key("find").w_full().child(offer).child(el().w_full().pl(34.0).py(4.0).child(usage))
}

fn retry(app: &App) -> El {
    Button::new(t(app, "Retry", &[]))
        .key("retry-scan")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| {
            import::scan(app);
            tx.animated();
        })
        .build(app)
}

/// Looking, a failed look, or a look cut short. `None` once the agents turn out to have no history.
fn nothing_yet(app: &App, sources: &str) -> Option<El> {
    let import = &app.get::<Welcome>().import;
    let line = |key: &str, words: String| {
        let words = text(words).font(font::BODY).color(app.colors.text_muted).wrap();
        let words = words.grow(1.0).min_w(0.0);
        row().key(key.to_owned()).w_full().min_h(40.0).gap(12.0).items_center().child(words)
    };
    if let Some(error) = import.scan_error.as_ref().filter(|_| !import.scanning) {
        let words =
            t(app, "Could not check projects. {error}", &[("error", error.as_str().into())]);
        return Some(line("failed", words).role("alert").child(retry(app)));
    }
    match &import.scan {
        Some(scan) if !import.scanning => scan.truncated.then(|| line("limit", limit(app))),
        _ => {
            let looking = "Looking for projects in your {sources} history…";
            Some(line("looking", t(app, looking, &[("sources", sources.into())])))
        }
    }
}

fn limit(app: &App) -> String {
    t(app, "Scan limit reached. Some projects or conversations may be missing.", &[])
}

fn count(value: usize) -> t3_prefs::Arg<'static> {
    i64::try_from(value).unwrap_or(i64::MAX).into()
}

fn found(app: &App, picks: &Picks, sources: &str) -> El {
    let import = &app.get::<Welcome>().import;
    let all = import.candidates();
    let selected = picks.selected.len();
    let usual = selected == picks.defaults.len()
        && picks.defaults.iter().all(|path| picks.selected.contains(path));
    let some = selected > 0 && selected < all.len() && !usual;
    let title = if selected > 0 {
        let words = "{count, plural, one {Import {count} project and its threads} other {Import {count} projects and their threads}}";
        t(app, words, &[("count", count(selected))])
    } else {
        t(app, "Import projects and their threads", &[])
    };
    let toggle = |defaults: Vec<String>| {
        move |app: &mut App, on: bool, tx: &mut Tx| {
            import::select(app, if on { defaults.clone() } else { Vec::new() }, !on);
            tx.animated();
        }
    };
    let check = Toggle::new("import-projects", title.clone(), selected > 0)
        .mixed(some)
        .hide_label()
        .disabled(import.busy)
        .on_change(toggle(picks.defaults.clone()))
        .checkbox(app);
    // Beside the checkbox rather than in it, so the words line up with the agents above.
    let press = toggle(picks.defaults.clone());
    let on = some || selected == 0;
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .disabled(import.busy)
        .on_press(move |app: &mut App, tx: &mut Tx| press(app, on, tx))
        .child(text(title).font(font::BODY_MEDIUM).color(app.colors.text).wrap())
        .child(muted(app, t(app, "From your {sources} history", &[("sources", sources.into())])));
    let reviewing = import.reviewing;
    let review = if reviewing {
        t(app, "Hide", &[])
    } else {
        let words = "{count, plural, one {Review all {count}} other {Review all {count}}}";
        t(app, words, &[("count", count(all.len()))])
    };
    let review = Button::new(review)
        .key("review-projects")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .expanded(reviewing)
        .trail_el(disclosure_chevron(app, reviewing, 14.0))
        .on_press(move |app, tx| {
            app.get_mut::<Welcome>().import.reviewing = !reviewing;
            tx.animated();
        })
        .build(app);
    let header = row().w_full().min_h(40.0).py(4.0).gap(12.0).items_center();
    let header =
        header.child(el().size(20.0, 20.0).center().child(check)).child(words).child(review);
    // Long lists are built only while they show.
    let list = if reviewing { list(app, picks, all) } else { el() };
    let mut out = col().key("found").w_full().child(header);
    out = out.child(motion::expand("project-list", reviewing, list));
    if import.scan.as_ref().is_some_and(|scan| scan.truncated) {
        out = out.child(el().pl(32.0).child(muted(app, limit(app))));
    }
    if let Some(error) = import.scan_error.as_ref().filter(|_| !import.scanning) {
        let words = "Could not check projects again. {error}";
        let words = muted(app, t(app, words, &[("error", error.as_str().into())]));
        let line = row().w_full().pl(32.0).gap(12.0).items_center().role("alert");
        out = out.child(line.child(words.grow(1.0).min_w(0.0)).child(retry(app)));
    }
    out
}

fn list(app: &App, picks: &Picks, all: &[Candidate]) -> El {
    let import = &app.get::<Welcome>().import;
    let selected = picks.selected.len();
    let status = t(
        app,
        "{selected} of {total} selected",
        &[("selected", count(selected)), ("total", count(all.len()))],
    );
    let paths: Vec<String> = all.iter().map(|it| it.path.clone()).collect();
    let pick = |key: &'static str, label: &str, keys: Vec<String>, off: bool| {
        Button::new(t(app, label, &[]))
            .key(key)
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs)
            .disabled(import.busy || off)
            .on_press(move |app, tx| {
                import::select(app, keys.clone(), keys.is_empty());
                tx.animated();
            })
            .build(app)
    };
    let bar = row()
        .w_full()
        .px(8.0)
        .gap(4.0)
        .items_center()
        .child(muted(app, status).grow(1.0).min_w(0.0))
        .child(pick("select-all", "Select all", paths, selected == all.len()))
        .child(pick("select-none", "Select none", Vec::new(), selected == 0));
    let (groups, other) = import::group(all);
    let mut rows = col().w_full().gap(2.0).pr(7.0);
    for group in &groups {
        rows = rows.child(match group.candidates.as_slice() {
            [only] => folder(app, only, Some(&group.label), &picks.selected),
            _ => repository(app, group, &picks.selected),
        });
    }
    if !other.is_empty() {
        rows = rows.child(other_folders(app, other, &picks.selected));
    }
    let scroller = el()
        .key("project-scroll")
        .w_full()
        .max_h(LIST_HEIGHT)
        .mt(4.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(20.0)
        .child(rows);
    // The row's own padding would push its checkbox out of line with the one above.
    col().w_full().ml(-6.0).pt(4.0).child(bar).child(scroller)
}

/// Picks some folders at once from a checkbox that stands for them all.
fn check(
    app: &App,
    key: String,
    label: &str,
    paths: Vec<String>,
    selected: &HashSet<String>,
) -> El {
    let on = paths.iter().filter(|path| selected.contains(*path)).count();
    Toggle::new(key, label, on == paths.len())
        .mixed(on > 0 && on < paths.len())
        .hide_label()
        .disabled(app.get::<Welcome>().import.busy)
        .on_change(move |app, on, tx| {
            import::toggle(app, &paths, on);
            tx.animated();
        })
        .checkbox(app)
}

fn line(app: &App, key: String) -> El {
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .hover_fill(app.colors.hover())
}

/// Its agents, threads and age, in columns that line up down the list.
fn meta(app: &App, sources: &HashSet<&str>, threads: u64, last_active_at: Option<&str>) -> El {
    let c = &app.colors;
    let icons = agents::IMPORT_SOURCES.iter().map(|(source, _)| {
        let shown = sources.contains(source);
        let slot = el().size(16.0, 16.0).center();
        if shown { slot.child(agent_icon(app, source, 13.0)) } else { slot }
    });
    let figures = font::SMALL.features("'tnum' 1");
    let number = |value: String, width: f32| {
        row().w(width).justify_end().child(text(value).font(figures).color(c.text_faint))
    };
    row()
        .items_center()
        .children(icons)
        .child(number(threads.to_string(), 40.0))
        .child(number(import::age(app, last_active_at), 36.0))
}

fn path(app: &App, value: &str) -> El {
    let (parent, name) = import::split_path(value);
    let c = &app.colors;
    let part = |value: &str| text(value).font(font::MONO.lh(20.0)).color(c.text_faint);
    row()
        .grow(1.0)
        .min_w(0.0)
        .child(part(parent).shrink().min_w(0.0).truncate())
        .child(part(name).color(c.text_muted))
}

fn folder(app: &App, it: &Candidate, label: Option<&str>, selected: &HashSet<String>) -> El {
    let c = &app.colors;
    let key = format!("folder-{}", it.path);
    let paths = vec![it.path.clone()];
    let box_ = check(app, format!("check-{}", it.path), label.unwrap_or(&it.path), paths, selected);
    let name =
        label.map(|label| text(label).font(font::ROW_MEDIUM).color(c.text).max_w(240.0).truncate());
    // Under its repository a folder's agents are already in the row above.
    let sources = it.sources.iter().filter(|_| label.is_some()).map(String::as_str).collect();
    line(app, key).child(box_).children(name).child(path(app, &it.path)).child(meta(
        app,
        &sources,
        it.thread_count,
        it.last_active_at.as_deref(),
    ))
}

/// The name and chevron of a group that opens in place.
fn fold(
    app: &App,
    key: String,
    label: &str,
    open: bool,
    toggle: impl Fn(&mut App) + 'static,
) -> El {
    let c = &app.colors;
    row()
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .role("button")
        .label(label)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .radius(4.0)
        .focus_ring(1.5, 0.0, c.focus)
        .child(text(label).font(font::ROW_MEDIUM).color(c.text).truncate())
        .child(disclosure_chevron(app, open, 14.0))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            toggle(app);
            tx.animated();
        })
}

fn repository(app: &App, group: &Group, selected: &HashSet<String>) -> El {
    let open = !app.get::<Welcome>().import.closed_groups.contains(&group.key);
    let paths = group.candidates.iter().map(|it| it.path.clone()).collect();
    let box_ = check(app, format!("check-{}", group.key), &group.label, paths, selected);
    let key = group.key.clone();
    let name = fold(app, format!("fold-{key}"), &group.label, open, move |app| {
        let closed = &mut app.get_mut::<Welcome>().import.closed_groups;
        if !closed.remove(&key) {
            closed.insert(key.clone());
        }
    });
    let sources = group.candidates.iter().flat_map(|it| &it.sources).map(String::as_str).collect();
    let header = line(app, format!("group-{}", group.key)).child(box_).child(name).child(meta(
        app,
        &sources,
        group.threads,
        group.last_active_at.as_deref(),
    ));
    let folders = group.candidates.iter().map(|it| folder(app, it, None, selected));
    let folders = col().w_full().pl(24.0).gap(2.0).children(folders);
    col().w_full().child(header).child(motion::expand(format!("in-{}", group.key), open, folders))
}

fn other_folders(app: &App, other: Vec<Candidate>, selected: &HashSet<String>) -> El {
    let open = app.get::<Welcome>().import.other_open;
    let label = t(app, "Other folders", &[]);
    let paths = other.iter().map(|it| it.path.clone()).collect();
    let box_ = check(app, "check-other".into(), &label, paths, selected);
    let name = fold(app, "fold-other".into(), &label, open, |app| {
        let import = &mut app.get_mut::<Welcome>().import;
        import.other_open = !import.other_open;
    });
    let words = "{count, plural, one {{count} folder} other {{count} folders}}";
    let total = muted(app, t(app, words, &[("count", count(other.len()))]));
    let header = line(app, "group-other".into()).child(box_).child(name).child(total);
    let folders = col().w_full().pl(24.0).gap(2.0);
    let folders = folders.children(other.iter().map(|it| folder(app, it, None, selected)));
    col().w_full().child(header).child(motion::expand("in-other", open, folders))
}
