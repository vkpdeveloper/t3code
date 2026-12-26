use super::*;
use t3_ui::{Toast, toast};

const KEY: &str = "wrapped-card";

fn failed(app: &mut App, tx: &mut Tx) {
    toast(app, tx, Toast::error(t(app, "Could not save image", &[])))
}
fn export(app: &App, tx: &mut Tx, scale: f32, save: bool) {
    t3_ui::take_picture(
        app,
        tx,
        KEY,
        rune::SubtreeCaptureOptions::new().scale(scale),
        move |app, result, tx| {
            let Ok(pixels) = result else { return failed(app, tx) };
            if save {
                t3_ui::choose_save_path(
                    tx,
                    &t(app, "Save PNG", &[]),
                    "t3-code-wrapped-2026.png",
                    move |app, path, _| {
                        let handle = app.handle.clone();
                        let _ = rune::task::spawn("wrapped-png", move || {
                            let saved =
                                pixels.to_png().is_ok_and(|png| std::fs::write(path, png).is_ok());
                            if !saved && let Some(handle) = handle {
                                handle.update(failed);
                            }
                        });
                    },
                );
            } else if let Some(handle) = app.handle.clone() {
                let _ = rune::task::spawn("wrapped-copy", move || {
                    let image = pixels.to_png().ok().and_then(rune::ClipboardImage::from_png);
                    handle.update(move |app, tx| {
                        let Some(image) = image else { return failed(app, tx) };
                        let content = rune::ClipboardContent::default().with_image(image);
                        tx.copy_rich_then(content, |app: &mut App, result, tx: &mut Tx| {
                            let notice = if result.is_ok() {
                                Toast::success(t(app, "Image copied", &[]))
                            } else {
                                Toast::error(t(app, "Could not copy image", &[]))
                            };
                            toast(app, tx, notice)
                        });
                    });
                });
            } else {
                failed(app, tx)
            }
        },
    )
}

pub(super) fn finale(v: &mut Canvas, app: &App, s: &Story) {
    let portrait = v.small;
    let (w, h) = (v.w, v.h);
    let ratio = if portrait { 900. / 1548. } else { 1600. / 900. };
    let wide = (w - 2. * v.pad).min((h - if portrait { 204. } else { 194. }) * ratio).max(1.);
    let high = wide / ratio;
    let left = (w - wide) * 0.5;
    let top = (h - high - 70.) * 0.5;
    let title = t(app, "See you next year.", &[]);
    let size = fit(&title, if portrait { 28. } else { 42. }, w - 190.);
    v.center(&title, w * 0.5, top * 0.45 - size * 0.5, size, v.ink);
    v.button(app, "x", "Close", [v.pad, top * 0.45 - 21., 42., 42.], false, App::close_modal);
    let icon = if s.light { "moon" } else { "sun" };
    v.button(
        app,
        icon,
        if s.light { "Dark" } else { "Light" },
        [w - v.pad - if portrait { 68. } else { 42. }, top * 0.45 - 21., 42., 42.],
        false,
        |app, _| {
            let s = app.get_mut::<Story>();
            s.light = !s.light;
        },
    );
    let mut card = Canvas::new(wide, high, Card::Finale, 10.);
    poster(&mut card, app, s.report.as_ref().unwrap(), portrait, s.light);
    v.add(card.finish().absolute(left, top).key(KEY));
    let scale = if portrait { 1800. / wide } else { 3200. / wide };
    let y = top + high + 21.;
    let bw = if portrait { (v.span() - 108.) / 2. } else { 164. };
    let x = w / 2. - bw - 54.;
    v.button(app, "arrow-left", "Back", [x, y, 44., 44.], false, |a, tx| step(a, tx, -1));
    v.button(app, "copy", "Copy Image", [x + 50., y, bw, 44.], true, move |app, tx| {
        export(app, tx, scale, false)
    });
    v.button(app, "download", "Save PNG", [x + 58. + bw, y, bw, 44.], true, move |app, tx| {
        export(app, tx, scale, true)
    });
    v.button(app, "rotate-ccw", "Replay", [x + 64. + bw * 2., y, 44., 44.], false, |a, tx| {
        step(a, tx, 0)
    });
}

fn poster(v: &mut Canvas, app: &App, r: &Report, portrait: bool, light: bool) {
    let (w, h) = (v.w, v.h);
    v.bg = rgb(if light { 0xFAF6EF } else { 0x16121F });
    v.ink = rgb(if light { 0x1E1735 } else { 0xFAF6EF });
    let ink = rgb(0x16121F);
    let unit = if portrait { w / 900. } else { w / 1600. };
    let pad = 33. * unit;
    let gap = 13. * unit;
    v.wordmark(pad, pad, 77. * unit, v.ink);
    v.line("Code", pad + 84. * unit, pad - 5. * unit, 47. * unit, v.ink);
    let title = t(app, "Wrapped 2026", &[]);
    let size = 46. * unit;
    v.line(&title, w - pad - width(&title, size), pad - 5. * unit, size, v.ink);
    let y = 116. * unit;
    let bw = if portrait { w - 2. * pad } else { w * 0.46 - pad };
    let bh = if portrait { h * 0.353 } else { h - y - pad };
    let hero = if light { rgb(0xE8E1F7) } else { rgb(0x2D2440) };
    let accent = if light { rgb(0x3D1BA8) } else { rgb(0xDEF84C) };
    v.rect([pad, y, bw, bh], 24. * unit, hero);
    let (label, main, caption) = if let Some(models) = &r.models {
        let (model, n) = &models.ranking[0];
        (
            t(app, "Main model", &[]),
            model.name.clone(),
            t(app, "{n} days in first place", &[("n", tr(app).count(*n as i64).into())]),
        )
    } else {
        (
            t(app, "Your year", &[]),
            tr(app).count(r.prompts as i64),
            t(app, "prompts in T3 Code", &[]),
        )
    };
    let x = pad * 2.;
    v.line(label, x, y + pad, 35. * unit, v.ink);
    let size = fit(&main, 102. * unit, bw - 2. * pad);
    v.line(&main, x, y + pad * 2.5, size, accent);
    v.line(caption, x, y + pad * 2.7 + size, 34. * unit, v.ink);
    let base = y + bh - pad;
    let graph = bh * 0.46;
    if !r.periods.is_empty() {
        let step = (bw - 2. * pad) / r.periods.len() as f32;
        for (i, p) in r.periods.iter().enumerate() {
            let mut at = base;
            for (f, n) in &p.shares {
                let height = graph * *n as f32;
                at -= height;
                v.rect(
                    [x + i as f32 * step, at, step * 0.9, height - 3. * unit],
                    3. * unit,
                    art::color(*f),
                )
            }
        }
    } else {
        let step = (bw - 2. * pad) / r.daily.len() as f32;
        let max = r.daily.iter().map(|d| d.1).max().unwrap();
        for (i, (_, n)) in r.daily.iter().enumerate() {
            let height = graph * *n as f32 / max as f32;
            v.rect([x + i as f32 * step, base - height, step * 0.83, height], 2. * unit, accent)
        }
    }
    let x = if portrait { pad } else { pad + bw + gap };
    let y = if portrait { y + bh + gap } else { y };
    let span = w - pad - x;
    let half = (span - gap) / 2.;
    let dy = (h - pad - y - 3. * gap) / 4.;
    let num = |n: usize| tr(app).count(n as i64);
    let values = [
        (num(r.peak.runs.len()), "agents at once", 0x98D4FF),
        if let Some(d) = &r.workday {
            (num(d.hours.round() as usize), "agent hours in one day", 0xFFABD4)
        } else {
            (num(r.daily.iter().map(|v| v.1).max().unwrap()), "prompts in one day", 0xFFABD4)
        },
        (num(r.prompts), "prompts", 0xFF7659),
        if let Some(l) = &r.longest {
            (num(l.count), "in one thread", 0x90EAC2)
        } else {
            (num(r.settled), "settled threads", 0x90EAC2)
        },
    ];
    for (i, (value, label, c)) in values.iter().enumerate() {
        let left = x + (i % 2) as f32 * (half + gap);
        let top = y + (i / 2) as f32 * 2. * (dy + gap);
        v.rect([left, top, half, dy], 20. * unit, rgb(*c));
        let label = t(app, label, &[]);
        v.line(
            value,
            left + pad * 0.77,
            top + dy * 0.06,
            fit(value, dy * 0.54, half - pad * 1.5),
            ink,
        );
        v.line(
            &label,
            left + pad * 0.77,
            top + dy * 0.686,
            fit(&label, 32. * unit, half - pad * 1.5),
            ink,
        );
    }
    for i in 0..2 {
        let top = y + (i * 2 + 1) as f32 * (dy + gap);
        v.rect([x, top, span, dy], 20. * unit, rgb(if i == 0 { 0xDDFB4B } else { 0xFFEDD3 }));
        let (value, label) = if i == 1 {
            (num(r.daily.len()), "active days")
        } else if let Some(hrs) = &r.hours {
            (art::hour(app, hrs.busiest), "busiest hour")
        } else {
            (num(r.handoffs.iter().map(|p| p.tasks).sum()), "tasks handed off")
        };
        v.line(&value, x + pad * 0.77, top + dy * 0.09, fit(&value, dy * 0.52, span * 0.41), ink);
        v.line(t(app, label, &[]), x + pad * 0.77, top + dy * 0.686, 31. * unit, ink);
        let left = x + span * 0.5;
        let gw = span * 0.46;
        if i == 0 {
            if let Some(hrs) = &r.hours {
                for (j, n) in hrs.counts.iter().enumerate() {
                    let height = dy * 0.68 * *n as f32 / hrs.counts[hrs.busiest] as f32;
                    v.rect(
                        [left + gw * j as f32 / 24., top + dy * 0.84 - height, gw / 32., height],
                        2. * unit,
                        ink,
                    );
                }
            }
        } else {
            let step = gw / 51.;
            let max = r.daily.iter().map(|d| d.1).max().unwrap();
            for (day, n) in &r.daily {
                let j = days(FIRST, *day);
                v.rect(
                    [
                        left + (j / 7) as f32 * step,
                        top + dy * 0.5 + (j % 7) as f32 * step - 3.5 * step,
                        step * 0.84,
                        step * 0.84,
                    ],
                    unit,
                    ink.alpha(0.23 + 0.77 * *n as f32 / max as f32),
                );
            }
        }
    }
}
