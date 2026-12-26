//! The button for what a pull request needs next: approve, resolve, ready, merge.

use rune::El;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Tone, status_line};

use super::{Scene, stack, state_mark};
use crate::actions::{self, APPROVE, method_label, press_twice};
use crate::logic::{self, Approval, Primary};
use crate::state;
use crate::wire::*;
use crate::{handoff, prompt};

/// What a button says at rest, asking, and working.
pub struct Words {
    pub rest: String,
    pub ask: &'static str,
    pub busy: &'static str,
}

/// A button that asks before it acts, in place.
pub fn twice(
    scene: &Scene,
    id: &'static str,
    words: Words,
    busy: bool,
    run: impl Fn(&mut t3_core::App, &mut rune::Tx, &state::Key) + Clone + 'static,
) -> Button {
    let armed = scene.pr.is_armed(id);
    let label = match (busy, armed) {
        (true, _) => scene.t(words.busy),
        (_, true) => scene.t(words.ask),
        _ => words.rest,
    };
    Button::new(label)
        .key(format!("pr-{id}"))
        .size(ButtonSize::Sm)
        .busy(busy)
        .pressed(armed)
        .on_press(scene.on(move |app, tx, key| {
            let (run, to) = (run.clone(), key.clone());
            press_twice(app, tx, key, id, move |app, tx| run(app, tx, &to));
        }))
}

pub fn approve(scene: &Scene) -> Option<El> {
    if scene.pr.is_stale() || (scene.narrow && scene.pr.condensed) {
        return None;
    }
    match logic::approval(scene.detail, scene.pr.activity.get())? {
        Approval::Given if scene.narrow => None,
        Approval::Given => {
            Some(status_line(scene.app, Icon::Check, scene.t("You approved"), Tone::Success))
        }
        Approval::Offer => {
            let words =
                Words { rest: scene.t("Approve"), ask: "Confirm approve?", busy: "Approving..." };
            let mut button =
                twice(scene, "approve", words, scene.pr.is_busy(APPROVE), actions::approve)
                    .kind(ButtonKind::Outline);
            if scene.detail.viewer_permissions.approval_advisory {
                button = button.tooltip(scene.t("Without write access, your approval is visible but doesn't count toward required reviews."));
            }
            Some(button.build(scene.app))
        }
    }
}

/// A pull request in a stack merges with the layers below it, so a merge waits until that is known.
pub fn blocked_by_stack(scene: &Scene) -> Option<&'static str> {
    let capabilities = &scene.detail.capabilities;
    if !capabilities.stack_actions {
        return None;
    }
    let stack = &scene.pr.stack;
    match stack.get() {
        Some(_) => None,
        None if stack.error.is_some() => Some("Couldn't check stack membership"),
        None => Some("Checking stack membership\u{2026}"),
    }
}

pub fn primary(scene: &Scene) -> Option<El> {
    let (app, detail, pr) = (scene.app, scene.detail, scene.pr);
    let method = actions::merge_method(app, scene.key).unwrap_or_default();
    let shown = logic::primary(detail)?;
    if matches!(shown, Primary::Merge | Primary::AutoMerge) && stack::owns_merge(scene) {
        return stack::lead(scene);
    }
    let unresolved = shown == Primary::Merge && detail.unresolved_threads_block_merge;
    let blocked = blocked_by_stack(scene)
        .or_else(|| unresolved.then_some("Resolve all threads before merging"));
    let block = |button: Button| match blocked {
        Some(reason) => button.disabled(true).tooltip(scene.t(reason)),
        None => button,
    };
    Some(match shown {
        Primary::Merged | Primary::Closed => {
            let (mark, tone, label) = state_mark(app, detail.state, detail.is_draft);
            rune::row()
                .key("pr-settled")
                .h(24.0)
                .px(8.0)
                .gap(5.0)
                .items_center()
                .radius(8.0)
                .fill(tone.alpha(0.12))
                .transition(t3_ui::motion::pop())
                .child(t3_ui::icon(mark, 13.0).color(tone))
                .child(rune::text(scene.t(label)).font(t3_ui::font::SMALL_MEDIUM).color(tone))
        }
        Primary::Resolve => Button::new(scene.t("Resolve conflicts"))
            .key("pr-resolve-conflicts")
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::Sm)
            .busy(app.get::<state::Panels>().handing_off)
            .on_press(scene.on(|app, tx, key| {
                handoff::hand_off(app, tx, key, prompt::resolve_conflicts);
            }))
            .build(app),
        Primary::Ready => Button::new(scene.t("Ready for review"))
            .key("pr-ready")
            .primary()
            .size(ButtonSize::Sm)
            .busy(pr.is_busy(Action::Ready.as_str()))
            .on_press(scene.on(|app, tx, key| actions::run(app, tx, key, Action::Ready)))
            .build(app),
        Primary::Armed => {
            let label = queue_label(scene);
            status_line(app, Icon::Clock, label.clone(), Tone::Info).help(t(
                app,
                "{label}: the host will merge this on its own once its requirements are met",
                &[("label", label.as_str().into())],
            ))
        }
        Primary::AutoMerge => {
            let words = Words {
                rest: scene.t("Auto-merge"),
                ask: "Confirm auto-merge?",
                busy: "Enabling...",
            };
            let action = Action::EnableAutoMerge;
            let button = twice(
                scene,
                "auto-merge",
                words,
                pr.is_busy(action.as_str()),
                move |app, tx, key| {
                    actions::run(app, tx, key, action);
                },
            );
            block(button.primary()).build(app)
        }
        Primary::Merge => {
            let words = Words {
                rest: scene.t(method_label(method)),
                ask: "Confirm merge?",
                busy: "Merging...",
            };
            let action = Action::Merge;
            let button =
                twice(scene, "merge", words, pr.is_busy(action.as_str()), move |app, tx, key| {
                    actions::run(app, tx, key, action);
                });
            block(button.primary()).build(app)
        }
    })
}

/// How the host will merge this by itself: "Auto-merge (squash and merge)" or its place in line.
pub fn queue_label(scene: &Scene) -> String {
    if let Some(queue) = &scene.detail.merge_queue {
        let state = scene.t(match queue.state {
            QueueState::AwaitingChecks => "awaiting checks",
            QueueState::Mergeable => "ready to merge",
            QueueState::Unmergeable => "cannot merge",
            QueueState::Locked => "locked",
            QueueState::Queued | QueueState::Unknown => "waiting",
        });
        return match queue.position {
            Some(position) => t(
                scene.app,
                "Queued (#{position}, {state})",
                &[("position", i64::from(position).into()), ("state", state.as_str().into())],
            ),
            None => t(scene.app, "Queued ({state})", &[("state", state.as_str().into())]),
        };
    }
    scene.t(match scene.detail.auto_merge_method {
        Some(MergeMethod::Merge) => "Auto-merge (merge)",
        Some(MergeMethod::Squash) => "Auto-merge (squash and merge)",
        Some(MergeMethod::Rebase) => "Auto-merge (rebase and merge)",
        Some(MergeMethod::FastForward) => "Auto-merge (fast-forward merge)",
        _ => "Auto-merge",
    })
}
