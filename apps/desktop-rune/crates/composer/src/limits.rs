//! What is left of the account a thread spends, shown above the composer by `/usage-limits`.

use rune::{El, Tx, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_model_picker::choice;
use t3_prefs::{server, t};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Toast, font, icon, toast};

use crate::Composer;

pub(crate) fn meter(app: &App, thread: &ThreadRef) -> Option<El> {
    let model = choice(app, thread).model;
    t3_usage::limit_meter(app, &thread.environment, &model.instance_id, Some(&model.model))
}

pub(crate) fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if meter(app, thread).is_none() {
        let title = t(app, "Usage limits are unavailable for this provider", &[]);
        return toast(app, tx, Toast::info(title));
    }
    app.get_mut::<Composer>().limits = Some(thread.clone());
    tx.animated();
}

pub(crate) fn banner(app: &App, thread: &ThreadRef) -> Option<El> {
    if app.get::<Composer>().limits.as_ref() != Some(thread) {
        return None;
    }
    let body = meter(app, thread)?;
    let instance = choice(app, thread).model.instance_id;
    let login = server::provider(app, &thread.environment, &instance);
    // Limits that come from a hub are not on the login itself, and then the meter stands in.
    let bars = login.and_then(|login| {
        let own = login.accent_color.as_deref();
        t3_usage::limit_bars(app, &login.driver, own, login.rest.get("usageLimits")?)
    });
    let body = match bars {
        Some(bars) => el().w_full().px(8.0).child(bars),
        None => body,
    };
    let plan = login.and_then(|login| login.auth.label.clone());
    let c = &app.colors;
    let close = Button::icon(Icon::X, t(app, "Dismiss usage limits", &[]))
        .key("usage-limits-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| {
            app.get_mut::<Composer>().limits = None;
            tx.animated();
        });
    let title = text(t(app, "Usage limits", &[])).font(font::ROW).color(c.text);
    let head = row()
        .w_full()
        .pl(12.0)
        .pr(8.0)
        .gap(10.0)
        .items_center()
        .child(icon(Icon::Gauge, 16.0).color(c.text_muted))
        .child(title)
        .children(
            plan.map(|plan| text(plan).font(font::SMALL).color(c.text_muted).truncate().shrink()),
        )
        .child(el().grow(1.0))
        .child(close.build(app));
    let banner = col()
        .key("usage-limits")
        .w_full()
        .py(6.0)
        .gap(2.0)
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .transition(motion::rise())
        .child(head)
        .child(col().w_full().px(4.0).child(body));
    Some(banner)
}
