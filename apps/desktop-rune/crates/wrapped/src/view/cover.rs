use super::*;
use t3_core::intent::Navigate;

fn retry(app: &mut App, tx: &mut Tx) {
    let offline: Vec<_> = t3_backend::connections(app)
        .filter(|c| {
            c.enabled && c.environment.as_ref().is_none_or(|id| !app.environments.contains_key(id))
        })
        .map(|c| c.id.clone())
        .collect();
    for id in offline {
        t3_backend::retry(app, tx, &id)
    }
    let cloud: Vec<_> = t3_cloud::connections(app)
        .into_iter()
        .filter(|(id, _, _)| !app.environments.contains_key(*id))
        .map(|(id, _, _)| id.to_owned())
        .collect();
    for id in cloud {
        t3_cloud::reconnect(app, tx, &id)
    }
    app.get_mut::<Story>().hosts.retain(|_, h| h.status != Status::Failed);
    sync(app, tx);
}
pub(super) fn intro(v: &mut Canvas, app: &App, s: &Story, cx: &Cx<App>) {
    let (w, h, x) = (v.w, v.h, v.pad);
    let top = if v.small { 80. } else { h * 0.135 };
    let too_few = s.tried && s.report.is_none() && !s.building && !s.waiting();
    let title = t(app, if too_few { "Not enough prompts." } else { "Your year in T3 Code." }, &[]);
    let size = fit(&title, 112., v.span());
    v.line(title, x, top, size, v.ink);
    let water = if v.small { h * 0.44 } else { h * 0.826 };
    let logo =
        ((water - top - size * 1.17 - 24.) * 1.64).min(if v.small { w * 0.78 } else { w * 0.534 });
    let left = if v.small { (w - logo) * 0.5 } else { x };
    v.wordmark(left, water - logo * 0.6035, logo, v.accent);
    v.rect([0., water, w, h - water], 0., rgb(0xC6B1FA));
    let reflected = Shape::new()
        .fill_svg(include_str!("reflection.svgpath"), v.accent.alpha(0.46))
        .view_box(110., 94.);
    let k = logo / 94.3941;
    v.add(el().size(110. * k, 94. * k).absolute(left - 15.5309 * k, water + 3.).shape(reflected));
    let mut waves = Shape::new();
    for i in 0..64 {
        let y = i as f32 / 64.;
        let wave = rgb(0xC6B1FA).alpha(
            (y * if v.small { 7.5 } else { 2.4 } + if i % 4 == 0 { 0.28 } else { 0. }).min(1.),
        );
        waves = waves.rect([0., y * (h - water), w, (h - water) / 64. + 0.6], wave);
    }
    v.add(el().absolute(0., water).size(w, h - water).shape(waves));
    v.button(app, "arrow-left", "Back", [x, 22., 44., 44.], false, App::close_modal);
    let size = fit("Wrapped 2026", 19., w * 0.5);
    let label = t(app, "Wrapped 2026", &[]);
    v.line(&label, w - x - width(&label, size) - if v.small { 30. } else { 0. }, 32., size, v.ink);
    let mut machines: Vec<_> = s
        .hosts
        .iter()
        .map(|(id, host)| {
            let status = if s.scans.contains(id) { Status::Loading } else { host.status };
            let label =
                if host.label.is_empty() { environment_label(app, id) } else { &host.label };
            (label.to_owned(), status)
        })
        .collect();
    for c in t3_backend::connections(app)
        .filter(|c| c.enabled && c.environment.as_ref().is_none_or(|id| !s.hosts.contains_key(id)))
    {
        machines.push((c.label.clone(), Status::Offline));
    }
    for (id, name, _) in t3_cloud::connections(app) {
        if !s.hosts.contains_key(id) {
            machines.push((name.to_string(), Status::Offline))
        }
    }
    machines.sort_by_key(|(_, status)| *status);
    let mut seen = HashSet::new();
    machines.retain(|(label, _)| seen.insert(label.trim().to_lowercase()));
    machines.sort_by_key(|(name, _)| name.len());
    let mut links = vec![];
    for link in t3_cloud::linked_environments(app) {
        if !s.hosts.contains_key(link.environment_id.as_str())
            && seen.insert(link.label.trim().to_lowercase())
        {
            links.push(link)
        }
    }
    let left = if v.small { x } else { w * 0.64 };
    let wide = w - left - x;
    let base = if v.small { h - 92. } else { water - 75. };
    let list_top = if v.small { water + 92. } else { top + size.max(h * 0.22) };
    let can_retry =
        machines.iter().any(|(_, status)| matches!(status, Status::Offline | Status::Failed));
    let mut list = rune::col()
        .key("wrapped-machines")
        .absolute(left, list_top)
        .size(wide, (base - list_top - 64.).max(40.))
        .scroll(rune::ScrollSpec::default());
    let mut y = list_top;
    for (name, status) in &machines {
        let detail = match status {
            Status::Ready => "",
            Status::Configuring | Status::Loading => "reading…",
            Status::Offline => "offline",
            Status::Outdated => "update T3 Code there",
            Status::Denied => "no access to its history",
            Status::Failed => "could not be read",
        };
        let detail = t(app, detail, &[]);
        let icon = if *status == Status::Ready { "circle-check" } else { "monitor" };
        let mut line = row().w_full().h(37.).gap(9.).center_y();
        if let Some(mark) = t3_ui::lucide(icon) {
            line = line.child(rune::icon(mark, 21.).color(v.accent));
        }
        let size = fit(name, 20., wide - 44. - width(&detail, 14.)).max(14.);
        list = list.child(
            line.child(
                text(name.clone()).font(style(size)).color(v.ink).truncate().grow(1.0).min_w(0.),
            )
            .child(text(detail).font(style(14.)).color(v.dim())),
        );
        y += 37.;
    }
    for link in links {
        let id = link.environment_id.clone();
        let name = link.label.clone();
        let action = row()
            .w_full()
            .h(37.)
            .center_y()
            .gap(8.)
            .focusable(true)
            .child(text(name.clone()).font(style(18.)).color(v.ink).truncate().grow(1.0))
            .child(text(t(app, "Connect", &[])).font(style(16.)).color(v.accent))
            .on_press(move |app: &mut App, tx: &mut Tx| t3_cloud::connect(app, tx, &id, &name));
        list = list.child(action);
        y += 37.;
    }
    v.add(list);
    let y = y.min(base - 64.);
    let cw = if can_retry { (wide * 0.60).min(195.) } else { wide.min(195.) };
    v.button(app, "plus", "Connect devices", [left, y + 5., cw, 42.], false, |a, tx| {
        a.emit(tx, Navigate(Route::Settings("connections")))
    });
    if can_retry {
        v.button(
            app,
            "refresh-cw",
            "Reconnect",
            [left + cw + 8., y + 5., (wide - cw - 8.).min(102.), 42.],
            false,
            retry,
        )
    }
    if s.deadline() > cx.unix_ms() {
        cx.wake_at_unix(s.deadline())
    }
    if !too_few && !connecting(app) && s.can_start(cx.unix_ms()) {
        let label = if s.waiting() || !s.scans.is_empty() { "Start anyway" } else { "Start" };
        v.button(app, "arrow-right", label, [left, base, wide, 58.], true, start)
    } else if connecting(app) || s.waiting() || s.building || !s.scans.is_empty() {
        v.line(t(app, "Reading…", &[]), left, base + 14., 22., v.dim())
    }
}
