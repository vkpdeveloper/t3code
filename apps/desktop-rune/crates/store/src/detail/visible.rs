//! Which items the timeline shows, and where. Follows `packages/shared/src/orchestrationV2Timeline.ts`.

use super::{Row, ThreadDetail, Visibility};
use crate::model::{Item, ItemBody, Run, Status};
use crate::next_revision;

/// A run that never started, so its message still sits in the queue.
fn is_held(run: &Run) -> bool {
    run.status == Status::Queued || run.status == Status::Cancelled && run.started_at.is_none()
}

pub(super) fn is_queued_message(item: &Item) -> bool {
    matches!(&item.body, ItemBody::UserMessage(body) if &*body.input_intent == "queued_turn")
}

impl ThreadDetail {
    fn is_visible(&self, item: &Item) -> bool {
        let run = item.run_id.as_deref().and_then(|id| self.run(id));
        if run.is_some_and(|run| run.status == Status::RolledBack) {
            return false;
        }
        if is_queued_message(item) && run.is_some_and(is_held) {
            return false;
        }
        !self.is_superseded_interrupt(item)
    }

    /// Steering a run stops its attempt. That is only worth showing when the user pressed stop.
    fn is_superseded_interrupt(&self, item: &Item) -> bool {
        if !matches!(item.body, ItemBody::RunInterruptResult(_)) || item.run_id.is_none() {
            return false;
        }
        let superseded = self.attempts.iter().any(|attempt| {
            Some(&attempt.run_id) == item.run_id.as_ref()
                && Some(&attempt.root_node_id) == item.node_id.as_ref()
                && &*attempt.status == "superseded"
        });
        superseded
            && !self.items.values().any(|other| {
                matches!(other.body, ItemBody::RunInterruptRequest(_))
                    && other.status != Status::Cancelled
                    && other.run_id == item.run_id
            })
    }

    /// Drops rows that a changed run, attempt or stop hides. With `left_queue`, also shows the
    /// messages that waited for that run.
    pub(super) fn refresh_rows(&mut self, left_queue: Option<&str>) {
        // Runs change status far more often than anything is hidden, so look for a reason first.
        let hides = self.runs.iter().any(|run| run.status == Status::RolledBack || is_held(run))
            || self.attempts.iter().any(|attempt| &*attempt.status == "superseded");
        if hides {
            let mut rows = std::mem::take(&mut self.rows);
            let before = rows.len();
            rows.retain(|row| {
                row.visibility != Visibility::Local
                    || self.items.get(&row.item).is_some_and(|item| self.is_visible(item))
            });
            if rows.len() != before {
                self.rows_revision = next_revision();
            }
            self.rows = rows;
        }
        if let Some(run) = left_queue {
            let waited: Vec<_> = self
                .items
                .values()
                .filter(|item| {
                    item.run_id.as_deref() == Some(run)
                        && is_queued_message(item)
                        && self.is_visible(item)
                })
                .cloned()
                .collect();
            for item in waited {
                self.place(&item);
            }
        }
    }

    /// Shows, moves or hides one local item's row.
    pub(super) fn update_row(&mut self, item: &Item) {
        if self.is_visible(item) {
            self.place(item);
        } else if let Some(index) = self.index_of(&item.id) {
            self.rows.remove(index);
            self.rows_revision = next_revision();
        }
    }

    fn place(&mut self, item: &Item) {
        let held = self.index_of(&item.id);
        if let Some(row) = held.map(|index| &self.rows[index])
            && row.visibility == Visibility::Local
            && row.ordinal == item.ordinal
        {
            return;
        }
        if let Some(index) = held {
            self.rows.remove(index);
        }
        let later = |row: &Row| {
            row.visibility == Visibility::Local
                && (row.ordinal, &row.item) > (item.ordinal, &item.id)
        };
        // Local rows are in order, so the first later one is found from the end.
        let mut at = self.rows.len();
        for (index, row) in self.rows.iter().enumerate().rev() {
            if later(row) {
                at = index;
            } else if row.visibility == Visibility::Local {
                break;
            }
        }
        let row = Row {
            item: item.id.clone(),
            visibility: Visibility::Local,
            source_thread: item.thread_id.clone(),
            ordinal: item.ordinal,
        };
        self.rows.insert(at, row);
        self.rows_revision = next_revision();
    }

    /// Whether an item not held belongs to history that has not been paged in. Adding it would
    /// put it above the window with a gap in between.
    pub(super) fn is_before_window(&self, item: &Item) -> bool {
        if !self.has_more {
            return false;
        }
        if let Some(run) = &item.run_id {
            let unfinished = self.run(run).is_some_and(|run| run.status.is_active());
            let follows = |row: &Row| {
                row.visibility == Visibility::Local
                    && row.ordinal <= item.ordinal
                    && self.items.get(&row.item).is_some_and(|it| it.run_id == item.run_id)
            };
            if unfinished || self.rows.iter().any(follows) {
                return false;
            }
        }
        let oldest = self.rows.iter().find(|row| row.visibility == Visibility::Local);
        self.latest_ordinal.is_some_and(|latest| item.ordinal <= latest)
            || oldest.is_some_and(|row| item.ordinal < row.ordinal)
    }
}
