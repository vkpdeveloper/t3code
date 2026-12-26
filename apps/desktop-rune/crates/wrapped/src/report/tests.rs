use super::*;
use serde_json::json;

fn history(prompts: Vec<serde_json::Value>) -> History {
    serde_json::from_value(json!({
 "threads":["a","b","c"],"models":[{"name":"Claude Opus 4.6 (High)","family":"claude"},{"name":"GPT-6-Sol","family":"codex"}],
 "prompts":prompts,"settled":[[0,COMPARED],[2,COMPARED]],"tasks":[],"turns":[]
 })).unwrap()
}

#[test]
fn copied_events_pastes_and_local_days() {
    let six = COMPARED + HOUR / 2;
    let mut prompts: Vec<_> = (0..19).map(|i| json!({"t":0,"at":six+i*2000,"f":"codex"})).collect();
    let short = history(prompts.clone());
    assert!(build(&[&short, &short], &TimeZone::UTC).is_none());
    prompts.extend([
        json!({"t":1,"at":six-1,"f":"claude"}),
        json!({"t":0,"at":six+37_000,"f":"codex"}),
        json!({"t":0,"at":six+38_000,"f":"codex"}),
        json!({"t":0,"at":six+48_000,"f":"codex","untyped":1}),
    ]);
    let h = history(prompts);
    let r = build(&[&h, &short], &TimeZone::get("Asia/Kolkata").unwrap()).unwrap();
    assert_eq!(r.prompts, 20);
    assert_eq!(r.daily, [(date(2026, 11, 21), 1), (date(2026, 11, 22), 19)]);
    assert_eq!(r.settled, 1);
}

#[test]
fn per_day_ties_keep_the_first_model_and_spend_keeps_the_larger_copy() {
    let prompts = (0..5)
        .flat_map(|day| {
            (0..4)
                .map(move |i| json!({"t":0,"m":(day+i)%2,"at":COMPARED+day*DAY+i*3000,"f":"codex"}))
        })
        .collect::<Vec<_>>();
    let mut a = history(prompts.clone());
    let mut b = history(prompts);
    let costs = |usd: f64| {
        serde_json::from_value(json!({"since":COMPARED,
 "items":[{"t":0,"m":0,"d":"claudeAgent","usd":usd}],
 "byDay":[[0,COMPARED,usd]]}))
        .unwrap()
    };
    a.spend = Some(costs(19.));
    b.spend = Some(costs(31.));
    let report = build(&[&a, &b], &TimeZone::UTC).unwrap();
    let ranking = report.models.unwrap().ranking;
    assert_eq!(ranking[0].0.name, "Opus 4.6");
    assert_eq!(ranking[0].1, 3);
    assert_eq!(ranking[1].0.name, "GPT-6 Sol");
    let spend = report.spend.unwrap();
    assert_eq!(spend.total, 31.);
    assert_eq!(spend.recent, 31.);
    assert_eq!(spend.claims, [(1, "claudeAgent".into(), 31.)]);
}

#[test]
fn simultaneous_turns_add_agent_hours_but_endpoints_do_not_overlap() {
    let mut h =
        history((0..20).map(|i| json!({"t":0,"at":COMPARED+i*3000,"f":"claude"})).collect());
    let start = COMPARED + 7 * HOUR;
    h.turns = vec![(0, start, start + 2 * HOUR); 13];
    h.turns.push((1, start + 2 * HOUR, start + 3 * HOUR));
    h.turns.push((1, start + 4 * HOUR, start + 8 * HOUR));
    let report = build(&[&h, &h], &TimeZone::UTC).unwrap();
    assert_eq!(report.peak.runs.len(), 13);
    assert_eq!(report.workday.unwrap().hours, 27.);
}
