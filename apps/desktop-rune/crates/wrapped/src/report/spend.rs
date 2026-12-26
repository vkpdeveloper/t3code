use super::*;

#[derive(serde::Serialize, Deserialize)]
struct Item {
    t: usize,
    m: Option<usize>,
    d: Option<String>,
    usd: f64,
}
#[derive(serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Costs {
    pub since: i64,
    items: Vec<Item>,
    by_day: Option<Vec<(usize, i64, f64)>>,
}
pub struct Spend {
    pub since: i64,
    pub start: Date,
    pub end: Date,
    pub total: f64,
    pub models: Vec<(Model, f64)>,
    pub rest: f64,
    pub recent: f64,
    pub top: Option<f64>,
    pub peak: Option<(Date, f64)>,
    pub contrast: Option<(Family, Family, f64)>,
    pub claims: Vec<(usize, String, f64)>,
}

pub(super) fn summarize(
    histories: &[&History],
    models: &[Vec<Model>],
    prompts: &[Prompt],
    zone: &TimeZone,
) -> Option<Spend> {
    let since = histories
        .iter()
        .filter_map(|h| Some(h.spend.as_ref()?.since))
        .filter(|at| *at > 0)
        .min()?;
    let mut items = IndexMap::new();
    let mut days = IndexMap::new();
    for (host, h) in histories.iter().enumerate() {
        let Some(spend) = &h.spend else { continue };
        for item in &spend.items {
            let model = item.m.and_then(|m| models[host].get(m));
            let key =
                (h.threads.get(item.t), model.map(|m| &m.name), item.d.as_deref().unwrap_or(""));
            let claim = items.entry(key).or_insert((host, model, item.usd));
            if item.usd > claim.2 {
                *claim = (host, model, item.usd)
            }
        }
        for &(t, at, usd) in spend.by_day.iter().flatten() {
            let entry = days.entry((h.threads.get(t), at)).or_insert(usd);
            *entry = entry.max(usd);
        }
    }
    let total = items.values().map(|v| v.2).sum::<f64>();
    if total < 20. {
        return None;
    }
    let mut claims = vec![];
    let mut amounts = IndexMap::new();
    let mut families = IndexMap::<_, f64>::new();
    let mut rest = 0.;
    for ((_, _, driver), (host, model, usd)) in items {
        claims.push((host, driver.to_owned(), usd));
        if let Some(model) = model {
            amounts.entry(&model.name).or_insert((model.clone(), 0.)).1 += usd;
            *families.entry(model.family).or_default() += usd;
        } else {
            rest += usd
        }
    }
    let mut models: Vec<_> = amounts.into_values().collect();
    models.sort_by(|a, b| b.1.total_cmp(&a.1));
    rest += models.iter().skip(3).map(|v| v.1).sum::<f64>();
    models.truncate(3);
    let mut sent = IndexMap::new();
    for p in prompts.iter().filter(|p| p.at >= since) {
        *sent.entry(p.family).or_insert(0) += 1;
    }
    let contrast =
        sent.into_iter()
            .rev()
            .max_by_key(|v| v.1)
            .zip(families.into_iter().rev().max_by(|a, b| a.1.total_cmp(&b.1)))
            .and_then(|((a, _), (b, n))| {
                (a != b && a != Family::Other && b != Family::Other && n / total >= 0.55)
                    .then_some((a, b, n / total))
            });
    let start = local(since, zone).0;
    let mut end = start;
    let mut daily = IndexMap::<_, f64>::new();
    let mut recent = 0.;
    for ((_, at), usd) in days {
        let date = Timestamp::from_millisecond(at).ok()?.to_zoned(TimeZone::UTC).date();
        end = end.max(date);
        *daily.entry(date).or_default() += usd;
        if at >= COMPARED {
            recent += usd
        }
    }
    let peak = daily.into_iter().rev().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|v| v.1 >= 1.);
    let top = top(recent, &EVERYONE.stats["spend"], false).filter(|v| *v <= 10.);
    Some(Spend { since, start, end, total, models, rest, recent, top, peak, contrast, claims })
}

impl History {
    pub fn complete(&self) -> bool {
        self.spend.as_ref().is_some_and(|spend| {
            spend.by_day.is_some() && spend.items.iter().all(|item| item.d.is_some())
        })
    }
}
