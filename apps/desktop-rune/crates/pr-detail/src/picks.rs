//! Choosing labels and reviewers from a list, and sending what changed.

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::t;

use crate::actions::{change, edit_detail, say_failed};
use crate::state::{self, Key, Picker, PickerKind, Pr, Remote, pr_mut};
use crate::wire::*;

/// Most the host takes in one request.
const BATCH: usize = 25;

pub fn open_picker(app: &mut App, tx: &mut Tx, key: &Key, kind: PickerKind) {
    let Some(pr) = pr_mut(app, key) else { return };
    pr.picker = Some(Picker {
        kind,
        search: TextEdit::default(),
        candidates: Remote::default(),
        draft: Default::default(),
    });
    state::load_candidates(app, tx, key, None);
}

/// Sends what was picked, once the list closes.
pub fn close_picker(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(picker) = pr_mut(app, key).and_then(|pr| pr.picker.take()) else { return };
    tx.animated();
    let split = |on: bool| -> Vec<Candidate> {
        let draft = picker.draft.values().filter(|(_, wanted)| *wanted == on);
        draft.map(|(candidate, _)| candidate.clone()).collect()
    };
    let (add, remove) = (split(true), split(false));
    match picker.kind {
        // A repository may demand a label, so the new ones go on before the old come off.
        PickerKind::Labels => {
            send_picks(app, tx, key, picker.kind, vec![(add, true), (remove, false)])
        }
        // A host limits how many reviewers there are, so some leave before others join.
        PickerKind::Reviewers => {
            send_picks(app, tx, key, picker.kind, vec![(remove, false), (add, true)]);
        }
    }
}

const PICKS: &str = "picks";

fn send_picks(
    app: &mut App,
    tx: &mut Tx,
    key: &Key,
    kind: PickerKind,
    picks: Vec<(Vec<Candidate>, bool)>,
) {
    let mut steps = picks.into_iter().flat_map(|(all, on)| {
        let batches: Vec<Vec<Candidate>> = all.chunks(BATCH).map(<[_]>::to_vec).collect();
        batches.into_iter().map(move |batch| (batch, on))
    });
    let Some((batch, on)) = steps.next() else { return };
    let rest: Vec<(Vec<Candidate>, bool)> = steps.map(|(batch, on)| (batch, on)).collect();
    let (method, extra) = match kind {
        PickerKind::Labels => {
            let names: Vec<&str> = batch.iter().filter_map(|it| it.name.as_deref()).collect();
            ("pullRequests.setLabels", json!({ "labels": names, "applied": on }))
        }
        PickerKind::Reviewers => {
            let people: Vec<Value> =
                batch.iter().map(|it| json!({ "id": it.id, "kind": it.kind })).collect();
            ("pullRequests.requestReviewers", json!({ "reviewers": people, "requested": on }))
        }
    };
    let what = format!("{PICKS}-{kind:?}");
    change(app, tx, key, what, method, extra, move |app, tx, key, result| match result {
        Ok(_) => {
            edit_detail(app, key, |detail| apply_picks(detail, kind, &batch, on));
            if rest.is_empty() {
                state::refresh(app, tx, key);
            } else {
                send_picks(app, tx, key, kind, rest);
            }
        }
        Err(error) => {
            let names: Vec<String> = batch.iter().map(candidate_name).collect();
            let names = names.join(", ");
            let (title, hint) = match (kind, on) {
                (PickerKind::Labels, true) => ("Could not put {names} on", LABELS_REFUSED),
                (PickerKind::Labels, false) => ("Could not take {names} off", LABELS_REFUSED),
                (PickerKind::Reviewers, true) => {
                    ("Could not ask {names} for a review", REVIEWERS_REFUSED)
                }
                (PickerKind::Reviewers, false) => {
                    ("Could not take back the review request to {names}", REVIEWERS_REFUSED)
                }
            };
            let title = t(app, title, &[("names", names.as_str().into())]);
            say_failed(app, tx, &title, hint, &error);
            state::refresh(app, tx, key);
        }
    });
}

const LABELS_REFUSED: &str =
    "The host refused it. Check that you have triage access on this repository.";
const REVIEWERS_REFUSED: &str = "The host refused it. Check that you have write access on this repository, and that they still have access to it.";

pub fn is_picking(pr: &Pr, kind: PickerKind) -> bool {
    pr.is_busy(&format!("{PICKS}-{kind:?}"))
}

pub fn candidate_name(candidate: &Candidate) -> String {
    let name = candidate.name.clone().filter(|name| !name.is_empty());
    if candidate.login.is_empty() { name.unwrap_or_default() } else { candidate.login.clone() }
}

fn apply_picks(detail: &mut Detail, kind: PickerKind, batch: &[Candidate], on: bool) {
    for candidate in batch {
        let name = candidate_name(candidate);
        match kind {
            PickerKind::Labels => {
                detail.labels.retain(|label| label.name != name);
                if on {
                    detail.labels.push(Label { name, color: candidate.color.clone() });
                }
            }
            PickerKind::Reviewers => {
                detail.reviewers.retain(|actor| actor.login != name);
                if on {
                    detail.reviewers.push(Actor {
                        login: name,
                        avatar_url: candidate.avatar_url.clone(),
                        ..Default::default()
                    });
                }
            }
        }
    }
}
