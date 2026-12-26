use super::*;
use t3_usage::{AccessPrompt, Identity, Provider, Reported, SourceStatus, Summary};

pub(super) fn scan(app: &mut App, _tx: &mut Tx) {
    let s = app.get_mut::<Story>();
    let Some(spend) = s.report.as_ref().and_then(|r| r.spend.as_ref()) else { return };
    let Ok(since) = jiff::Timestamp::from_millisecond(spend.since) else { return };
    let payload = json!({"sinceDay":since.to_zoned(jiff::tz::TimeZone::UTC).date().to_string(),"untilDay":"2026-12-21","timeZone":"UTC","awaitRefresh":true});
    let generation = s.generation;
    let revision = s.revision;
    s.scans =
        s.sources().filter(|(_, h)| h.status == Status::Ready).map(|(id, _)| id.clone()).collect();
    s.usage_since = now_ms();
    for id in s.scans.clone() {
        app.call(&id.clone(), "server.getUsageSummary", payload.clone(), move |app, tx, result| {
            let s = app.get::<Story>();
            if s.generation != generation || s.revision != revision || s.playing() {
                return;
            }
            let usage =
                result.ok().and_then(|v| serde_json::from_value::<Summary>(v).ok()).filter(|v| {
                    (t3_usage::CONTRACT_SINCE..=t3_usage::CONTRACT).contains(&v.contract_version)
                        && v.settled()
                });
            let instances = &server::settings(app, &id).provider_instances;
            let mut unread = instances.iter().any(|(key, i)| {
                i.rest.get("usageAccess").is_some_and(|v| v == "denied")
                    && server::provider(app, &id, key).is_some_and(|p| p.enabled)
            });
            let mut prompts = vec![];
            if permission(app, &id, "providers:manage") != Some(false) {
                for req in usage.iter().flat_map(|v| &v.access_requests) {
                    if instances
                        .get(&req.instance_id)
                        .is_some_and(|i| i.rest.contains_key("usageAccess"))
                        || !server::provider(app, &id, &req.instance_id).is_some_and(|p| p.enabled)
                    {
                        continue;
                    }
                    unread = true;
                    prompts.push(AccessPrompt {
                        environment: id.clone(),
                        label: environment_label(app, &id).into(),
                        instance: req.instance_id.clone(),
                        driver: req.driver.clone(),
                    });
                }
            }
            let s = app.get_mut::<Story>();
            s.scans.remove(&id);
            if let Some(h) = s.hosts.get_mut(&id) {
                h.usage = usage;
                h.unread = unread;
            }
            prompts.retain(|p| s.asked.insert(p.key()));
            if !prompts.is_empty() {
                t3_usage::ask_access(app, tx, prompts)
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Machines {
    pub list: Vec<Machine>,
    pub complete: bool,
    pub disk: bool,
    pub usd: f64,
    pub t3: f64,
}
pub(super) struct Machine {
    pub label: String,
    pub usd: f64,
    pub t3: f64,
}
#[derive(Default)]
struct Cost {
    ran: f64,
    all: f64,
    t3: f64,
}

pub(super) fn summarize(s: &Story) -> Machines {
    let Some(spend) = s.report.as_ref().and_then(|r| r.spend.as_ref()) else {
        return Machines::default();
    };
    let hosts: Vec<_> = s.sources().collect();
    let reports: Vec<_> = hosts
        .iter()
        .filter_map(|(id, h)| {
            Some(Reported { environment: id, label: &h.label, summary: h.usage.as_ref()? })
        })
        .collect();
    let identity = Identity::new(reports.iter().flat_map(|r| &r.summary.sources));
    let mut groups: Vec<_> = (0..hosts.len()).collect();
    let mut seen = HashMap::new();
    for (i, (_, h)) in hosts.iter().enumerate() {
        for source in h.usage.iter().flat_map(|v| &v.sources) {
            if source.status == SourceStatus::Failed
                || source.fingerprint.provider == Provider::Cursor
            {
                continue;
            }
            if let Some(previous) = seen.insert(identity.key(source), i) {
                let old = groups[previous];
                let new = groups[i];
                for g in &mut groups {
                    if *g == old {
                        *g = new
                    }
                }
            }
        }
    }
    let mut costs: Vec<HashMap<Option<Provider>, Cost>> =
        (0..hosts.len()).map(|_| HashMap::new()).collect();
    t3_usage::owned_costs(&reports, &identity, |at, provider, usd, t3| {
        let i = hosts.iter().position(|(id, _)| id.as_ref() == reports[at].environment).unwrap();
        let cost = costs[groups[i]].entry(Some(provider)).or_default();
        cost.all += usd;
        cost.t3 += t3;
    });
    let mut ran = vec![0.; hosts.len()];
    for (i, driver, usd) in &spend.claims {
        ran[*i] += usd;
        let p = if driver == "claudeAgent" {
            Some(Provider::Claude)
        } else {
            serde_json::from_value(json!(driver)).ok()
        };
        costs[groups[*i]].entry(p).or_default().ran += usd;
    }
    let mut result = Machines {
        complete: hosts.iter().all(|(_, h)| h.history.as_ref().unwrap().spend.is_some()),
        ..Default::default()
    };
    for (group, by_provider) in costs.into_iter().enumerate() {
        let mut usd = 0.;
        let mut t3 = 0.;
        let mut complete = true;
        let mut disk = false;
        for (provider, c) in by_provider {
            let in_app = c.ran.max(c.t3);
            t3 += in_app;
            usd += in_app.max(c.all);
            let known = if c.t3 > 0. { c.t3 } else { c.all };
            disk |= known > 0.;
            complete &= provider.is_none() || c.ran < 1. || known >= c.ran * 0.9;
        }
        if usd < 1. {
            continue;
        }
        let members = (0..hosts.len()).filter(|i| groups[*i] == group);
        let busiest = members.clone().rev().max_by(|&a, &b| ran[a].total_cmp(&ran[b])).unwrap();
        result.complete &= complete && disk && !members.into_iter().any(|i| hosts[i].1.unread);
        result.disk |= disk;
        result.usd += usd;
        result.t3 += t3;
        result.list.push(Machine { label: hosts[busiest].1.label.clone(), usd, t3 });
    }
    result.list.sort_by(|a, b| b.usd.total_cmp(&a.usd));
    result
}
