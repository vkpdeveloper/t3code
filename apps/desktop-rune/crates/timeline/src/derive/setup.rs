//! Where the setup of a new worktree goes among the rows. The rules are those of
//! `resolveVisibleWorktreeSetup` in `packages/client-runtime` and of `MessagesTimeline.logic.ts`.

use std::collections::HashSet;

use t3_store::{ItemBody, Status, Timestamp};
use t3_timeline_cards::{SetupPhase, SetupSnapshot};

use super::walk::WORKING;
use super::{Input, Row, RowKind};

pub fn place(input: &Input, mut rows: Vec<Row>) -> Vec<Row> {
    let latest = input.runs.iter().filter(|run| run.status != Status::Queued);
    let latest = latest.max_by_key(|run| run.ordinal);
    let waits = latest.is_some_and(|run| run.status == Status::Preparing);
    let setup = input.setup.filter(|setup| is_shown(input, &rows, setup));
    let is_ahead =
        |setup: &SetupSnapshot| setup.phase == SetupPhase::Running && !setup.agent_started();
    let is_preparing = waits || setup.is_some_and(is_ahead);
    if is_preparing {
        // Nobody thinks yet.
        rows.retain(|row| !matches!(row.kind, RowKind::Thinking { .. }));
        if let Some(RowKind::Working { preparing, .. }) = working(&mut rows) {
            *preparing = true;
        }
    }
    let Some(setup) = setup else { return rows };

    let embedded = setup.agent_started() && latest.is_some_and(|run| run.started_at.is_some());
    if embedded
        && setup.phase == SetupPhase::Running
        && let Some(RowKind::Working { carries_setup, .. }) = working(&mut rows)
    {
        *carries_setup = true;
        return rows;
    }
    let row = |kind, key: &str| Row { key: key.into(), run: None, at: setup.started_at, kind };
    let card = row(RowKind::Setup { embedded }, "worktree-setup");
    let asks: Vec<(usize, Timestamp)> = asks(&rows).collect();
    // What settled after a later message belongs at the end of that turn.
    let late = asks.iter().rposition(|(_, at)| settled_after(setup, *at));
    if let Some(turn) = late.filter(|turn| embedded && *turn > 0) {
        let end = asks.get(turn + 1).map_or(rows.len(), |(row, _)| *row);
        rows.insert(end, card);
        return rows;
    }
    let after_ask = asks.first().map_or(rows.len(), |(row, _)| row + 1);
    if embedded || !matches!(setup.phase, SetupPhase::Running | SetupPhase::Done) {
        rows.insert(after_ask, card);
        return rows;
    }
    match rows.iter().position(|row| matches!(row.kind, RowKind::Working { .. })) {
        Some(at) => rows.insert(at + 1, card),
        None => {
            let mut line = RowKind::working(Some(setup.started_at), false, false, None);
            if let RowKind::Working { preparing, .. } = &mut line {
                *preparing = is_preparing;
            }
            rows.splice(after_ask..after_ask, [row(line, WORKING), card]);
        }
    }
    rows
}

fn working(rows: &mut [Row]) -> Option<&mut RowKind> {
    rows.iter_mut().map(|row| &mut row.kind).find(|kind| matches!(kind, RowKind::Working { .. }))
}

fn asks(rows: &[Row]) -> impl Iterator<Item = (usize, Timestamp)> {
    let asks = |(_, row): &(usize, &Row)| {
        matches!(row.kind, RowKind::User { .. } | RowKind::Sending { .. })
    };
    rows.iter().enumerate().filter(asks).map(|(at, row)| (at, row.at))
}

fn settled_after(setup: &SetupSnapshot, at: Timestamp) -> bool {
    setup.ended_at.is_some_and(|ended| ended > at)
}

/// A setup that went well has nothing left to say once the agent works, and one that did not is
/// over with the next message.
fn is_shown(input: &Input, rows: &[Row], setup: &SetupSnapshot) -> bool {
    if setup.phase == SetupPhase::Running {
        return true;
    }
    let known: HashSet<_> = input
        .items
        .iter()
        .filter_map(|(item, _)| match &item.body {
            ItemBody::UserMessage(message) => Some(&message.message_id),
            _ => None,
        })
        .collect();
    // Queued messages wait beside the composer, not among the rows.
    let queued = input.runs.iter().filter(|run| {
        run.status == Status::Queued
            && run.user_message_id.as_ref().is_none_or(|id| !known.contains(id))
    });
    let sent: Vec<Timestamp> =
        asks(rows).map(|(_, at)| at).chain(queued.map(|run| run.requested_at)).collect();
    let follow_up = sent.iter().max().filter(|_| sent.len() > 1);
    if follow_up.is_some_and(|at| !settled_after(setup, *at)) {
        return false;
    }
    let is_over = setup.phase == SetupPhase::Done
        && input.runs.iter().any(|run| run.started_at.is_some())
        && !setup.has_failed_stage();
    !is_over
}
