//! How much the agent may do without asking.

use rune::{El, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::RuntimeMode;
use t3_ui::{Icon, Popover, font, icon, motion};

use crate::choice::{Situation, State, ceiling, limits_key, pick_mode};
use crate::rules::is_above;

pub const MENU: &str = "composer-permissions";

fn look(mode: RuntimeMode) -> (Icon, &'static str, &'static str) {
    match mode {
        RuntimeMode::ApprovalRequired => {
            (Icon::Lock, "Supervised", "Ask before commands and file changes.")
        }
        RuntimeMode::AutoAcceptEdits => {
            (Icon::PenLine, "Auto-accept edits", "Auto-approve edits, ask before other actions.")
        }
        RuntimeMode::Auto => (
            Icon::ShieldCheck,
            "Auto",
            "Supported providers approve routine actions; others still ask.",
        ),
        _ => (Icon::ShieldOff, "Full access", "Allow commands and edits without prompts."),
    }
}

pub fn name(app: &App, mode: RuntimeMode) -> String {
    t(app, look(mode).1, &[])
}

/// Why the organization or the agent's own settings rule a mode out.
fn refused(app: &App, thread: &ThreadRef, now: &Situation, mode: RuntimeMode) -> Option<String> {
    if let Some((organization, highest)) = ceiling(app, &thread.environment) {
        if is_above(mode, highest) {
            let text = match highest {
                RuntimeMode::ApprovalRequired => "{organization} limits threads to Supervised.",
                RuntimeMode::AutoAcceptEdits => {
                    "{organization} limits threads to Auto-accept edits."
                }
                RuntimeMode::Auto => "{organization} limits threads to Auto.",
                _ => "{organization} limits threads to Full access.",
            };
            return Some(t(app, text, &[("organization", organization.as_str().into())]));
        }
    }
    let limits = app.get::<State>().mode_limits.get(&limits_key(app, thread, now)?)?;
    let limit = limits.iter().find(|limit| limit.mode == mode)?;
    let text = match limit.reason.as_str() {
        "managed-settings" => "Your organization's Claude settings turn auto mode off.",
        "user-settings" => "Your Claude settings turn auto mode off.",
        "project-settings" => "This project's Claude settings turn auto mode off.",
        _ => "Claude's settings turn auto mode off.",
    };
    Some(t(app, text, &[]))
}

/// The button at the end of the picker's footer, with its popup.
pub fn menu(app: &App, thread: &ThreadRef, now: &Situation) -> El {
    let c = &app.colors;
    let mode = now.mode(app, &thread.environment);
    let name = name(app, mode);
    let ink = if t3_ui::is_open(app, MENU) { c.text } else { c.text_muted };
    let trigger = row()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.row_highlight)
        .hover_group()
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .press_on_return()
        .label(t(app, "Permissions: {mode}", &[("mode", name.as_str().into())]))
        .child(icon(look(mode).0, 14.0).color(ink).group_color(c.text))
        .child(text(name).font(font::SMALL).color(ink).group_color(c.text))
        .child(icon(Icon::ChevronUp, 12.0).color(ink).group_color(c.text));
    Popover::new(MENU)
        .label(t(app, "Permissions", &[]))
        .placement(Placement::TopEnd)
        .padding(12.0)
        .width(288.0)
        .build(app, trigger, || section(app, thread, now, mode))
}

fn section(app: &App, thread: &ThreadRef, now: &Situation, mode: RuntimeMode) -> El {
    let c = &app.colors;
    let segments = now.modes().into_iter().map(|it| {
        let (mark, label, _) = look(it);
        let label = t(app, label, &[]);
        let is_on = it == mode;
        let segment = row()
            .key(format!("permission:{}", it.as_str()))
            .grow(1.0)
            .h(28.0)
            .center()
            .radius(6.0)
            .role("radio")
            .label(label.clone())
            .checked(is_on)
            .focus_selected(is_on)
            .focus_ring(1.5, -1.5, c.focus)
            .focusable(true)
            .press_on_return()
            .children(is_on.then(|| {
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(6.0)
                    .fill(c.border)
                    .matched("permission-selection")
                    .matched_motion(motion::CONTROL)
                    .matched_in_place()
                    .a11y_hidden()
            }))
            .child(icon(mark, 15.0).color(if is_on { c.text } else { c.text_muted }));
        if let Some(reason) = refused(app, thread, now, it).filter(|_| !is_on) {
            return segment.help(reason).aria_disabled(true).opacity(0.5);
        }
        let thread = thread.clone();
        let segment = if is_on { segment.autofocus() } else { segment };
        segment.help(label).on_press(move |app: &mut App, tx: &mut Tx| {
            pick_mode(app, &thread, it);
            tx.animated();
        })
    });
    let (_, label, description) = look(mode);
    // Two lines are kept for the description, so the popup holds its size between modes.
    let about =
        col().w_full().child(text(t(app, label, &[])).font(font::ROW_MEDIUM).color(c.text)).child(
            text(t(app, description, &[]))
                .font(font::SMALL)
                .color(c.text_muted)
                .wrap()
                .min_h(font::SMALL.line_px() * 2.0),
        );
    let caption = text(t(app, "Permissions", &[])).font(font::SMALL_MEDIUM).color(c.text_muted);
    let track = row()
        .w_full()
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .fill(c.raised)
        .role("radiogroup")
        .focus_group()
        .label(t(app, "Permissions", &[]))
        .children(segments);
    col().w_full().gap(10.0).child(caption).child(track).child(about)
}

/// Says the mode beside the model while it is not the usual one.
pub fn chip(app: &App, thread: &ThreadRef, now: &Situation) -> Option<El> {
    let mode = now.mode(app, &thread.environment);
    if mode == now.usual_mode(app, &thread.environment) {
        return None;
    }
    let of = thread.clone();
    let label = name(app, mode);
    let help = t(app, "Permissions: {mode}", &[("mode", label.as_str().into())]);
    let chip = crate::control::button(app)
        .key("composer-permissions-chip")
        .label(help.clone())
        .help(help)
        .help_keys(t3_prefs::keys::keycaps(app, "composer.mode"))
        .child(crate::control::dim(app, app.colors.text_muted, icon(look(mode).0, 15.0)))
        .child(crate::control::dim(app, app.colors.text_muted, text(label).font(font::BODY_MEDIUM)))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            crate::control::open_permissions(app, tx, &of);
        });
    Some(chip)
}
