//! Main-agent token counts and model time. Keep counts, so a price change needs no new turn data.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_prefs::server::ServerSettings;
use t3_store::{Id, Node, ProviderTurn};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    input: f64,
    output: f64,
    cache_read: Option<f64>,
    cache_write: Option<f64>,
}

pub type Rates = HashMap<String, Rate>;

fn bare(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn canonical(id: &str) -> String {
    let name = bare(id).to_ascii_lowercase();
    if name.starts_with("claude-") { name.replace('.', "-") } else { name }
}

fn undated(name: &str) -> &str {
    for len in [11, 9] {
        if let Some((base, date)) = name.split_at_checked(name.len().saturating_sub(len))
            && date.starts_with("-20")
            && date.len() == len
            && date.bytes().enumerate().all(|(i, b)| {
                if i == 0 || (len == 11 && matches!(i, 5 | 8)) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        {
            return base;
        }
    }
    name
}

pub fn catalog(doc: &Value) -> Rates {
    // Tiers apply per request. A turn can cover many requests and has no request boundaries.
    let mut rates = Rates::new();
    let mut others = HashMap::<String, Vec<(String, Rate)>>::new();
    for (provider, data) in doc.as_object().into_iter().flatten() {
        let maker = matches!(
            provider.as_str(),
            "anthropic"
                | "openai"
                | "google"
                | "xai"
                | "moonshotai"
                | "zhipuai"
                | "zai"
                | "deepseek"
                | "minimax"
                | "mistral"
                | "alibaba"
                | "cohere"
                | "meta"
                | "xiaomi"
                | "stepfun"
                | "perplexity"
                | "inception"
        );
        for (id, model) in data["models"].as_object().into_iter().flatten() {
            let Ok(rate) = Rate::deserialize(&model["cost"]) else { continue };
            if rate.input < 0.0
                || rate.output < 0.0
                || rate.cache_read.is_some_and(|n| n < 0.0)
                || rate.cache_write.is_some_and(|n| n < 0.0)
            {
                continue;
            }
            let name = canonical(id);
            if matches!(
                name.as_str(),
                "" | "auto" | "default" | "opus" | "sonnet" | "haiku" | "fable"
            ) {
                continue;
            }
            if maker {
                // Use the global API for a model also offered on a regional endpoint.
                if provider == "zhipuai" {
                    rates.entry(name).or_insert(rate);
                } else {
                    rates.insert(name, rate);
                }
            } else {
                others
                    .entry(name)
                    .or_default()
                    .push((format!("{provider}/{}", id.to_ascii_lowercase()), rate));
            }
        }
    }
    // Without a maker, keep the provider prefix where the listings disagree.
    others.retain(|name, _| !rates.contains_key(name) && !rates.contains_key(undated(name)));
    for (name, listings) in others {
        let rate = listings[0].1;
        if listings.iter().all(|(_, other)| *other == rate) {
            rates.insert(name, rate);
        } else {
            rates.extend(listings);
        }
    }
    rates
}

fn lookup(rates: &Rates, settings: &ServerSettings, model: &str) -> Option<Rate> {
    let name = model.trim();
    let aliases = &settings.usage_model_aliases;
    let mut mapped = name;
    // A chain longer than the map cycles. Like the server, ignore that mapping.
    for _ in 0..aliases.len() {
        let Some(next) = aliases.get(mapped) else { break };
        mapped = next;
    }
    if aliases.contains_key(mapped) {
        mapped = name;
    }
    let key = mapped.split('[').next()?.to_ascii_lowercase();
    let short = bare(&key);
    let normalized = canonical(short);
    let base = undated(&normalized);
    for id in [mapped, &key, short, &normalized, base] {
        if let Some(price) = settings.usage_price_overrides.get(id) {
            return Some(Rate {
                input: price.input_cost_per_million_tokens,
                output: price.output_cost_per_million_tokens,
                cache_read: price.rest.get("cacheReadCostPerMillionTokens").and_then(Value::as_f64),
                cache_write: price
                    .rest
                    .get("cacheWriteCostPerMillionTokens")
                    .and_then(Value::as_f64),
            });
        }
    }
    rates.get(&normalized).or_else(|| rates.get(&key)).or_else(|| rates.get(base)).copied()
}

#[derive(Default, Clone)]
pub struct Usage {
    models: BTreeMap<String, Tokens>,
    unsplit: bool,
}

#[derive(Default, Clone)]
struct Tokens {
    input: u64,
    read: u64,
    write: u64,
    output: u64,
    measured: u64,
    millis: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub input: f64,
    pub output: f64,
}

impl Usage {
    pub fn with_turns(self, turns: &[ProviderTurn], nodes: &[Node]) -> Self {
        self.with_matching_turns(turns, nodes, |_| true)
    }

    pub fn with_matching_turns(
        mut self,
        turns: &[ProviderTurn],
        nodes: &[Node],
        mut include: impl FnMut(&Id) -> bool,
    ) -> Self {
        let mut roots: HashMap<&str, Vec<&Node>> = HashMap::new();
        for node in nodes {
            roots.entry(&node.root_node_id).or_default().push(node);
        }
        for turn in turns {
            let Some(data) = &turn.turn_token_usage else { continue };
            if data["usageStatus"] != "complete" || data["localCommand"] == true {
                continue;
            }
            let (Some(input), Some(output)) =
                (data["inputTokens"].as_u64(), data["outputTokens"].as_u64())
            else {
                continue;
            };
            if (input == 0 && output == 0) || !include(&turn.id) {
                continue;
            }
            let models = data["models"].as_array().map_or(&[][..], Vec::as_slice);
            // Neither multiple models in one turn nor otherUsage (subagents, compaction)
            // supply model-level counters. Never divide them up or bill them to today's selection.
            let model = match models {
                [] => turn.model.as_deref(),
                [one] => one.as_str(),
                _ => None,
            };
            let Some(model) = model else {
                self.unsplit = true;
                continue;
            };
            let read = data["cachedInputTokens"].as_u64().unwrap_or(0).min(input);
            let write = data["cacheCreationTokens"].as_u64().unwrap_or(0).min(input - read);
            let tokens = self.models.entry(model.to_owned()).or_default();
            tokens.input += input - read - write;
            tokens.read += read;
            tokens.write += write;
            tokens.output += output;
            if let (Some(start), Some(end)) = (turn.started_at, turn.completed_at)
                && &*turn.status == "completed"
                && output >= 128
                && end.0 - start.0 >= 2000
                && !turn.node_id.is_empty()
                && let Some(nodes) = roots.get(turn.node_id.as_ref())
                && let Some(ms) = model_time(start.0, end.0, nodes)
            {
                tokens.millis += ms;
                tokens.measured += output;
            }
        }
        self
    }

    pub fn prices(&self, rates: &Rates, settings: &ServerSettings) -> Breakdown {
        let mut total = (!self.unsplit && !self.models.is_empty()).then(Cost::default);
        let mut models = Vec::new();
        for (name, tokens) in &self.models {
            let cost = lookup(rates, settings, name).map(|rate| tokens.cost(rate));
            total = total.zip(cost).map(|(sum, part)| Cost {
                input: sum.input + part.input,
                output: sum.output + part.output,
            });
            let speed = (tokens.millis > 0)
                .then(|| (tokens.measured as f64 * 1000.0 / tokens.millis as f64).round() as u64);
            models.push(Model { name: name.clone(), cost, speed: speed.filter(|n| *n > 0) });
        }
        Breakdown { total, models }
    }
}

#[derive(Default)]
pub struct Breakdown {
    pub total: Option<Cost>,
    pub models: Vec<Model>,
}

pub struct Model {
    pub name: String,
    pub cost: Option<Cost>,
    pub speed: Option<u64>,
}

impl Tokens {
    fn cost(&self, rate: Rate) -> Cost {
        let input = self.input as f64 * rate.input
            + self.read as f64 * rate.cache_read.unwrap_or(rate.input)
            + self.write as f64 * rate.cache_write.unwrap_or(rate.input);
        Cost { input: input / 1e6, output: self.output as f64 * rate.output / 1e6 }
    }
}

// Execution nodes carry the items' timings without their text. Child agents can outlive
// the turn or run alongside it. Only the blocking wait for them is tool time.
fn model_time(start: i64, end: i64, nodes: &[&Node]) -> Option<i64> {
    // The history projection can retain a root and requests after dropping finished steps.
    if !nodes
        .iter()
        .any(|node| matches!(&*node.kind, "tool_call" | "assistant_message" | "reasoning"))
    {
        return None;
    }
    let mut spans = Vec::new();
    for node in nodes {
        if !matches!(&*node.kind, "tool_call" | "approval_request" | "user_input_request" | "hook")
        {
            continue;
        }
        let (a, b) = (node.started_at?.0, node.completed_at?.0);
        if a >= end || b <= start {
            continue;
        }
        // Background tools make wall time ambiguous. Some providers round the turn end to seconds.
        if b > end + 1000 || b < a {
            return None;
        }
        spans.push((a.max(start), b.min(end)));
    }
    // A tool still running while the model starts another response wasn't blocking it.
    // Tolerate clock rounding at the ends, but don't estimate through concurrent work.
    let mut writing: Vec<_> = nodes
        .iter()
        .filter(|node| matches!(&*node.kind, "assistant_message" | "reasoning"))
        .filter_map(|node| node.started_at.map(|at| at.0))
        .collect();
    writing.sort_unstable();
    spans.sort_unstable();
    let (mut from, mut ms) = (start, end - start);
    for (a, b) in spans {
        let next = writing.partition_point(|at| *at <= a + 500);
        if writing.get(next).is_some_and(|at| *at < b - 500) {
            return None;
        }
        ms -= (b - a.max(from)).max(0);
        from = from.max(b);
    }
    (ms >= 2000).then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use t3_prefs::server::UsagePrice;
    use t3_store::Timestamp;

    #[test]
    fn cache_reads_and_writes_are_already_in_input() {
        let turn = ProviderTurn {
            turn_token_usage: Some(json!({
                "usageStatus": "complete", "models": ["sample"],
                "inputTokens": 1_000_000, "cachedInputTokens": 600_000,
                "cacheCreationTokens": 100_000, "outputTokens": 200_000,
                "reasoningTokens": 50_000,
            })),
            ..ProviderTurn::default()
        };
        let rate = Rate { input: 4., output: 20., cache_read: Some(0.2), cache_write: Some(5.) };
        let usage = Usage::default().with_turns(&[turn], &[]);
        let prices =
            usage.prices(&Rates::from([("sample".into(), rate)]), &ServerSettings::default());
        assert_eq!(prices.total, Some(Cost { input: 1.82, output: 4.0 }));
        assert!(usage.prices(&Rates::new(), &ServerSettings::default()).total.is_none());
    }

    #[test]
    fn maker_wins_over_subscription_and_manual_price_wins_over_both() {
        let rates = catalog(&json!({
            "github-copilot":{"models":{"claude-opus-5-6":{"cost":{"input":0,"output":0}}}},
            "anthropic":{"models":{"claude-opus-5-6":{"cost":{"input":4,"output":20}}}},
            "openai":{"models":{"gpt-6.3-astra":{"cost":{"input":8,"output":40}}}},
            "zhipuai":{"models":{"glm-5.3":{"cost":{"input":1.4,"output":4.4}}}},
        }));
        let mut settings = ServerSettings::default();
        let model = "github-copilot/claude-opus-5.6";
        for name in [model, "private/CLAUDE-opus-5-6-20261004[1m]"] {
            assert_eq!(lookup(&rates, &settings, name).unwrap().input, 4.);
        }
        assert_eq!(lookup(&rates, &settings, "proxy/gpt-6.3-astra-2026-12-15").unwrap().input, 8.);
        assert_eq!(lookup(&rates, &settings, "opencode/glm-5.3").unwrap().input, 1.4);
        assert!(lookup(&rates, &settings, "opencode/glm-5.5").is_none());
        settings.usage_price_overrides.insert(
            model.into(),
            UsagePrice { input_cost_per_million_tokens: 2., ..Default::default() },
        );
        assert_eq!(lookup(&rates, &settings, model).unwrap().input, 2.);
    }

    #[test]
    fn aliases_use_the_last_price_unless_the_chain_cycles() {
        let mut settings = ServerSettings::default();
        for (name, price) in [("first", 1.), ("middle", 2.), ("last", 3.)] {
            settings.usage_price_overrides.insert(
                name.into(),
                UsagePrice { input_cost_per_million_tokens: price, ..Default::default() },
            );
        }
        settings.usage_model_aliases.insert("first".into(), "middle".into());
        settings.usage_model_aliases.insert("middle".into(), "last".into());
        assert_eq!(lookup(&Rates::new(), &settings, "first").unwrap().input, 3.);
        settings.usage_model_aliases.insert("last".into(), "middle".into());
        assert_eq!(lookup(&Rates::new(), &settings, "first").unwrap().input, 1.);
    }

    #[test]
    fn history_without_steps_contributes_cost_but_no_speed() {
        let turn = ProviderTurn {
            node_id: "a".into(),
            status: "completed".into(),
            started_at: Some(Timestamp(0)),
            completed_at: Some(Timestamp(10000)),
            turn_token_usage: Some(json!({
                "usageStatus": "complete", "models": ["one"],
                "inputTokens": 0, "outputTokens": 1000,
            })),
            ..ProviderTurn::default()
        };
        let root = Node { root_node_id: "a".into(), kind: "root_turn".into(), ..Node::default() };
        let rates = serde_json::from_value(json!({"one":{"input":1,"output":2}})).unwrap();
        let usage = Usage::default().with_turns(&[turn], &[root]);
        let summary = usage.prices(&rates, &ServerSettings::default());
        assert_eq!(summary.total.unwrap().output, 0.002);
        assert_eq!(summary.models[0].speed, None);
    }

    #[test]
    fn speed_uses_elapsed_time_and_excludes_cancelled_and_mixed_turns() {
        let turn = |root: &str, status: &str, models: Vec<&str>, output, duration| ProviderTurn {
            node_id: root.into(),
            status: status.into(),
            started_at: Some(Timestamp(0)),
            completed_at: Some(Timestamp(duration)),
            turn_token_usage: Some(json!({
                "usageStatus": "complete", "models": models,
                "inputTokens": 500, "outputTokens": output,
            })),
            ..ProviderTurn::default()
        };
        let turns = [
            turn("a", "completed", vec!["one"], 600, 10000),
            turn("b", "completed", vec!["one"], 200, 10000),
            turn("c", "cancelled", vec!["one"], 1000, 10000),
            turn("d", "completed", vec!["one", "two"], 1000, 10000),
        ];
        let mut nodes = ["a", "b", "c", "d"].map(|id| Node {
            root_node_id: id.into(),
            kind: "assistant_message".into(),
            ..Node::default()
        });
        nodes[0].kind = "tool_call".into();
        nodes[0].started_at = Some(Timestamp(1000));
        nodes[0].completed_at = Some(Timestamp(5000));
        let usage = Usage::default().with_turns(&turns, &nodes);
        let summary = usage.prices(&Rates::new(), &ServerSettings::default());
        assert_eq!(summary.models.len(), 1);
        assert_eq!(summary.models[0].speed, Some(50));
    }

    #[test]
    fn overlapping_tools_and_user_wait_are_removed_once() {
        let span = |kind: &str, a, b| Node {
            kind: kind.into(),
            started_at: Some(Timestamp(a)),
            completed_at: Some(Timestamp(b)),
            ..Node::default()
        };
        let a = span("tool_call", 3000, 8000);
        let b = span("tool_call", 2000, 5000);
        let wait = span("user_input_request", 7000, 16000);
        let answer = span("assistant_message", 16000, 20000);
        assert_eq!(model_time(0, 20000, &[&a, &b, &wait, &answer]), Some(6000));
        assert_eq!(model_time(1000, 16500, &[&a, &b, &wait]), None);
        let background = span("tool_call", 1000, 18000);
        assert_eq!(model_time(0, 20000, &[&background, &answer]), None);
    }
}
