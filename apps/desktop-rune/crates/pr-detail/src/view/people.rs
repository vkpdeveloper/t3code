//! Who reviews, which labels it has, and the lists that change them.

use rune::{Color, El, ScrollSpec, Tx, col, el, row, text};
use t3_core::App;
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Placement, Popover, Tone, font, icon,
    label_badge, rgb, search_input,
};

use super::{Scene, faint, muted};
use crate::logic::{self, Freshness, Outcome, Reviewer};
use crate::picks::{self, candidate_name};
use crate::state::{self, Key, Picker, PickerKind};
use crate::wire::*;

const LABEL_WIDTH: f32 = 88.0;

fn meta(scene: &Scene, mark: Icon, label: &str, content: El, picker: Option<El>) -> El {
    let c = &scene.app.colors;
    if scene.wide() {
        let name = text(scene.t(label)).font(font::SMALL_MEDIUM).color(c.text_muted);
        let head = row().w_full().h(24.0).items_center().child(name).child(el().grow(1.0));
        return col().w_full().gap(6.0).child(head.children(picker)).child(content.w_full());
    }
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(
            row()
                .w(LABEL_WIDTH)
                .h(24.0)
                .gap(6.0)
                .items_center()
                .child(icon(mark, 13.0).color(c.text_faint))
                .child(muted(scene.app, scene.t(label))),
        )
        .child(content.children(picker).grow(1.0).shrink().min_w(0.0))
}

fn line() -> El {
    row().flex_wrap().gaps(4.0, 6.0).min_h(24.0).items_center()
}

pub fn outcome_tone(outcome: Outcome) -> (Icon, Tone) {
    match outcome {
        Outcome::Approved => (Icon::Check, Tone::Success),
        Outcome::ChangesRequested => (Icon::X, Tone::Error),
        Outcome::Dismissed => (Icon::CircleSlash, Tone::Neutral),
    }
}

pub fn outcome_label(outcome: Outcome, freshness: Freshness) -> &'static str {
    match (outcome, freshness) {
        (Outcome::Approved, Freshness::Current) => "Approved",
        (Outcome::Approved, Freshness::Outdated) => "Approved earlier changes",
        (Outcome::Approved, Freshness::Historical) => "Previously approved",
        (Outcome::ChangesRequested, _) => "Changes requested",
        (Outcome::Dismissed, _) => "Review dismissed",
    }
}

pub fn decision(scene: &Scene) -> Option<El> {
    let (mark, tone, label) = match scene.detail.review_decision? {
        ReviewDecision::Approved => (Icon::CircleCheck, Tone::Success, "Approved"),
        ReviewDecision::ChangesRequested => (Icon::CircleX, Tone::Error, "Changes requested"),
        ReviewDecision::ReviewRequired => (Icon::CircleDashed, Tone::Warning, "Awaiting review"),
        ReviewDecision::Unknown => return None,
    };
    let ink = tone.color(scene.app);
    Some(
        row()
            .gap(4.0)
            .items_center()
            .child(icon(mark, 13.0).color(ink))
            .child(text(scene.t(label)).font(font::SMALL).color(ink).nowrap()),
    )
}

pub fn reviewers(scene: &Scene) -> El {
    let (app, detail, pr) = (scene.app, scene.detail, scene.pr);
    let people = logic::reviewers(detail, pr.activity.get());
    let nobody = (people.is_empty() && decision(scene).is_none()).then(|| {
        let waiting = pr.activity.loading && pr.activity.value.is_none();
        faint(app, if waiting { "\u{2026}".to_owned() } else { scene.t("None") })
    });
    let faces = (!people.is_empty()).then(|| {
        if scene.wide() {
            return col().w_full().children(people.iter().map(|person| named(scene, person)));
        }
        row().gap(4.0).items_center().children(people.iter().map(|person| reviewer(scene, person)))
    });
    let can = &detail.capabilities.reviewers;
    let picker = (can.request && can.list_candidates).then(|| {
        let allowed = detail.viewer_permissions.request_reviewers;
        let why = "Asking someone to review needs write access on this repository";
        let trigger = trigger(scene, "Request a review", Icon::UserPlus, allowed, why);
        list(scene, PickerKind::Reviewers, trigger)
    });
    // Beside a list of names and verdicts, the sum of them says nothing new.
    let sum = decision(scene).filter(|_| !scene.wide() || people.is_empty());
    let content = line().children(nobody).children(faces).children(sum);
    meta(scene, Icon::User, "Reviewers", content, picker)
}

/// A reviewer's line in the column at the side: the face, the name, and what they said.
fn named(scene: &Scene, person: &Reviewer) -> El {
    let app = scene.app;
    let said = person.outcome.map(|outcome| {
        let label = scene.t(outcome_label(outcome, person.freshness));
        faint(app, label.clone()).truncate().help_when_truncated(label).shrink().min_w(0.0)
    });
    let name = text(person.login.clone()).font(font::ROW).color(app.colors.text);
    row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .items_center()
        .child(reviewer(scene, person))
        .child(name.truncate().shrink().min_w(0.0))
        .child(el().grow(1.0))
        .children(said)
}

/// A face with the verdict on its corner.
fn reviewer(scene: &Scene, person: &Reviewer) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let said = person.outcome.map(|outcome| scene.t(outcome_label(outcome, person.freshness)));
    let words = match &said {
        Some(said) => format!("{}: {said}", person.login),
        None => person.login.clone(),
    };
    let badge = person.outcome.map(|outcome| {
        let (mark, tone) = outcome_tone(outcome);
        let fresh = person.freshness == Freshness::Current;
        let ink = if fresh { tone.color(app) } else { c.text_faint };
        row()
            .pin(None, None, Some(-3.0), Some(-3.0))
            .size(12.0, 12.0)
            .radius(6.0)
            .center()
            .fill(ink)
            .border(1.5, c.canvas)
            .child(icon(mark, 8.0).color(Color::BLACK))
            .transition(t3_ui::motion::pop())
    });
    el().key(format!("reviewer-{}", person.login))
        .size(22.0, 22.0)
        .role("img")
        .label(words.clone())
        .help(words)
        .transition(t3_ui::motion::pop())
        .child(t3_images::person(app, &person.login, person.avatar_url.as_deref(), 22.0))
        .children(badge)
}

pub fn labels(scene: &Scene) -> Option<El> {
    let (app, detail) = (scene.app, scene.detail);
    if detail.labels.is_empty() && !detail.capabilities.labels {
        return None;
    }
    let none = detail.labels.is_empty().then(|| faint(app, scene.t("None")));
    let chips = detail.labels.iter().map(|label| {
        label_badge(app, label.name.clone(), tint(app, label.color.as_deref()))
            .key(format!("label-{}", label.name))
            .max_w(192.0)
            .transition(t3_ui::motion::pop())
    });
    let picker = detail.capabilities.labels.then(|| {
        let allowed = detail.viewer_permissions.labels;
        let why = "Changing labels needs triage access on this repository";
        let trigger = trigger(scene, "Change labels", Icon::Pencil, allowed, why);
        list(scene, PickerKind::Labels, trigger)
    });
    Some(meta(scene, Icon::Tag, "Labels", line().children(none).children(chips), picker))
}

fn tint(app: &App, color: Option<&str>) -> Color {
    let hex = color.map(|color| color.trim_start_matches('#'));
    hex.and_then(|hex| u32::from_str_radix(hex, 16).ok()).map_or(app.colors.text_muted, rgb)
}

fn trigger(scene: &Scene, label: &str, icon: Icon, allowed: bool, why: &str) -> El {
    Button::icon(icon, scene.t(label))
        .key(format!("pr-pick-{label}"))
        .size(ButtonSize::Xs)
        .kind(ButtonKind::GhostMuted)
        .disabled(!allowed)
        .tooltip(scene.t(if allowed { label } else { why }))
        .build(scene.app)
}

fn list(scene: &Scene, kind: PickerKind, trigger: El) -> El {
    let app = scene.app;
    let (key, label) = match kind {
        PickerKind::Reviewers => ("pr-reviewers", "Request a review"),
        PickerKind::Labels => ("pr-labels", "Change labels"),
    };
    let busy = picks::is_picking(scene.pr, kind);
    let trigger = if busy { t3_ui::busy_mark(app, 14.0) } else { trigger };
    let popover = Popover::new(key)
        .label(scene.t(label))
        .placement(Placement::BottomStart)
        .padding(6.0)
        .width(280.0);
    popover.build(app, trigger, || {
        let picker = scene.pr.picker.as_ref().filter(|picker| picker.kind == kind);
        col()
            .key(format!("{key}-list"))
            .w_full()
            .gap(6.0)
            .min_h(120.0)
            .on_mount(scene.on(move |app, tx, key| picks::open_picker(app, tx, key, kind)))
            .on_unmount(scene.on(picks::close_picker))
            .children(picker.map(|picker| choices(scene, picker)))
    })
}

fn choices(scene: &Scene, picker: &Picker) -> El {
    let app = scene.app;
    let reviewers = picker.kind == PickerKind::Reviewers;
    let query = picker.search.text.trim().to_lowercase();
    let known = picker.candidates.get();
    let all = known.map_or(&[][..], |known| &known.candidates);
    let fits = |it: &&Candidate| {
        query.is_empty()
            || it.login.to_lowercase().contains(&query)
            || it.name.as_ref().is_some_and(|name| name.to_lowercase().contains(&query))
    };
    let shown: Vec<&Candidate> = all.iter().filter(fits).collect();
    let words = match (&picker.candidates.error, known) {
        (Some(_), None) if reviewers => Some("The people with access could not be read."),
        (Some(_), None) => Some("The labels could not be read."),
        (None, None) => Some("Loading..."),
        _ if !shown.is_empty() => None,
        _ if reviewers && all.is_empty() && query.is_empty() => {
            Some("Nobody else has access to this repository.")
        }
        _ if reviewers => Some("Nobody with access matches that."),
        _ if all.is_empty() => Some("This repository has no labels."),
        _ => Some("No label matches that."),
    };
    let searches = scene.detail.capabilities.reviewers.search_candidates && reviewers;
    let cut = known.is_some_and(|known| known.truncated).then_some(match (reviewers, searches) {
        (true, true) => "More people have access than are listed here. Search to find them.",
        (true, false) => {
            "More people have access than are listed here. Ask for the rest on the host."
        }
        _ => "This repository has more labels than are listed here. Apply the rest on the host.",
    });
    let (typed, asked) = (scene.key.clone(), scene.key.clone());
    let placeholder = if reviewers { "Search people with access" } else { "Search labels" };
    let field = search_input(&picker.search, scene.t(placeholder), FieldSize::Sm)
        .autofocus()
        .on_edit(move |app: &mut App| {
            let pr = state::pr_mut(app, &typed).expect("the list is on screen");
            &mut pr.picker.as_mut().expect("the list is on screen").search
        })
        .on_change(move |app: &mut App, tx: &mut Tx| {
            if searches {
                search_host(app, tx, &asked);
            }
        })
        .build(&app.kit);
    let rows = shown.iter().map(|candidate| choice(scene, picker, candidate));
    col()
        .w_full()
        .gap(6.0)
        .child(field)
        .children(words.map(|words| el().px(8.0).py(6.0).child(muted(app, scene.t(words)).wrap())))
        .child(
            col()
                .key("pr-pick-scroll")
                .w_full()
                .max_h(280.0)
                .scroll(ScrollSpec::default())
                .children(rows),
        )
        .children(cut.map(|cut| el().px(8.0).pb(4.0).child(faint(app, scene.t(cut)).wrap())))
}

/// Asks the host once typing rests.
fn search_host(app: &mut App, _: &mut Tx, key: &Key) {
    let picker = |app: &App, key: &Key| {
        let picker = state::pr(app, key)?.picker.as_ref()?;
        Some(picker.search.text.trim().to_owned())
    };
    let Some(typed) = picker(app, key) else { return };
    let key = key.clone();
    t3_ui::after(app, std::time::Duration::from_millis(250), move |app, tx| {
        if picker(app, &key).as_ref() == Some(&typed) {
            state::load_candidates(app, tx, &key, (!typed.is_empty()).then_some(typed));
        }
    });
}

fn choice(scene: &Scene, picker: &Picker, candidate: &Candidate) -> El {
    let (app, c) = (scene.app, &scene.app.colors);
    let name = candidate_name(candidate);
    let id = if candidate.id.is_empty() { name.clone() } else { candidate.id.clone() };
    let was = candidate.is_requested || candidate.is_applied;
    let on = picker.draft.get(&id).map_or(was, |(_, on)| *on);
    let lead = match picker.kind {
        PickerKind::Reviewers => {
            t3_images::person(app, &name, candidate.avatar_url.as_deref(), 18.0)
        }
        PickerKind::Labels => t3_ui::status_dot(tint(app, candidate.color.as_deref()), 10.0),
    };
    let about = match picker.kind {
        PickerKind::Reviewers if candidate.kind == "team" => Some(scene.t("team")),
        PickerKind::Reviewers => candidate.name.clone().filter(|full| *full != name),
        PickerKind::Labels => candidate.description.clone(),
    };
    let about = about.filter(|about| !about.is_empty());
    let picked = candidate.clone();
    let slot = id.clone();
    let pick = scene.on(move |app, tx, key| {
        let picker = state::pr_mut(app, key).and_then(|pr| pr.picker.as_mut());
        let Some(picker) = picker else { return };
        // Back to how it was means there is nothing to send.
        if picker.draft.remove(&slot).is_none() {
            picker.draft.insert(slot.clone(), (picked.clone(), !was));
        }
        tx.animated();
    });
    row()
        .key(format!("pick-{id}"))
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .role("checkbox")
        .label(name.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(pick)
        .child(lead)
        .child(text(name).font(font::ROW).color(c.text).truncate().shrink().min_w(0.0))
        .children(about.map(|about| faint(app, about).truncate().shrink().min_w(0.0)))
        .child(el().grow(1.0))
        .children(
            on.then(|| icon(Icon::Check, 14.0).color(c.accent).transition(t3_ui::motion::pop())),
        )
}
