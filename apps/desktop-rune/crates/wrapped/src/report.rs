//! The same event windows, tie breaks and thresholds as packages/shared/src/wrappedReport.ts.
use indexmap::IndexMap;
use jiff::{
    Timestamp,
    civil::{Date, date},
    tz::TimeZone,
};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

mod spend;
pub use spend::*;

pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;
pub const FIRST: Date = date(2026, 1, 1);
pub const COMPARED: i64 = 1_795_305_600_000;
pub const MIN: usize = 20;

#[derive(serde::Serialize, Deserialize)]
pub struct Everyone {
    stats: HashMap<String, Vec<f64>>,
    pub started: Vec<f64>,
    launched: serde_json::Map<String, serde_json::Value>,
}
// The fixed December snapshot in packages/shared/src/wrappedEveryone.ts.
pub static EVERYONE: LazyLock<Everyone> =
    LazyLock::new(|| serde_json::from_str(include_str!("everyone.json")).unwrap());

#[derive(
    serde::Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "lowercase")]
pub enum Family {
    Claude,
    Codex,
    Gemini,
    Cursor,
    Opencode,
    Kiro,
    Muse,
    Pi,
    Fx,
    #[serde(other)]
    Other,
}
#[derive(serde::Serialize, Deserialize, Clone, Debug)]
pub struct Model {
    pub name: String,
    pub family: Family,
}
impl Model {
    fn normalized(&self) -> Self {
        let mut name = self.name.strip_prefix("Claude ").unwrap_or(&self.name);
        for effort in [" (Minimal)", " (Low)", " (Medium)", " (High)", " (Max)"] {
            if let Some(short) = name.strip_suffix(effort) {
                name = short;
                break;
            }
        }
        let mut name = if name == "Gemini Neon" { "Gemini 4 Neon" } else { name }.to_string();
        if let Some((version, rest)) = name.strip_prefix("GPT-").and_then(|s| s.split_once('-'))
            && version.chars().all(|c| c.is_ascii_digit() || c == '.')
            && rest.split('-').all(|word| {
                word.len() > 1
                    && word.as_bytes()[0].is_ascii_uppercase()
                    && word[1..].bytes().all(|b| b.is_ascii_lowercase())
            })
        {
            name = format!("GPT-{version} {}", rest.replace('-', " "));
        }
        Self { name, family: self.family }
    }
}
#[derive(serde::Serialize, Deserialize)]
struct Sent {
    t: usize,
    at: i64,
    f: Family,
    m: Option<usize>,
    phone: Option<u8>,
    untyped: Option<u8>,
}
#[derive(serde::Serialize, Deserialize)]
struct Task {
    t: usize,
    at: i64,
    from: Option<usize>,
    to: Option<usize>,
}
#[derive(serde::Serialize, Deserialize)]
pub struct History {
    threads: Vec<String>,
    models: Vec<Model>,
    prompts: Vec<Sent>,
    settled: Vec<(usize, i64)>,
    turns: Vec<(usize, i64, i64)>,
    tasks: Vec<Task>,
    pub spend: Option<Costs>,
}
#[derive(Clone, Copy)]
struct Prompt<'a> {
    id: &'a str,
    at: i64,
    day: Date,
    hour: usize,
    family: Family,
    model: Option<&'a Model>,
    phone: bool,
    typed: bool,
}
#[derive(Debug, Clone)]
pub struct Run {
    pub id: String,
    pub start: i64,
    pub end: i64,
}
pub struct Peak {
    pub at: i64,
    pub runs: Vec<Run>,
}
pub struct Away {
    pub start: i64,
    pub end: i64,
    pub hours: f64,
    pub lanes: Vec<Vec<Run>>,
}
pub struct Workday {
    pub day: Date,
    pub hours: f64,
    pub threads: Vec<(String, f64)>,
}
pub struct Longest {
    pub id: String,
    pub count: usize,
    pub days: Vec<(Date, usize)>,
}
pub struct Launch {
    pub model: Model,
    pub tried: i64,
    pub hours: f64,
}
pub struct Hours {
    pub counts: [usize; 24],
    pub busiest: usize,
    pub quiet: Option<(usize, usize)>,
}
pub struct Models {
    pub days: Vec<(Date, String)>,
    pub ranking: Vec<(Model, usize)>,
}
pub struct Handoff {
    pub from: Model,
    pub to: Model,
    pub tasks: usize,
}
#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Unit {
    Month,
    Week,
    Day,
}
pub struct Period {
    pub start: Date,
    pub shares: Vec<(Family, f64)>,
    pub average: Option<f64>,
    named: bool,
}
pub struct Trend {
    pub bars: Vec<(Date, Option<f64>)>,
    pub peak: usize,
    pub change: Option<(usize, usize)>,
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Stat {
    Agents,
    Handoffs,
    Minutes,
    Busiest,
    Night,
    Early,
    Weekend,
    Phone,
}
pub struct Rank {
    pub stat: Stat,
    pub value: f64,
    pub typical: f64,
    pub top: f64,
}
pub struct Report {
    pub prompts: usize,
    pub settled: usize,
    pub daily: Vec<(Date, usize)>,
    pub unit: Unit,
    pub before: Option<usize>,
    pub periods: Vec<Period>,
    pub trend: Option<Trend>,
    pub leaders: Vec<Family>,
    pub switches: usize,
    pub models: Option<Models>,
    pub launches: Vec<Launch>,
    pub handoffs: Vec<Handoff>,
    pub hours: Option<Hours>,
    pub ranks: Vec<Rank>,
    pub peak: Peak,
    pub away: Option<Away>,
    pub workday: Option<Workday>,
    pub longest: Option<Longest>,
    pub spend: Option<Spend>,
    pub title: &'static str,
}

fn local(at: i64, zone: &TimeZone) -> (Date, usize) {
    let z = Timestamp::from_millisecond(at).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned(zone.clone());
    let day = if z.hour() < 6 { z.date().yesterday().unwrap_or(FIRST) } else { z.date() };
    (day.max(FIRST), z.hour() as usize)
}
pub fn days(a: Date, b: Date) -> i64 {
    a.until(b).unwrap().get_days() as i64
}
pub fn cutoff(index: usize, n: usize) -> f64 {
    50. * 0.002_f64.powf(index as f64 / (n - 1) as f64)
}
/// Multiple percentile cutoffs can land on one day. Keep its highest share.
pub static STARTED: LazyLock<[f32; 355]> = LazyLock::new(|| {
    let mut stops = std::collections::BTreeMap::from([(0, 0.), (355, 100.)]);
    for (i, &d) in EVERYONE.started.iter().enumerate().rev() {
        stops.insert(d as usize, cutoff(i, EVERYONE.started.len()));
    }
    std::array::from_fn(|day| {
        let (&a, &from) = stops.range(..=day).next_back().unwrap();
        let (&b, &to) = stops.range(day + 1..).next().unwrap();
        let share = from + (to - from) * (day - a) as f64 / (b - a) as f64;
        (share / 100.).sqrt() as f32
    })
});
fn top(value: f64, table: &[f64], linear: bool) -> Option<f64> {
    let i = table.iter().rposition(|&n| value >= n)?;
    let a = cutoff(i, table.len());
    let Some(&to) = table.get(i + 1) else { return Some(a) };
    let b = cutoff(i + 1, table.len());
    let from = table[i];
    Some(if linear {
        a + (b - a) * (value - from) / (to - from)
    } else {
        a * (b / a).powf((value / from).ln() / (to / from).ln())
    })
}
fn period_start(day: Date, unit: Unit) -> Date {
    match unit {
        Unit::Month => day.first_of_month(),
        Unit::Week => {
            day.checked_sub(jiff::Span::new().days(day.weekday().to_monday_zero_offset())).unwrap()
        }
        Unit::Day => day,
    }
}
fn periods(prompts: &[Prompt], unit: Unit) -> Vec<Period> {
    let (least, active, step) = match unit {
        Unit::Month => (20, 10, 31),
        Unit::Week => (8, 3, 7),
        Unit::Day => (3, 1, 1),
    };
    let mut grouped = IndexMap::<_, Vec<_>>::new();
    for p in prompts {
        grouped.entry(period_start(p.day, unit)).or_default().push(p);
    }
    let mut enough = grouped.iter().filter(|(_, v)| v.len() >= least).map(|(d, _)| *d);
    let Some(mut start) = enough.next() else { return vec![] };
    let end = enough.next_back().unwrap_or(start);
    let mut periods = vec![];
    while start <= end {
        let mut counts = HashMap::new();
        let mut days = HashSet::new();
        let list = &grouped.get(&start).filter(|v| v.len() >= least);
        let count = list.map_or(0, |v| v.len());
        if let Some(list) = list {
            for p in *list {
                *counts.entry(p.family).or_insert(0) += 1;
                days.insert(p.day);
            }
        }
        let mut shares: Vec<_> =
            counts.into_iter().map(|(f, n)| (f, n as f64 / count as f64)).collect();
        shares.sort_by_key(|s| s.0);
        periods.push(Period {
            start,
            shares,
            average: (count > 0).then(|| count as f64 / days.len() as f64),
            named: days.len() >= active,
        });
        start = period_start(start.checked_add(jiff::Span::new().days(step)).unwrap(), unit);
    }
    periods
}
fn trend(periods: &[Period], unit: Unit) -> Option<Trend> {
    let candidates = periods.iter().filter(|p| p.named);
    if candidates.clone().count() < 3 {
        return None;
    }
    let peak = candidates.rev().max_by(|a, b| a.average.unwrap().total_cmp(&b.average.unwrap()))?;
    let max = peak.average?;
    let bars: Vec<_> = periods.iter().map(|p| (p.start, p.average.filter(|v| *v <= max))).collect();
    let start = bars.iter().position(|b| b.1.is_some())?;
    let end = bars.iter().rposition(|b| b.1.is_some())?;
    let first = periods.iter().position(|p| p.named)?;
    let last = periods.iter().rposition(|p| p.named)?;
    let (a, b) = (bars[first].1?, bars[last].1?);
    let changed = unit != Unit::Day && a.round() != b.round() && (b / a >= 1.5 || b / a <= 0.67);
    if !changed && bars.iter().filter(|b| b.1.is_some_and(|v| v.round() == max.round())).count() > 1
    {
        return None;
    }
    Some(Trend {
        peak: bars.iter().position(|b| b.0 == peak.start)? - start,
        change: changed.then_some((first - start, last - start)),
        bars: bars[start..=end].to_vec(),
    })
}
fn peak(runs: &[Run]) -> Peak {
    let mut events: Vec<_> = runs.iter().flat_map(|r| [(r.start, 1), (r.end, -1)]).collect();
    events.sort_unstable();
    let (mut open, mut best, mut at) = (0, 0, 0);
    for (time, delta) in events {
        open += delta;
        if open > best {
            best = open;
            at = time
        }
    }
    let mut runs: Vec<_> = runs.iter().filter(|r| r.start <= at && r.end > at).cloned().collect();
    runs.sort_by_key(|r| r.start);
    Peak { at, runs }
}
fn away(prompts: &[&Prompt], runs: &[&Run]) -> Option<Away> {
    let mut best = None;
    let mut most = 0;
    for pair in prompts.windows(2) {
        let (start, end) = (pair[0].at, pair[1].at);
        if !(3 * HOUR..=16 * HOUR).contains(&(end - start)) {
            continue;
        }
        let clipped = runs.iter().filter(|r| r.end > start && r.start < end);
        let work: i64 = clipped.clone().map(|r| r.end.min(end) - r.start.max(start)).sum();
        if work > most && work > end - start {
            most = work;
            best = Some((start, end))
        }
    }
    let (start, end) = best?;
    let mut spans: Vec<_> = runs
        .iter()
        .filter(|r| r.end > start && r.start < end)
        .map(|r| Run { start: r.start.max(start), end: r.end.min(end), id: r.id.clone() })
        .collect();
    spans.sort_by_key(|r| r.start);
    let mut lanes: Vec<Vec<Run>> = vec![];
    for span in spans {
        let mut free =
            lanes.iter().enumerate().filter(|(_, l)| l.last().unwrap().end <= span.start);
        let lane = free
            .clone()
            .find(|(_, l)| l.last().unwrap().id == span.id)
            .or_else(|| free.next())
            .map(|(i, _)| i);
        if let Some(i) = lane { lanes[i].push(span) } else { lanes.push(vec![span]) }
    }
    Some(Away { start, end, hours: most as f64 / HOUR as f64, lanes })
}
fn workday(runs: &[&Run], zone: &TimeZone) -> Option<Workday> {
    let mut days = std::collections::BTreeMap::<_, IndexMap<String, i64>>::new();
    for run in runs {
        let day = local(run.start, zone).0;
        let next = local(run.end, zone).0;
        let split = if day == next {
            run.end
        } else {
            next.at(6, 0, 0, 0).to_zoned(zone.clone()).ok()?.timestamp().as_millisecond()
        };
        for (date, ms) in [(day, split - run.start), (next, run.end - split)] {
            if ms > 0 {
                *days.entry(date).or_default().entry(run.id.clone()).or_default() += ms;
            }
        }
    }
    let (day, threads) = days.into_iter().rev().max_by_key(|(_, t)| t.values().sum::<i64>())?;
    let hours = threads.values().sum::<i64>() as f64 / HOUR as f64;
    if hours.round() <= 24. {
        return None;
    }
    let mut threads: Vec<_> =
        threads.into_iter().map(|(id, ms)| (id, ms as f64 / HOUR as f64)).collect();
    threads.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(Workday { day, hours, threads })
}
fn models(prompts: &[Prompt]) -> (Option<Models>, Vec<Launch>) {
    let mut daily = IndexMap::<_, IndexMap<&str, (&Model, usize)>>::new();
    let mut tried = HashMap::new();
    let mut known = i64::MAX;
    for p in prompts {
        let Some(model) = p.model else { continue };
        daily.entry(p.day).or_default().entry(&model.name).or_insert((model, 0)).1 += 1;
        known = known.min(p.at);
        let mut id = model.name.to_lowercase().replace(' ', "-");
        if model.family == Family::Claude {
            id = format!("claude-{}", id.replace('.', "-"))
        }
        tried.entry(id).or_insert((p.at, model));
    }
    let mut launches = vec![];
    for (id, hour) in &EVERYONE.launched {
        let Some(&(at, model)) = tried.get(id) else { continue };
        let launch = format!("{}:00:00Z", hour.as_str().unwrap())
            .parse::<Timestamp>()
            .unwrap()
            .as_millisecond();
        if known <= launch && launch <= at {
            launches.push(Launch {
                model: model.clone(),
                tried: at,
                hours: (at - launch) as f64 / HOUR as f64,
            })
        }
    }
    launches.sort_by(|a, b| a.hours.total_cmp(&b.hours));
    if launches.len() < 2 || launches[0].hours > 72. {
        launches.clear()
    }
    let mut ranking = IndexMap::new();
    let mut days = vec![];
    for (day, counts) in daily {
        let (model, _) = counts.into_values().rev().max_by_key(|v| v.1).unwrap();
        ranking.entry(&model.name).or_insert((model.clone(), 0)).1 += 1;
        days.push((day, model.name.clone()));
    }
    let mut ranking: Vec<_> = ranking.into_values().collect();
    ranking.sort_by_key(|v| std::cmp::Reverse(v.1));
    ((days.len() >= 5 && ranking.len() >= 2).then_some(Models { days, ranking }), launches)
}
fn hours(prompts: &[Prompt]) -> Option<Hours> {
    if prompts.len() < 100 {
        return None;
    }
    let mut counts = [0; 24];
    for p in prompts {
        counts[p.hour] += 1
    }
    let busiest = (0..24).rev().max_by_key(|&i| counts[i]).unwrap();
    let quiet = (0..24)
        .rev()
        .map(|i| (i, (0..24).take_while(|j| counts[(i + j) % 24] * 96 < prompts.len()).count()))
        .max_by_key(|v| v.1)
        .filter(|v| v.1 >= 3);
    Some(Hours { counts, busiest, quiet })
}

fn rankings(
    compared: &[&Prompt],
    prompts: &[Prompt],
    runs: &[Run],
    peak: usize,
    tasks: usize,
) -> Vec<Rank> {
    use Stat::*;
    let mut ranks = vec![];
    let mut rank = |stat, key: &str, value: f64| {
        let table = &EVERYONE.stats[key];
        if let Some(top) = top(value, table, false).filter(|v| *v <= 10.) {
            ranks.push(Rank { stat, value, typical: table[0], top })
        }
    };
    rank(Agents, "agentsAtOnce", peak as f64);
    rank(Handoffs, "handoffs", tasks as f64);
    let mut daily = HashMap::new();
    for p in prompts.iter().filter(|p| p.at >= COMPARED) {
        *daily.entry(p.day).or_insert(0) += 1;
    }
    if let Some(&max) = daily.values().max()
        && daily.values().filter(|&&n| n == max).count() == 1
    {
        rank(Busiest, "busiestDay", max as f64)
    }
    if compared.len() >= 50 {
        let n = compared.len() as f64;
        let minutes = runs.iter().map(|r| (r.end - r.start).min(DAY) as f64 / 60000.).sum::<f64>();
        rank(Minutes, "agentMinutesPerPrompt", minutes / n);
        let share = |f: fn(&Prompt) -> bool| compared.iter().filter(|p| f(p)).count() as f64 / n;
        rank(Night, "night", share(|p| p.hour < 5));
        rank(Early, "early", share(|p| (5..9).contains(&p.hour)));
        rank(Weekend, "weekend", share(|p| p.day.weekday().to_monday_zero_offset() >= 5));
        rank(Phone, "phone", share(|p| p.phone));
    }
    ranks.sort_by(|a, b| a.top.total_cmp(&b.top));
    ranks
}

pub fn build(histories: &[&History], zone: &TimeZone) -> Option<Report> {
    let normalized: Vec<Vec<Model>> =
        histories.iter().map(|h| h.models.iter().map(Model::normalized).collect()).collect();
    let mut all = vec![];
    let mut settled = HashSet::new();
    let mut runs = vec![];
    let mut tasks = vec![];
    let mut seen = HashMap::new();
    let mut clock = HashMap::new();
    for (i, h) in histories.iter().enumerate() {
        let id = |t: usize| h.threads.get(t).map(String::as_str).unwrap_or_default();
        let model = |m: Option<usize>| m.and_then(|m| normalized[i].get(m));
        // Two events in the same millisecond on one host are both real. Only skip another host's copy.
        let mut fresh = |key| histories.len() == 1 || *seen.entry(key).or_insert(i) == i;
        for p in &h.prompts {
            if !fresh((0, id(p.t), p.at, 0)) {
                continue;
            }
            let (day, hour) = *clock.entry(p.at / 900_000).or_insert_with(|| local(p.at, zone));
            all.push(Prompt {
                id: id(p.t),
                at: p.at,
                day,
                hour,
                family: p.f,
                model: model(p.m),
                phone: p.phone == Some(1),
                typed: p.untyped != Some(1),
            });
        }
        for &(t, _) in &h.settled {
            settled.insert(id(t));
        }
        for &(t, start, end) in &h.turns {
            if fresh((1, id(t), start, end)) && end > start {
                runs.push(Run { id: id(t).to_owned(), start, end });
            }
        }
        for task in &h.tasks {
            if fresh((2, id(task.t), task.at, 0)) {
                tasks.push((id(task.t), task.at, model(task.from), model(task.to)));
            }
        }
    }
    all.sort_by_key(|p| p.at);
    let mut last = HashMap::new();
    let prompts: Vec<_> = all
        .iter()
        .copied()
        .filter(|p| p.typed && p.at - last.insert(p.id, p.at).unwrap_or(0) >= 2000)
        .collect();
    if prompts.len() < MIN {
        return None;
    }
    let mut daily = IndexMap::new();
    let mut by_thread = IndexMap::<_, IndexMap<_, usize>>::new();
    let mut families = HashSet::new();
    for p in &prompts {
        *daily.entry(p.day).or_default() += 1;
        *by_thread.entry(p.id).or_default().entry(p.day).or_default() += 1;
        families.insert(p.family);
    }
    let longest = by_thread
        .iter()
        .map(|(id, d)| (*id, d, d.values().sum::<usize>()))
        .rev()
        .max_by_key(|v| v.2)
        .filter(|v| v.2 >= 40)
        .map(|(id, d, count)| Longest {
            id: id.to_owned(),
            days: d.iter().map(|(&d, &n)| (d, n)).collect(),
            count,
        });
    let settled = settled.into_iter().filter(|id| by_thread.contains_key(id)).count();
    let mut pairs = IndexMap::new();
    let mut between = 0;
    for &(id, _, from, to) in &tasks {
        if by_thread.contains_key(id)
            && let (Some(from), Some(to)) = (from, to)
            && from.name != to.name
        {
            pairs
                .entry((&from.name, &to.name))
                .or_insert_with(|| Handoff { from: from.clone(), to: to.clone(), tasks: 0 })
                .tasks += 1;
            between += 1;
        }
    }
    let mut handoffs: Vec<_> =
        pairs.into_values().filter(|p| between >= 50 && p.tasks * 50 >= between).collect();
    handoffs.sort_by_key(|p| std::cmp::Reverse(p.tasks));
    handoffs.truncate(10);
    let first = prompts[0].day;
    let unit = match days(first, prompts.last()?.day) + 1 {
        85.. => Unit::Month,
        15.. => Unit::Week,
        _ => Unit::Day,
    };
    let before = top(
        -days(FIRST, first) as f64,
        &EVERYONE.started.iter().map(|d| -d).collect::<Vec<_>>(),
        true,
    )
    .filter(|v| *v <= 40.)
    .map(|v| (100. - v).floor() as usize);
    let mut periods = periods(&prompts, unit);
    let trend = trend(&periods, unit);
    let led: Vec<_> = periods
        .iter()
        .filter_map(|p| p.shares.iter().rev().max_by(|a, b| a.1.total_cmp(&b.1)).map(|v| v.0))
        .collect();
    let mut leaders = vec![];
    if led.len() < if unit == Unit::Month { 2 } else { 3 } {
        periods.clear()
    } else if !led.contains(&Family::Other) {
        leaders = led.clone();
        leaders.sort();
        leaders.dedup();
        leaders.sort_by_key(|f| std::cmp::Reverse(led.iter().filter(|&l| l == f).count()));
    }
    let switches = led.windows(2).filter(|w| w[0] != w[1]).count();
    let peak = peak(&runs);
    let working: Vec<_> = runs.iter().filter(|r| r.end - r.start <= 3 * HOUR).collect();
    let compared: Vec<_> = all.iter().filter(|p| p.at >= COMPARED).collect();
    let count = tasks.iter().filter(|t| t.1 >= COMPARED).count();
    let ranks = rankings(&compared, &prompts, &runs, peak.runs.len(), count);
    let (models, launches) = models(&prompts);
    use Stat::*;
    let title = match ranks.first().map(|r| r.stat) {
        Some(Agents) => "Air Traffic Controller",
        Some(Handoffs) => "Middle Manager",
        Some(Minutes) => "Absentee Boss",
        Some(Busiest) => "Sprinter",
        Some(Night) => "Night Shift",
        Some(Early) => "Opening Shift",
        Some(Weekend) => "Weekend Shift",
        Some(Phone) => "Remote Worker",
        None if families.len() >= 3 => "Free Agent",
        None => "Regular",
    };
    Some(Report {
        prompts: prompts.len(),
        settled,
        daily: daily.into_iter().collect(),
        unit,
        before,
        periods,
        trend,
        leaders,
        switches,
        models,
        launches,
        handoffs,
        hours: hours(&prompts),
        ranks,
        peak,
        away: away(&compared, &working),
        workday: workday(&working, zone),
        longest,
        spend: spend::summarize(histories, &normalized, &prompts, zone),
        title,
    })
}

#[cfg(test)]
mod tests;
