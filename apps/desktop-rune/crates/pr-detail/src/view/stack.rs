//! Pull requests built on one another: where this one sits, and merging or rebasing them together.

use rune::{El, Tx, row, text};
use t3_core::App;
use t3_core::intent::{OpenPanel, Panel};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, confirm, font, icon, menu};

use super::{Scene, state_mark};
use crate::ShowPullRequest;
use crate::actions::{self, STACK, StackStep, method_label};
use crate::logic::{self, ChecksState, checks_state};
use crate::state::{self, Key};
use crate::wire::*;

fn stack<'a>(scene: &Scene<'a>) -> Option<&'a Stack> {
    scene.pr.stack.get()?.as_ref().filter(|stack| stack.layers.len() > 1)
}

/// The host merges stacks as one, and this pull request is in one.
pub fn owns_merge(scene: &Scene) -> bool {
    scene.detail.capabilities.stack_actions && stack(scene).is_some()
}

struct Allowed {
    merge: bool,
    auto_merge: bool,
    cancel: bool,
    rebase: bool,
}

fn allowed(scene: &Scene) -> Allowed {
    let (detail, has) = (scene.detail, &scene.detail.capabilities);
    let queued = detail.merge_queue.is_some();
    let can = |action| logic::can(detail, action);
    let armed = has.stack_auto_merge && detail.auto_merge_enabled == Some(true);
    Allowed {
        merge: !queued && !armed && has.stack_actions && can(Action::Merge),
        auto_merge: !queued && !armed && has.stack_auto_merge && can(Action::EnableAutoMerge),
        cancel: !queued && armed && can(Action::DisableAutoMerge),
        rebase: has.stack_actions && detail.viewer_permissions.stack_rebase,
    }
}

pub fn button(scene: &Scene) -> Option<El> {
    let (app, stack) = (scene.app, stack(scene)?);
    let number = scene.detail.number;
    let position = stack.layers.iter().position(|layer| layer.number == number)? + 1;
    let size = stack.layers.len();
    let failed = scene.pr.stack.error.is_some();
    let label = t(
        app,
        "View stack #{number}, layer {position} of {size}",
        &[
            ("number", (stack.number as i64).into()),
            ("position", (position as i64).into()),
            ("size", (size as i64).into()),
        ],
    );
    let mut trigger = Button::new(format!("{position}/{size}"))
        .key("pr-stack-trigger")
        .lead(Icon::Layers)
        .size(ButtonSize::Sm)
        .kind(ButtonKind::GhostMuted)
        .tooltip(label);
    if failed {
        trigger = trigger.trail(Icon::TriangleAlert);
    }
    let allowed = allowed(scene);
    Some(menu(app, "pr-stack", trigger.build(app), |menu| {
        let title = t(app, "Stack #{number}", &[("number", (stack.number as i64).into())]);
        let mut menu = menu.min_width(280.0).max_width(380.0).label(title);
        if failed {
            let retry = scene.on(state::refresh);
            menu = menu.item(
                MenuItem::new(scene.t("Retry stack refresh"))
                    .icon(Icon::RefreshCw)
                    .on_select(retry),
            );
        }
        menu = menu.items(stack.layers.iter().rev().map(|layer| layer_item(scene, stack, layer)));
        let base = row()
            .px(8.0)
            .h(24.0)
            .gap(8.0)
            .items_center()
            .child(icon(Icon::CornerDownRight, 13.0).color(app.colors.text_faint))
            .child(text(stack.base.clone()).font(font::MONO).color(app.colors.text_faint));
        menu = menu.custom(base);
        let steps = steps(scene, stack, &allowed);
        if steps.is_empty() {
            return menu;
        }
        menu = menu.separator().items(steps);
        let (layers, _) = logic::merge_scope(stack, number);
        if layers.iter().any(|layer| layer.state != State::Open || layer.is_draft) {
            let words = "Every layer being merged must be open and ready for review.";
            menu = menu.custom(super::menu::note(scene, words));
        }
        menu
    }))
}

fn layer_item(scene: &Scene, stack: &Stack, layer: &Layer) -> MenuItem {
    let current = layer.number == scene.detail.number;
    let (mark, tone, _) = state_mark(scene.app, layer.state, layer.is_draft);
    let title = layer.title.clone().filter(|title| !title.is_empty());
    let item = MenuItem::new(title.unwrap_or_else(|| layer.head_branch.clone()))
        .key(format!("layer-{}", layer.number))
        .lead(icon(mark, 14.0).color(tone))
        .detail(format!("#{}", layer.number));
    if current {
        return item.checked(true);
    }
    // Layers live in one repository, so their addresses differ only in the number.
    let own = format!("/{}", scene.detail.number);
    let url = scene.detail.url.trim_end_matches('/').strip_suffix(own.as_str());
    let url = url.map(|base| format!("{base}/{}", layer.number)).unwrap_or(stack.url.clone());
    item.on_select(scene.on(move |app, tx, key| show(app, tx, key, &url)))
}

/// Shows another layer where this one is: beside the thread, or on the page.
fn show(app: &mut App, tx: &mut Tx, key: &Key, url: &str) {
    let (environment, url) = (key.environment.clone(), url.to_owned());
    match crate::handoff::beside(app, key) {
        Some(thread) => {
            app.emit(tx, OpenPanel { thread, panel: Panel::PullRequest { environment, url } });
        }
        None => app.emit(tx, ShowPullRequest { environment, url }),
    }
}

fn steps(scene: &Scene, stack: &Stack, allowed: &Allowed) -> Vec<MenuItem> {
    let (layers, ready) = logic::merge_scope(stack, scene.detail.number);
    let count = [("count", (layers.len() as i64).into())];
    let idle = !scene.pr.is_busy(STACK) && !scene.pr.is_stale() && !scene.pr.stack.loading;
    let ask = |label: String, icon: Icon, step: StackStep, ready: bool| {
        MenuItem::new(label)
            .icon(icon)
            .disabled(!ready || !idle)
            .on_select(scene.on(move |app, tx, key| ask(app, tx, key, step)))
    };
    let mut items = Vec::new();
    if allowed.merge {
        let label = t(scene.app, "Merge stack ({count})", &count);
        items.push(ask(label, Icon::GitMerge, StackStep::Merge, ready));
    }
    if allowed.auto_merge {
        let label = t(scene.app, "Auto-merge stack ({count})", &count);
        items.push(ask(label, Icon::Clock, StackStep::AutoMerge, ready));
    }
    if allowed.cancel {
        let number = scene.detail.number;
        items.push(
            MenuItem::new(scene.t("Cancel stack auto-merge"))
                .icon(Icon::X)
                .disabled(scene.pr.is_busy(STACK))
                .on_select(scene.on(move |app, tx, key| {
                    let step = StackStep::CancelAutoMerge;
                    actions::run_on_stack(app, tx, key, step, number, Vec::new());
                })),
        );
    }
    if allowed.rebase {
        let unmerged = unmerged(stack);
        let open = unmerged.iter().all(|it| it.state == State::Open && it.head_sha.is_some());
        let ready = open && !unmerged.is_empty();
        items.push(ask(scene.t("Rebase stack"), Icon::RefreshCw, StackStep::Rebase, ready));
    }
    items
}

fn unmerged(stack: &Stack) -> Vec<&Layer> {
    stack.layers.iter().filter(|layer| layer.state != State::Merged).collect()
}

/// Takes the place of the merge button for a pull request in a stack.
pub fn lead(scene: &Scene) -> Option<El> {
    let stack = stack(scene)?;
    let allowed = allowed(scene);
    let (layers, ready) = logic::merge_scope(stack, scene.detail.number);
    let waits = !matches!(checks_state(&scene.detail.checks), None | Some(ChecksState::Passing));
    let (label, step) = if allowed.auto_merge && waits {
        ("Auto-merge stack ({count})", StackStep::AutoMerge)
    } else if allowed.merge {
        ("Merge stack ({count})", StackStep::Merge)
    } else {
        return None;
    };
    let busy = scene.pr.is_busy(STACK);
    let button = Button::new(t(scene.app, label, &[("count", (layers.len() as i64).into())]))
        .key("pr-stack-lead")
        .primary()
        .size(ButtonSize::Sm)
        .busy(busy)
        .disabled(!ready || scene.pr.is_stale() || scene.pr.stack.loading)
        .on_press(scene.on(move |app, tx, key| ask(app, tx, key, step)));
    Some(button.build(scene.app))
}

/// Says which pull requests are about to change before anything does.
fn ask(app: &mut App, tx: &mut Tx, key: &Key, step: StackStep) {
    let method = actions::merge_method(app, key).unwrap_or_default();
    let Some(pr) = state::pr(app, key) else { return };
    let (Some(detail), Some(Some(stack))) = (pr.detail.get(), pr.stack.get()) else { return };
    let rebase = step == StackStep::Rebase;
    let layers = if rebase { unmerged(stack) } else { logic::merge_scope(stack, detail.number).0 };
    let heads: Vec<(u64, String)> =
        layers.iter().filter_map(|it| Some((it.number, it.head_sha.clone()?))).collect();
    let target = match stack.layers.last() {
        Some(top) if rebase => top.number,
        _ => detail.number,
    };
    let count = layers.len() as i64;
    let mut lines: Vec<String> = Vec::new();
    for layer in layers.iter().rev() {
        let title = layer.title.clone().filter(|title| !title.is_empty());
        lines.push(format!(
            "#{} {}",
            layer.number,
            title.unwrap_or_else(|| layer.head_branch.clone())
        ));
    }
    let method = t(app, method_label(method), &[]).to_lowercase();
    let args = [
        ("count", count.into()),
        ("number", (detail.number as i64).into()),
        ("base", stack.base.as_str().into()),
        ("method", method.as_str().into()),
        ("host", pr.forge().label().into()),
    ];
    let (title, body, action) = match step {
        StackStep::Rebase => (
            "Rebase {count, plural, one {{count} pull request} other {{count} pull requests}}?",
            "Rebase the remote branches from bottom to top onto {base}. This rewrites branch history and may restart checks. If a layer fails, earlier updates remain.",
            "Rebase stack",
        ),
        StackStep::AutoMerge => (
            "Auto-merge {count, plural, one {{count} pull request} other {{count} pull requests}}?",
            "Merge #{number} and its unmerged layers below into {base} using {method} once every one of them meets the requirements on {host}. This may happen immediately.",
            "Enable auto-merge",
        ),
        StackStep::Merge | StackStep::CancelAutoMerge => (
            "Merge {count, plural, one {{count} pull request} other {{count} pull requests}}?",
            "Merge #{number} and its unmerged layers below into {base} using {method}. {host} checks their rules before merging or queueing them and rebases the remaining stack after merging.",
            "Merge stack",
        ),
    };
    let body = format!("{}\n\n{}", t(app, body, &args), lines.join("\n"));
    let action = t(app, action, &[]);
    let question = Confirm::new(t(app, title, &args)).body(body).action(action);
    let key = key.clone();
    let question = question.on_confirm(move |app, tx| {
        actions::run_on_stack(app, tx, &key, step, target, heads.clone());
    });
    confirm(app, tx, question);
}
