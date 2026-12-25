//! The agent's to-do list. Folded, it keeps the step at hand.

use rune::{El, ScrollFade, ScrollSpec, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_store::{PlanStep, Status, Store};
use t3_ui::{Icon, font, icon, motion};

use crate::row::{fold_button, section};
use crate::state::{fold, is_unfolded};

pub(crate) fn section_of(app: &App, thread: &ThreadRef) -> Option<El> {
    let plan = app.get::<Store>().detail(thread)?.todo_list()?;
    let steps = &plan.steps;
    if steps.is_empty() {
        return None;
    }
    let c = &app.colors;
    let total = steps.len();
    let done = steps.iter().filter(|step| step.status == Status::Completed).count();
    let current = steps
        .iter()
        .find(|step| step.status == Status::Running)
        .or_else(|| steps.iter().find(|step| step.status != Status::Completed));
    let name = fold(thread, "tasks");
    let open = is_unfolded(app, &name, false);

    let color = if done == total { c.success } else { c.text_muted };
    let count = motion::number(
        app,
        format!("{name}-done"),
        format!("{done}/{total}"),
        font::TINY_MEDIUM,
        color,
    );
    let (done_count, all) = (done as i64, total as i64);
    let label = if open {
        t3_prefs::t!(
            app,
            "Collapse tasks, {done} of {total} completed",
            done = done_count,
            total = all
        )
    } else {
        t3_prefs::t!(
            app,
            "Expand tasks, {done} of {total} completed",
            done = done_count,
            total = all
        )
    };
    let toggle = fold_button(app, name, false, label, count);

    // The step at hand stays where it is while the others unfold around it.
    let list = steps.iter().map(|plan_step| {
        let is_current = current.is_some_and(|current| current.id == plan_step.id);
        motion::expand(format!("task-{}", plan_step.id), open || is_current, step(app, plan_step))
    });
    let all_done = text(t(app, "All done", &[])).font(font::SMALL).color(c.text_faint);
    let list = col()
        .key("thread-details-tasks")
        .w_full()
        .max_h(192.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::strength(16.0))
        .children(list)
        .child(motion::expand(
            "tasks-all-done",
            !open && current.is_none(),
            row().w_full().px(10.0).py(4.0).child(all_done),
        ));
    Some(section(app, &t(app, "Tasks", &[]), vec![toggle], vec![list]))
}

fn step(app: &App, step: &PlanStep) -> El {
    let c = &app.colors;
    let (glyph, mark, words, status) = match step.status {
        Status::Completed => (Icon::Check, c.success, c.text_faint, "Completed"),
        Status::Running => (Icon::CircleDot, c.accent, c.text_strong, "Running"),
        _ => (Icon::Circle, c.text_faint, c.text_muted, "Pending"),
    };
    let took = step
        .duration_ms
        .map(|ms| text(tr(app).duration(ms as i64)).font(font::TINY).py(2.0).color(c.text_faint));
    row()
        .w_full()
        .px(10.0)
        .py(4.0)
        .gap(10.0)
        .items_start()
        .role("listitem")
        .label(format!("{}: {}", t(app, status, &[]), step.text))
        .child(row().size(16.0, 20.0).center().child(icon(glyph, 14.0).color(mark)))
        .child(
            text(step.text.clone())
                .font(font::ROW)
                .color(words)
                .wrap()
                .min_w(0.0)
                .shrink()
                .grow(1.0),
        )
        .children(took)
}
