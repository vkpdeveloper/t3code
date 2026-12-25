//! Files the forge keeps with a pull request: written pages and HTML, for the commit on screen.

use rune::{Cx, El, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Empty, Icon, disclosure_chevron, error_state, font, icon,
    motion, open_link,
};

use super::{PAD, Scene, faint, muted, prose};
use crate::state;
use crate::wire::Artifact;

pub fn tab(scene: &Scene, cx: &mut Cx<App>) -> El {
    let artifacts = &scene.pr.artifacts;
    let page = artifacts.page;
    let failure = artifacts.list.error.as_ref().map(|failure| {
        error_state(
            scene.app,
            scene.t("Could not load artifacts"),
            failure.text.clone(),
            scene.on(state::load_artifacts),
        )
    });
    let list = artifacts.list.get();
    if list.is_none() && failure.is_none() {
        return ghost(scene, &[190.0, 260.0, 160.0]).px(PAD).pt(16.0);
    }
    let items = list.map_or(&[][..], |list| &list.items);
    if failure.is_none() && items.is_empty() && page == 1 {
        return Empty::new(scene.t("No artifacts for this revision"))
            .icon(Icon::PackageOpen)
            .build(scene.app);
    }
    let rows: Vec<El> = items.iter().map(|item| artifact(scene, cx, item)).collect();
    let more = list.is_some_and(|list| list.has_next_page);
    let turn = |label: &str, to: u32, enabled: bool| {
        Button::new(scene.t(label))
            .key(format!("pr-artifacts-{label}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(!enabled)
            .on_press(scene.on(move |app, tx, key| state::turn_artifacts(app, tx, key, to)))
            .build(scene.app)
    };
    let pages = (page > 1 || more).then(|| {
        row()
            .key("pr-artifacts-pages")
            .w_full()
            .py(12.0)
            .justify_between()
            .child(turn("Previous", page.saturating_sub(1), page > 1))
            .child(turn("Next", page + 1, more))
    });
    col()
        .w_full()
        .max_w(880.0)
        .px(PAD)
        .pt(4.0)
        .pb(64.0)
        .children(failure)
        .children(rows)
        .children(pages)
}

fn artifact(scene: &Scene, cx: &mut Cx<App>, item: &Artifact) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let number = item.number;
    let opens = item.markdown.is_some() || item.html_updated_at.is_some();
    let open = opens && scene.pr.artifacts.open == Some(number);
    let url = scene.forge.artifacts_url(&scene.detail.url).map(|url| format!("{url}/{number}"));
    let visit = move |app: &mut App, tx: &mut rune::Tx| {
        if let Some(url) = &url {
            open_link(app, tx, url);
        }
    };
    let glyph = if item.html_updated_at.is_some() { Icon::CodeXml } else { Icon::FileText };
    let author = item.author.as_ref().map(|author| faint(app, format!("@{author}")).truncate());
    let commit = item.commit_sha.as_ref().map(|sha| {
        let short: String = sha.chars().take(7).collect();
        text(short).font(font::MONO).color(c.text_faint).nowrap()
    });
    let about = (author.is_some() || commit.is_some())
        .then(|| row().gap(8.0).items_center().children(author).children(commit));
    let end = if opens {
        disclosure_chevron(app, open, 14.0)
    } else {
        icon(Icon::ExternalLink, 14.0).color(c.text_faint)
    };
    let line = row()
        .key(format!("pr-artifact-{number}"))
        .w_full()
        .min_h(48.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .role(if opens { "button" } else { "link" })
        .label(item.name.clone())
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .child(icon(glyph, 16.0).color(c.text_muted))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(item.name.clone()).font(font::ROW_MEDIUM).color(c.text).wrap())
                .children(about),
        )
        .child(end);
    let line = if opens {
        line.expanded(open)
            .on_press(scene.on(move |app, tx, key| state::open_artifact(app, tx, key, number)))
    } else {
        line.on_press(visit.clone())
    };
    let content = if open {
        let host = scene.forge.label();
        let visit = Button::new(t(app, "Open on {host}", &[("host", host.into())]))
            .key(format!("pr-artifact-{number}-visit"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .lead(Icon::ExternalLink)
            .on_press(visit)
            .build(app)
            .ml(-8.0);
        let words = item
            .markdown
            .as_ref()
            .map(|words| prose(scene, cx, &format!("pr-artifact-{number}-md"), words));
        let html = item.html_updated_at.is_some().then(|| source(scene, cx, number));
        col()
            .w_full()
            .pt(4.0)
            .pb(12.0)
            .gap(10.0)
            .children(words)
            .children(html)
            .child(row().child(visit))
    } else {
        el().w_full()
    };
    let body = motion::expand(format!("pr-artifact-{number}-body"), open, content);
    col()
        .key(format!("pr-artifact-{number}-row"))
        .w_full()
        .py(2.0)
        .child(line)
        .child(body)
        .child(el().w_full().h(1.0).mt(2.0).fill(c.hairline))
}

/// Where the words will be while they load. It holds still.
fn ghost(scene: &Scene, widths: &[f32]) -> El {
    let fill = scene.app.colors.row_highlight;
    let bars =
        widths.iter().map(|width| el().h(12.0).w(*width).max_w_full().radius(4.0).fill(fill));
    col()
        .key("pr-artifacts-ghost")
        .role("status")
        .label(scene.t("Loading\u{2026}"))
        .w_full()
        .gap(12.0)
        .py(6.0)
        .children(bars)
}

/// What the HTML says. It is somebody else's page, so it is shown and never run.
fn source(scene: &Scene, cx: &mut Cx<App>, number: u64) -> El {
    let html = &scene.pr.artifacts.html;
    if let Some(answer) = html.get() {
        return match &answer.html {
            Some(html) => {
                let fence = "`".repeat(longest_run(html).max(2) + 1);
                let words = format!("{fence}html\n{html}\n{fence}");
                prose(scene, cx, &format!("pr-artifact-{number}-html"), &words)
            }
            None => muted(scene.app, scene.t("Preview unavailable")),
        };
    }
    match &html.error {
        Some(failure) => muted(scene.app, failure.text.clone()).wrap(),
        None => ghost(scene, &[220.0, 300.0]),
    }
}

/// The most backticks in a row.
fn longest_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}
