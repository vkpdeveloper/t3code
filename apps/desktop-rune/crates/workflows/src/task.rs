//! The task beside the board: the same panel the issues page has.

use std::sync::Arc;

use rune::{Cx, El, Tx, col, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Brand, Button, ButtonKind, ButtonSize, Icon, brand, font, motion};

use crate::tasks::{Chosen, change, chosen, state};
use crate::tracker::Task;

pub fn open(app: &mut App, tx: &mut Tx, task: &Arc<Task>) {
    if state(app).open.as_ref().is_some_and(|open| open.key == task.key) {
        return;
    }
    let Some(chosen) = chosen(app) else { return };
    let Some(mut reference) = chosen.from() else { return };
    let environment = chosen.environment.clone();
    reference["key"] = json!(task.key);
    let Ok(reference) = serde_json::from_value(reference) else { return };
    t3_issues::introduce(app, &environment, &task.url, reference);
    change(app).open = Some(task.clone());
    tx.animated();
}

pub fn close(app: &mut App, tx: &mut Tx) {
    change(app).open = None;
    tx.animated();
}

pub fn panel(app: &App, cx: &mut Cx<App>, chosen: &Chosen, task: &Task) -> El {
    let c = &app.colors;
    let name = text(chosen.scope.name.clone()).font(font::ROW_MEDIUM).color(c.text).truncate();
    let bar = row()
        .w_full()
        .h(52.0)
        .gap(8.0)
        .items_center()
        .child(brand(app, Brand::Plane, 14.0))
        .child(row().grow(1.0).w(0.0).child(name.shrink()))
        .child(
            Button::icon(Icon::X, t(app, "Close task", &[]))
                .key("task-close")
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Sm)
                .on_press(close)
                .build(app),
        );
    let bar = t3_sidebar_chrome::fit_bar(app, cx, "task-bar", [20.0, 12.0], bar);
    let issue = t3_issues::panel(app, cx, chosen.environment, &task.url);
    col()
        .key(format!("task-panel {}", task.key))
        .h_full()
        .min_h(0.0)
        .fill(c.canvas)
        .role("complementary")
        .label(t(app, "Task", &[]))
        .child(bar)
        .child(col().w_full().grow(1.0).min_h(0.0).child(issue))
        .transition(motion::panel())
}
