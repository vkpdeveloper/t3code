use super::*;
use indexmap::IndexMap;
use jiff::civil::Date;
use std::f32::consts::{FRAC_PI_2, TAU};

fn family(f: Family) -> &'static str {
    match f {
        Family::Claude => "Claude",
        Family::Codex => "Codex",
        Family::Gemini => "Gemini",
        Family::Opencode => "OpenCode",
        Family::Cursor => "Cursor",
        Family::Kiro => "Kiro",
        Family::Muse => "Muse",
        Family::Pi => "Pi",
        Family::Fx => "fx",
        Family::Other => "Other",
    }
}
pub(super) fn color(f: Family) -> Color {
    rgb(match f {
        Family::Claude => 0xF08A5D,
        Family::Codex => 0xF4EFE6,
        Family::Gemini => 0x6EA0FF,
        Family::Cursor => 0x5CD6C0,
        Family::Kiro => 0xB48CFF,
        Family::Opencode => 0xF2C14E,
        Family::Muse => 0xFF8DB8,
        Family::Pi => 0xA5D86E,
        Family::Fx => 0x7DD3FC,
        Family::Other => 0x8A90A0,
    })
}
fn date(app: &App, d: Date) -> String {
    tr(app).day_and_month(
        d.at(12, 0, 0, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap().timestamp().as_millisecond(),
    )
}
fn period(app: &App, r: &Report, d: Date) -> String {
    if r.unit == Unit::Month { t(app, &d.strftime("%b").to_string(), &[]) } else { date(app, d) }
}
pub(super) fn hour(app: &App, h: usize) -> String {
    tr(app).time_of_day(&format!("{:02}:00", h % 24))
}
fn money(app: &App, usd: f64) -> String {
    format!("${}", tr(app).count(usd.round() as i64))
}
fn place(app: &App, top: f64) -> String {
    tr(app).percent(top / 100., usize::from(top < 1.))
}
fn stat(app: &App, r: &Rank, n: f64) -> String {
    match r.stat {
        Stat::Night | Stat::Early | Stat::Weekend | Stat::Phone => tr(app).percent(n, 0),
        Stat::Minutes => tr(app).decimal(n, 1),
        _ => tr(app).count(n.round() as i64),
    }
}
fn sentence(app: &App, r: &Rank) -> String {
    let source = match r.stat {
        Stat::Night => "{n} of your prompts come after midnight.",
        Stat::Early => "{n} of your prompts come between 5 and 9 AM.",
        Stat::Weekend => "{n} of your prompts come on weekends.",
        Stat::Phone => "{n} of your prompts come from your phone.",
        Stat::Agents => "You ran {n} agents at once.",
        Stat::Handoffs => "Your agents handed off {n} tasks.",
        Stat::Minutes => "Your agents work {n} minutes per prompt.",
        Stat::Busiest => "You sent {n} prompts in one day.",
    };
    t(app, source, &[("n", stat(app, r, r.value).into())])
}
pub(super) fn copy(app: &App, r: &Report, card: Card, m: &machines::Machines) -> (String, String) {
    let f = tr(app);
    let count = |n: usize| f.count(n as i64);
    let one = |text: &str, a: String| t(app, text, &[("a", a.into())]);
    let two = |text: &str, a: String, b: String| t(app, text, &[("a", a.into()), ("b", b.into())]);
    match card {
        Card::Start => {
            if let Some(before) = r.before {
                (
                    one("You started before {a} of people.", f.percent(before as f64 / 100., 0)),
                    one("You’ve sent {a} prompts since.", count(r.prompts)),
                )
            } else {
                (
                    two("{a} prompts since {b}.", count(r.prompts), date(app, r.daily[0].0)),
                    String::new(),
                )
            }
        }
        Card::Families => {
            let a = family(r.leaders[0]).into();
            if r.switches == 0 {
                (one("You stuck with {a}.", a), String::new())
            } else {
                let caption = match r.switches {
                    1 => t(app, "You switched once.", &[]),
                    2 => t(app, "You switched twice.", &[]),
                    n => one("You switched {a} times.", count(n)),
                };
                (two("{a} or {b}?", a, family(r.leaders[1]).into()), caption)
            }
        }
        Card::MainModel => {
            let ranking = &r.models.as_ref().unwrap().ranking;
            let (model, n) = &ranking[0];
            let caption = ranking
                .get(1)
                .filter(|v| v.1 == *n)
                .map(|v| one("So was {a}.", v.0.name.clone()))
                .unwrap_or_default();
            (two("{a} was your main model for {b} days.", model.name.clone(), count(*n)), caption)
        }
        Card::Spend => {
            let spend = r.spend.as_ref().unwrap();
            let caption = if let Some((a, b, share)) = spend.contrast {
                t(
                    app,
                    "You prompted {a} most, but {b} accounted for {share} of the cost.",
                    &[
                        ("a", family(a).into()),
                        ("b", family(b).into()),
                        ("share", f.percent(share, 0).into()),
                    ],
                )
            } else if let Some((d, amount)) = spend.peak {
                two("Your most expensive day was {a} at {b}.", date(app, d), money(app, amount))
            } else {
                String::new()
            };
            (
                one("You ran at least {a} worth of agents in T3 Code.", money(app, spend.total)),
                caption,
            )
        }
        Card::Machines => {
            let spend = r.spend.as_ref().unwrap();
            if m.disk {
                let heading = if m.complete {
                    "You spent {a} on coding agents."
                } else {
                    "Your tools came to at least {a}."
                };
                (
                    one(heading, money(app, m.usd)),
                    if m.complete {
                        one("{a} of it was in T3 Code.", f.percent(m.t3 / m.usd, 0))
                    } else {
                        one("At least {a} was in T3 Code.", money(app, m.t3))
                    },
                )
            } else if let Some(top) = spend.top {
                (
                    one("You outspent {a} of people in T3 Code.", place(app, 100. - top)),
                    one("{a} at API prices from Nov 22 to Dec 21.", money(app, spend.recent)),
                )
            } else {
                (
                    one("You spent the most on {a}.", m.list[0].label.clone()),
                    one("At API prices since {a}.", date(app, spend.start)),
                )
            }
        }
        Card::Launches => {
            let first = &r.launches[0];
            let name = first.model.name.clone();
            (
                if first.hours <= 1. {
                    one("You tried {a} within the hour.", name)
                } else {
                    two(
                        "It took you {a} hours to try {b}.",
                        count(first.hours.round() as usize),
                        name,
                    )
                },
                t(app, "Time from release to your first prompt.", &[]),
            )
        }
        Card::Handoffs => {
            let p = &r.handoffs[0];
            (
                two("{a} works for {b}.", p.to.name.clone(), p.from.name.clone()),
                two("{a} gave it {b} tasks.", p.from.name.clone(), count(p.tasks)),
            )
        }
        Card::Hours => {
            let hrs = r.hours.as_ref().unwrap();
            let busy = hour(app, hrs.busiest);
            if let Some((a, b)) = hrs.quiet {
                (
                    two("You barely prompt from {a} to {b}.", hour(app, a), hour(app, a + b)),
                    one("You’re busiest at {a}.", busy),
                )
            } else {
                (one("{a} is your hour.", busy), String::new())
            }
        }
        Card::PromptsPerDay => {
            let trend = r.trend.as_ref().unwrap();
            let avg = |i: usize| count(trend.bars[i].1.unwrap().round() as usize);
            let title = if let Some((a, b)) = trend.change {
                two("You went from {a} to {b} prompts a day.", avg(a), avg(b))
            } else {
                one("At your peak you sent {a} prompts a day.", avg(trend.peak))
            };
            let each = (trend.bars[trend.peak].1.unwrap() / 16.).ceil() as usize;
            (
                title,
                if each > 1 {
                    one("Each block is {a} prompts on an average day.", count(each))
                } else {
                    t(app, "Each block is one prompt on an average day.", &[])
                },
            )
        }
        Card::Ranking => {
            let best = ranking(r).unwrap();
            (
                sentence(app, best),
                two(
                    "Top {a}. Typical is {b}.",
                    place(app, best.top),
                    stat(app, best, best.typical),
                ),
            )
        }
        Card::Agents => (
            one("You had {a} agents running at once.", count(r.peak.runs.len())),
            f.date_time(r.peak.at),
        ),
        Card::Away => {
            let a = r.away.as_ref().unwrap();
            (
                one(
                    "Your agents did {a} hours of work without you.",
                    count(a.hours.round() as usize),
                ),
                two(
                    "You sent no prompts for {a} hours. Up to {b} agents ran at once.",
                    count(((a.end - a.start) as f64 / HOUR as f64).round() as usize),
                    count(a.lanes.len()),
                ),
            )
        }
        Card::LongestThread => (
            one("One thread. {a} prompts.", count(r.longest.as_ref().unwrap().count)),
            t(app, "Each block is one prompt.", &[]),
        ),
        Card::Workday => {
            let d = r.workday.as_ref().unwrap();
            (
                one("Your agents worked {a} hours in one day.", count(d.hours.round() as usize)),
                two("{a}, across {b} threads.", date(app, d.day), count(d.threads.len())),
            )
        }
        Card::Title => {
            let caption = if let Some(best) = r.ranks.first() {
                two(
                    "{a} That’s more than {b} of people.",
                    sentence(app, best),
                    place(app, 100. - best.top),
                )
            } else {
                one("{a} prompts this year.", count(r.prompts))
            };
            (one("You’re the {a}.", t(app, r.title, &[])), caption)
        }
        Card::Finale => unreachable!(),
    }
}

pub(super) fn draw(
    v: &mut Canvas,
    app: &App,
    s: &Story,
    r: &Report,
    card: Card,
    top: f32,
    bottom: f32,
) {
    let (x, w, h) = (v.pad, v.span(), bottom - top);
    if h < 40. {
        return;
    }
    let fs = if v.small { 13. } else { 17. };
    let baseline = bottom - 32.;
    let mut tooltip = None;
    match card {
        Card::Start => {
            let first = r.daily[0].0;
            let first_at = days(FIRST, first) as f32;
            let step = w / 355.;
            let mut marker = top;
            let mut daily = [0.; 355];
            let values = if r.before.is_some() {
                &*STARTED
            } else {
                let max = r.daily.iter().map(|v| v.1).max().unwrap() as f32;
                for &(date, count) in &r.daily {
                    if let Some(value) = daily.get_mut(days(FIRST, date) as usize) {
                        *value = count as f32 / max
                    }
                }
                &daily
            };
            for (i, &ratio) in values.iter().enumerate() {
                let at = i as f32;
                let height = (h - 56.) * ratio * v.spring(0.14 + at / 470.);
                let col = if at <= first_at { v.accent } else { v.ink };
                v.rect([x + at * step, baseline - height, (step * 0.69).max(0.8), height], 0., col);
                if at == first_at {
                    marker = baseline - height
                }
            }
            let mx = x + first_at * step;
            v.rect([mx - 2., marker - 8., 4., baseline - marker + 8.], 1., v.accent);
            v.rect([mx - 6., marker - 14., 12., 12.], 6., v.accent);
            let label = date(app, first);
            v.line(
                &label,
                (mx - width(&label, fs) * 0.5).clamp(x, x + w - width(&label, fs)),
                marker - 44.,
                fs,
                v.accent,
            );
            months(v, app, baseline + 9.);
        }
        Card::Families => {
            let mut families: Vec<_> =
                r.periods.iter().flat_map(|p| p.shares.iter().map(|s| s.0)).collect();
            families.sort();
            families.dedup();
            let mut left = x;
            for f in families {
                let name = family(f);
                let label = fit(name, fs, w * 0.2);
                if left + width(name, label) + 18. > x + w {
                    break;
                }
                v.rect([left, top + 4., 11., 11.], 5.5, color(f));
                v.line(name, left + 17., top, label, v.ink);
                left += width(name, label) + 36.;
            }
            let step = w / r.periods.len() as f32;
            for (i, p) in r.periods.iter().enumerate() {
                let mut y = baseline;
                for &(f, share) in &p.shares {
                    let height = (h - 80.)
                        * share as f32
                        * v.spring(0.12 + 0.46 * i as f32 / r.periods.len() as f32);
                    y -= height;
                    v.rect([x + i as f32 * step, y, step * 0.9, height - 2.], 3., color(f));
                }
                let name = period(app, r, p.start);
                if i % ((width(&name, fs) + 5.) / step).ceil().max(1.) as usize == 0 {
                    v.line(name, x + i as f32 * step, baseline + 8., fs, v.dim())
                }
            }
        }
        Card::MainModel => {
            let m = r.models.as_ref().unwrap();
            let count = m.ranking.len().min(7);
            let dy = ((h - 35.) / count as f32).min(98.);
            let start = days(FIRST, m.days[0].0);
            let step = w / (days(FIRST, m.days.last().unwrap().0) - start + 1) as f32;
            for (i, (model, n)) in m.ranking.iter().take(count).enumerate() {
                let y = top + i as f32 * dy;
                let col = if i == 0 { v.accent } else { v.ink };
                let size = (dy * 0.34).min(26.);
                v.line(&model.name, x, y, size, col);
                let num = tr(app).count(*n as i64);
                v.line(&num, x + w - width(&num, size), y, size, col);
                let bottom = y + dy * 0.85;
                v.rect([x, bottom - 1., w, 1.], 0., col.alpha(0.2));
                for (d, name) in &m.days {
                    if model.name != *name {
                        continue;
                    }
                    let offset = (days(FIRST, *d) - start) as f32 * step;
                    let height = dy * 0.39 * v.spring(0.14 + offset / w * 0.5);
                    v.rect([x + offset, bottom - height, (step * 0.76).max(1.), height], 0.6, col);
                }
            }
            v.line(date(app, m.days[0].0), x, baseline + 6., fs, v.dim());
            let last = date(app, m.days.last().unwrap().0);
            v.line(&last, x + w - width(&last, fs), baseline + 6., fs, v.dim());
        }
        Card::Spend => notes(v, app, r.spend.as_ref().unwrap(), top, bottom),
        Card::Machines => computers(v, app, &s.machines, top, bottom),
        Card::Launches => {
            let list = &r.launches[..r.launches.len().min(8)];
            let scale = (1. + list.last().unwrap().hours.max(36.)).ln();
            let dy = (h / list.len() as f32).min(100.);
            for (i, l) in list.iter().enumerate() {
                let y = top + dy * i as f32;
                let col = if i == 0 { v.accent } else { v.ink };
                let wait = if l.hours < 1. {
                    format!("{} min", (l.hours * 60.).round().max(1.))
                } else if l.hours < 48. {
                    format!("{} h", l.hours.round())
                } else {
                    format!("{} d", (l.hours / 24.).round())
                };
                let size = (dy * 0.38).min(if v.small { 21. } else { 31. });
                v.line(&l.model.name, x, y, fit(&l.model.name, size, w * 0.68), col);
                v.line(&wait, x + w - width(&wait, size), y, size, col);
                let bh = dy * 0.25;
                let length = bh + (w - bh) * ((1. + l.hours).ln() / scale) as f32;
                let by = y + dy * 0.52;
                v.rect([x, by, w, bh], bh * 0.5, v.ink.alpha(0.12));
                v.rect([x, by, length * v.spring(0.14 + i as f32 * 0.08), bh], bh * 0.5, col);
                if s.hover.is_some_and(|[_, py]| py >= y && py < y + dy) {
                    tooltip = Some(tr(app).date_time(l.tried))
                }
            }
        }
        Card::Handoffs => ribbons(v, r, top, bottom),
        Card::Hours => sunset(v, app, r.hours.as_ref().unwrap(), top, bottom),
        Card::PromptsPerDay => {
            let trend = r.trend.as_ref().unwrap();
            let step = w / trend.bars.len() as f32;
            let max = trend.bars[trend.peak].1.unwrap();
            let each = (max / 16.).ceil();
            let block = ((h - 66.) / (max / each).round() as f32).min(step);
            for (i, (d, value)) in trend.bars.iter().enumerate() {
                let col = if trend.change.map_or(i == trend.peak, |(a, b)| i == a || i == b) {
                    v.accent
                } else {
                    v.ink
                };
                let left = x + i as f32 * step;
                let n = (value.unwrap_or(0.) / each).round() as usize;
                for j in 0..n {
                    let p = v.spring(0.12 + 0.023 * (i + j) as f32);
                    let y = baseline - block * (j + 1) as f32 - (1. - p) * h * 0.45;
                    v.rect([left, y, step * 0.89, block * 0.89], 3., col.alpha(p.clamp(0., 1.)));
                }
                let name = period(app, r, *d);
                if step > width(&name, fs) || i % 3 == 0 {
                    v.line(name, left, baseline + 8., fs, v.ink)
                }
                if let Some(avg) = value {
                    v.line(
                        format!("{}", avg.round()),
                        left,
                        baseline - block * n as f32 - 27.,
                        fs,
                        col,
                    )
                }
            }
        }
        Card::Ranking => {
            let best = ranking(r).unwrap();
            let lit = best.top.round().max(1.) as usize;
            let cols = if v.small { 10 } else { 20 };
            let unit = (w / cols as f32).min((h - 44.) / (100 / cols) as f32);
            let left = x + (w - unit * cols as f32) / 2.;
            for i in 0..100 {
                let p = v.spring(0.13 + i as f32 * 0.007);
                let size = unit * 0.81 * p;
                let mid = left + unit * ((i % cols) as f32 + 0.5);
                let y = top + unit * ((i / cols) as f32 + 0.5);
                let col = if i < lit { v.accent } else { v.bg.mix(v.ink, 0.23) };
                v.rect([mid - size / 2., y - size / 2., size, size], size / 2., col);
            }
            v.center(&t(app, "Nov 22 to Dec 21, 2026", &[]), v.w / 2., baseline + 6., fs, v.dim())
        }
        Card::Agents | Card::Away => {
            let (a, b, rows) = if card == Card::Away {
                let away = r.away.as_ref().unwrap();
                (away.start, away.end, away.lanes.iter().map(Vec::as_slice).collect::<Vec<_>>())
            } else {
                let runs = &r.peak.runs;
                (
                    runs.iter().map(|v| v.start).min().unwrap(),
                    runs.iter().map(|v| v.end).max().unwrap(),
                    runs.iter().map(std::slice::from_ref).collect(),
                )
            };
            let scale = w / (b - a) as f32;
            let dy = (h - 42.) / rows.len() as f32;
            let mark = x + (r.peak.at - a) as f32 * scale;
            for (i, lane) in rows.iter().enumerate() {
                let y = top + i as f32 * dy;
                for run in *lane {
                    let from = x + scale * (run.start - a) as f32;
                    let len = scale
                        * (run.end - run.start) as f32
                        * v.spring(0.14 + 0.46 * i as f32 / rows.len() as f32);
                    let height = (dy * 0.7).min(46.);
                    let hover = s.hover.is_some_and(|[px, py]| {
                        py >= y && py < y + dy && px >= from && px <= from + len
                    });
                    if hover {
                        tooltip = s.titles.get(&run.id).cloned()
                    }
                    let col = if card == Card::Agents || hover { v.ink } else { v.accent };
                    v.rect([from, y, len, height], 2., col);
                    if card == Card::Agents {
                        v.rect([mark, y, from + len - mark, height], 1., v.accent)
                    }
                }
            }
            if card == Card::Agents {
                v.rect([mark, top - 9., 2., h - 28.], 1., v.ink)
            }
            v.line(tr(app).time(a), x, baseline + 4., fs, v.ink);
            let end = tr(app).time(b);
            v.line(&end, x + w - width(&end, fs), baseline + 4., fs, v.ink);
        }
        Card::LongestThread => {
            let longest = r.longest.as_ref().unwrap();
            let cols = ((longest.count as f32 * w / (h - 35.)).sqrt().ceil() as usize).max(1);
            let rows = longest.count.div_ceil(cols);
            let dx = w / cols as f32;
            let dy = (h - 36.) / rows as f32;
            let mut i = 0;
            for (j, (day, n)) in longest.days.iter().enumerate() {
                for _ in 0..*n {
                    let row = i / cols;
                    let col = if row.is_multiple_of(2) { i % cols } else { cols - 1 - i % cols };
                    let x = x + dx * col as f32;
                    let y = top + dy * row as f32;
                    let p = v.spring(0.1 + i as f32 / longest.count as f32 * 0.86);
                    let color = if j % 2 == 0 { v.ink } else { v.accent };
                    v.rect([x, y, dx * 0.91, dy * 0.91 * p], (dx * 0.13).min(4.), color);
                    if s.hover
                        .is_some_and(|[px, py]| px >= x && px <= x + dx && py >= y && py <= y + dy)
                    {
                        tooltip = Some(
                            s.titles.get(&longest.id).cloned().unwrap_or_else(|| date(app, *day)),
                        )
                    }
                    i += 1;
                }
            }
            v.line(date(app, longest.days[0].0), x, baseline + 6., fs, v.ink);
            let last = date(app, longest.days.last().unwrap().0);
            v.line(&last, x + w - width(&last, fs), baseline + 6., fs, v.ink);
        }
        Card::Workday => tooltip = rings(v, s, r.workday.as_ref().unwrap(), top, bottom),
        Card::Title => city(v, app, r, top, bottom),
        Card::Finale => {}
    }
    if let Some(label) = tooltip
        && let Some([mx, my]) = s.hover
    {
        let short = label.chars().take(68).collect::<String>();
        let size = fit(&short, 16., w - 24.).max(11.);
        let tw = (width(&short, size) + 24.).min(w);
        let left = (mx - tw / 2.).clamp(x, x + w - tw);
        v.add(
            el().absolute(left, my - 46.)
                .size(tw, 36.)
                .radius(9.)
                .fill(v.ink)
                .center()
                .child(text(short).font(style(size)).color(v.bg).truncate()),
        );
    }
}
fn months(v: &mut Canvas, app: &App, y: f32) {
    for i in 0..12 {
        if v.small && i % 2 != 0 {
            continue;
        }
        let s = jiff::civil::date(2026, i + 1, 1).strftime("%b").to_string();
        v.line(
            t(app, &s, &[]),
            v.pad + v.span() * i as f32 / 12.,
            y,
            if v.small { 13. } else { 16. },
            v.dim(),
        );
    }
}

fn notes(v: &mut Canvas, app: &App, s: &Spend, top: f32, bottom: f32) {
    let mut stacks: Vec<_> = s.models.iter().map(|(m, n)| (m.name.clone(), *n)).collect();
    if s.rest >= 1. || stacks.is_empty() {
        stacks.push((t(app, "Other", &[]), s.rest))
    }
    let max = stacks.iter().map(|p| p.1).fold(1., f64::max);
    let step = v.span() / stacks.len() as f32;
    let base = bottom - 78.;
    let bw = (step * 0.84).min((bottom - top) * 0.94);
    let depth = bw * 0.16;
    let green = rgb(0xAAE6AF);
    let edge = rgb(0x224C38);
    let paper = rgb(0xFFE5A6);
    for (i, (name, usd)) in stacks.iter().enumerate() {
        let p = v.spring(0.13 + 0.095 * i as f32);
        let mid = v.pad + step * (i as f32 + 0.5);
        let x = mid - bw * 0.5;
        let height = (base - top - depth * 1.6).max(0.) * (*usd / max).sqrt() as f32 * p;
        let y = base - height;
        v.rect([x, y, bw, height], 2., green);
        for j in 0..(height / 4.) as usize {
            v.rect([x, y + j as f32 * 4., bw, 1.4], 0., edge)
        }
        v.poly(
            [
                [x + bw, y],
                [x + bw + depth * 0.41, y - depth],
                [x + bw + depth * 0.41, base - depth],
                [x + bw, base],
            ],
            rgb(0x508362),
        );
        for (inset, c) in [(0., green), (0.042, edge), (0.066, green), (0.082, edge)] {
            let left = x + inset * bw;
            let right = x + bw - inset * bw;
            let by = y - inset * depth * 1.55;
            let ty = y - depth + inset * depth * 1.55;
            v.poly(
                [[left, by], [right, by], [right + depth * 0.41, ty], [left + depth * 0.41, ty]],
                c,
            );
        }
        for u in [0.19, 0.86] {
            v.rect(
                [x + bw * u - depth * 0.26, y - depth * 0.75, depth * 0.52, depth * 0.52],
                depth * 0.25,
                green,
            )
        }
        let band = bw * 0.275;
        v.rect([mid - band / 2., y, band, height], 0., rgb(0xE9BB72));
        v.poly(
            [
                [mid - band / 2., y],
                [mid + band / 2., y],
                [mid + band / 2. + depth * 0.41, y - depth],
                [mid - band / 2. + depth * 0.41, y - depth],
            ],
            paper,
        );
        for dx in [-0.37, 0.37] {
            v.rect([mid + band * dx, y, 1., height], 0., edge.alpha(0.5))
        }
        let val = money(app, *usd);
        v.center(
            &val,
            mid,
            base + 8.,
            fit(&val, if v.small { 19. } else { 27. }, step * 0.95),
            v.accent,
        );
        v.center(
            name,
            mid,
            base + if v.small { 31. } else { 40. },
            fit(name, if v.small { 13. } else { 19. }, step * 0.98),
            v.ink,
        );
    }
    let dates = if s.start == s.end {
        date(app, s.start)
    } else {
        format!("{} - {}", date(app, s.start), date(app, s.end))
    };
    let label = t(app, "API prices for {dates}, not what you paid.", &[("dates", dates.into())]);
    v.center(&label, v.w / 2., bottom - 9., fit(&label, 15., v.span()), v.dim());
}
fn computers(v: &mut Canvas, app: &App, m: &machines::Machines, top: f32, bottom: f32) {
    let count = m.list.len().min(if v.small { 2 } else { 4 });
    let step = v.span() / count as f32;
    for (i, pc) in m.list.iter().take(count).enumerate() {
        let mid = v.pad + step * (i as f32 + 0.5);
        let size = (step * 0.84).min((bottom - top - 60.) * 1.04);
        let u = size / 100.;
        let x = mid - size / 2.;
        let y = bottom - size * 0.94 - 55.;
        let shell = rgb(0xFFF1CB);
        let edge = rgb(0xB27435);
        let dark = rgb(0x1D1731);
        for (a, b, c, d, r, col) in [
            (6., 88., 88., 6., 2., dark),
            (9., 80., 82., 11., 3., edge),
            (1., 3., 100., 83., 8., dark),
            (0., 0., 99., 83., 7., shell),
            (6., 5., 87., 61., 5., edge),
            (7., 7., 85., 60., 5., dark),
            (10., 10., 79., 54., 4., rgb(0x2F2853)),
            (57., 73., 32., 2., 1., dark),
            (12., 71., 7., 6., 1., edge),
            (13., 72., 5., 4., 1., v.accent),
        ] {
            v.rect([x + a * u, y + b * u, c * u, d * u], r * u, col);
        }
        let pct = pc.t3 / pc.usd;
        for i in 0..100 {
            let lit = (i as f64) < pct * 100. * v.spring(0.12 + i as f32 * 0.006) as f64;
            let col = if lit { rgb(0x66CCFF) } else { rgb(0x574E7A) };
            v.rect(
                [
                    x + (13. + (i % 10) as f32 * 7.35) * u,
                    y + (14. + (9 - i / 10) as f32 * 4.7) * u,
                    6.1 * u,
                    3.6 * u,
                ],
                0.55 * u,
                col,
            );
        }
        let label = format!("{}  ·  {}", pc.label, money(app, pc.usd));
        v.center(
            &label,
            mid,
            bottom - 38.,
            fit(&label, if v.small { 18. } else { 24. }, step * 0.95),
            v.ink,
        );
    }
}
fn ribbons(v: &mut Canvas, r: &Report, top: f32, bottom: f32) {
    let mut left = IndexMap::<&str, (usize, f32)>::new();
    let mut right = left.clone();
    let mut total = 0;
    for p in &r.handoffs {
        left.entry(&p.from.name).or_default().0 += p.tasks;
        right.entry(&p.to.name).or_default().0 += p.tasks;
        total += p.tasks;
    }
    let h = bottom - top - 8.;
    let n = left.len().max(right.len());
    let unit = h * 0.76 / total as f32;
    let step = if v.small { 0.236 } else { 0.175 } * v.span();
    let a = v.pad + step;
    let b = v.w - a;
    for (map, x) in [(&mut left, v.pad), (&mut right, b + 13.)] {
        let mut y = top;
        let gap = (h - total as f32 * unit) / map.len().saturating_sub(1).max(1) as f32;
        for (name, (n1, start)) in map.iter_mut() {
            *start = y;
            let height = *n1 as f32 * unit;
            let size = fit(name, if v.small { 15. } else { 24. }, step - 16.).min(h / n as f32);
            v.line(*name, x, y + height / 2. - size / 2., size, v.ink);
            y += height + gap;
        }
    }
    for (i, p) in r.handoffs.iter().enumerate() {
        let l = &mut left.get_mut(p.from.name.as_str()).unwrap().1;
        let r = &mut right.get_mut(p.to.name.as_str()).unwrap().1;
        let height = p.tasks as f32 * unit;
        let mut points = vec![];
        let progress = v.spring(0.12 + i as f32 * 0.045).min(1.);
        for j in 0..=48 {
            let t = j as f32 / 48. * progress;
            let y = *l + (*r - *l) * t * t * (3. - 2. * t);
            points.push([a + (b - a) * t, y])
        }
        let lower: Vec<_> = points.iter().rev().map(|[x, y]| [*x, *y + height * 0.97]).collect();
        points.extend(lower);
        let c = color(p.from.family);
        v.poly(points, c.alpha(if i == 0 { 0.92 } else { 0.61 }));
        v.rect([a - 6., *l, 6., height - 1.], 1., c);
        v.rect([b, *r, 6., height - 1.], 1., color(p.to.family));
        *l += height;
        *r += height;
    }
}
fn sunset(v: &mut Canvas, app: &App, hours: &Hours, top: f32, bottom: f32) {
    let max = hours.counts[hours.busiest] as f32;
    let step = v.w / 24.;
    let base = bottom - 31.;
    let point = |x: f32| {
        let h = x / step - 0.5;
        let i = h.floor() as i32;
        let t = h - i as f32;
        let n = |j: i32| hours.counts[j.rem_euclid(24) as usize] as f32 / max;
        let y = n(i) + (n(i + 1) - n(i)) * t * t * (3. - 2. * t);
        base - (base - top - 36.) * y
    };
    for i in 0..(v.w / 3.).ceil() as usize {
        let x = i as f32 * 3.;
        let y = point(x);
        let day = (x / v.w * std::f32::consts::PI).sin().powi(2);
        let col = if day < 0.54 {
            rgb(0x392079).mix(rgb(0xD72F56), day / 0.54)
        } else {
            rgb(0xD72F56).mix(rgb(0xFFAA2E), (day - 0.54) / 0.46)
        };
        let height = (base - y) * v.spring(0.13 + x / v.w * 0.58);
        v.rect([x, base - height, 2.45, height], 1., col);
    }
    let x = step * (hours.busiest as f32 + 0.5);
    let label = hour(app, hours.busiest);
    let size = if v.small { 17. } else { 23. };
    v.rect([x - 1., top + 30., 2., base - top - 30.], 1., v.ink);
    v.rect([x - 6., top + 30., 12., 12.], 6., v.ink);
    v.line(
        &label,
        (x - width(&label, size) / 2.).clamp(4., v.w - width(&label, size) - 4.),
        top,
        size,
        v.ink,
    );
    for i in (0..24).step_by(if v.small { 6 } else { 3 }) {
        v.line(hour(app, i), step * i as f32 + 7., base + 10., 14., v.dim())
    }
}

fn rings(v: &mut Canvas, s: &Story, d: &Workday, top: f32, bottom: f32) -> Option<String> {
    let size = (bottom - top - 12.).min(v.span());
    let (x, y) = (v.w * 0.5, (top + bottom) / 2.);
    let laps = (d.hours / 24.).ceil() as usize;
    let dr = size * 0.37 / laps as f32;
    let mut start = 0.;
    let mut tooltip = None;
    for (i, (id, hours)) in d.threads.iter().enumerate() {
        let end = start + *hours as f32;
        let mut at = start;
        while at < end {
            let lap = (at / 24.).floor();
            let r = size * 0.13 + dr * (lap + 0.5);
            let to = end.min((lap + 1.) * 24.);
            let a = (at % 24.) / 24. * TAU - FRAC_PI_2;
            let b = a + (to - at) / 24. * TAU * v.spring(0.12 + 0.12 * lap + 0.04 * i as f32);
            let path: Vec<_> = (0..=96)
                .map(|j| {
                    let angle = a + (b - a) * j as f32 / 96.;
                    [x + angle.cos() * r, y + angle.sin() * r]
                })
                .collect();
            let color = if lap == 0. { v.ink } else { v.accent };
            v.stroke(path, dr * 0.91, color.mix(v.bg, (i % 2) as f32 * 0.21));
            if let Some([mx, my]) = s.hover {
                let angle = ((my - y).atan2(mx - x) + FRAC_PI_2).rem_euclid(TAU) - FRAC_PI_2;
                if angle >= a && angle <= b && ((mx - x).hypot(my - y) - r).abs() < dr * 0.5 {
                    tooltip = s.titles.get(id).cloned()
                }
            }
            at = to;
        }
        start = end;
    }
    let label = format!("{}h", d.hours.round());
    let fs = fit(&label, 38., size * 0.21);
    v.center(&label, x, y - fs * 0.55, fs, v.ink);
    tooltip
}
fn city(v: &mut Canvas, app: &App, r: &Report, top: f32, bottom: f32) {
    let n = r.daily.len();
    let rows = ((n as f32 * 0.22).sqrt().ceil() as usize).max(1);
    let cols = n.div_ceil(rows);
    let step = v.span() / (cols as f32 + 0.5);
    let half = step.min((bottom - top) * 0.29) * 0.48;
    let depth = (half * 0.44).min((bottom - top) * 0.34 / rows as f32);
    let (index, (_, best)) = r.daily.iter().enumerate().max_by_key(|p| p.1.1).unwrap();
    let mut marker = [0., 0.];
    for (i, (_, num)) in r.daily.iter().enumerate() {
        let row = i / cols;
        let x = v.pad + step * ((i % cols) as f32 + 0.5 + (row % 2) as f32 * 0.5);
        let base = bottom - depth * (rows - row) as f32;
        let peak = i == index;
        let h = (bottom - top)
            * 0.56
            * (*num as f32 / *best as f32).powf(1.35)
            * v.spring(0.15 + i as f32 / n as f32 * 0.72);
        let y = base - h;
        let col = if peak {
            v.accent
        } else {
            rgb(0xAA98FF).mix(rgb(0x795AE7), ((i * 7) % 13) as f32 / 16.)
        };
        v.poly(
            [[x - half, y], [x, y + depth], [x, base + depth], [x - half, base]],
            col.mix(rgb(0x1A075F), 0.34),
        );
        v.poly([[x, y + depth], [x + half, y], [x + half, base], [x, base + depth]], col);
        v.poly(
            [[x - half, y], [x, y - depth], [x + half, y], [x, y + depth]],
            col.mix(rgb(0xFFFFFF), 0.38),
        );
        if peak {
            marker = [x, y - depth]
        }
    }
    let [x, y] = marker;
    let label = t(
        app,
        "{n} prompts on {day}",
        &[("n", tr(app).count(*best as i64).into()), ("day", date(app, r.daily[index].0).into())],
    );
    let fs = if v.small { 16. } else { 21. };
    v.rect([x - 1., top + 30., 2., y - top - 30.], 1., v.accent);
    v.line(
        &label,
        (x - width(&label, fs) / 2.).clamp(v.pad, v.w - v.pad - width(&label, fs)),
        top,
        fs,
        v.accent,
    );
}
