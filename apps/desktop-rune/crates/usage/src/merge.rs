//! Adds up what several machines report without counting one transcript folder twice.
//! Port of `packages/shared/src/usageMerge.ts`.

use std::collections::{BTreeMap, HashMap, HashSet};

use t3_prefs::parse_time;

use crate::wire::{
    Bucket, CONTRACT, CONTRACT_SINCE, CategoryCost, CostSource, Fingerprint, Ordered, Provider,
    Source, SourceStatus, Summary, TokenTotals,
};

pub struct Reported<'a> {
    pub environment: &'a str,
    pub label: &'a str,
    pub summary: &'a Summary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Amount {
    pub cost: f64,
    pub tokens: f64,
}

impl Amount {
    fn add(&mut self, cost: f64, tokens: f64) {
        self.cost += cost;
        self.tokens += tokens;
    }

    /// This amount's share of `whole`, for cost and for tokens.
    pub fn share_of(&self, whole: &Amount) -> Amount {
        let share = |part: f64, all: f64| if all == 0.0 { 0.0 } else { part / all };
        Amount { cost: share(self.cost, whole.cost), tokens: share(self.tokens, whole.tokens) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderTotals {
    pub provider: Provider,
    pub amount: Amount,
    pub sessions: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelTotals {
    pub provider: Provider,
    pub model: String,
    pub amount: Amount,
    pub tokens: TokenTotals,
    pub records: f64,
    pub unpriced_records: f64,
    pub unpriced_tokens: f64,
}

impl ModelTotals {
    /// With no rate for any record the cost is unknown, not zero.
    pub fn cost_unknown(&self) -> bool {
        self.records > 0.0 && self.unpriced_records >= self.records
    }
}

/// One day, or one hour of the past 24.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Period {
    pub total: Amount,
    pub by_provider: BTreeMap<Provider, Amount>,
}

impl Period {
    fn add(&mut self, provider: Provider, cost: f64, tokens: f64) {
        self.total.add(cost, tokens);
        self.by_provider.entry(provider).or_default().add(cost, tokens);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SavingsStatus {
    Complete,
    Partial,
    #[default]
    Unavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CacheSavings {
    pub amount: f64,
    any: bool,
    priced: bool,
    unknown: bool,
}

impl CacheSavings {
    pub fn add(&mut self, bucket: &Bucket) {
        self.any |= bucket.records > 0.0;
        let cached = bucket.totals.cached_input_tokens;
        if cached == 0.0 {
            return;
        }
        self.amount += bucket.cache_savings_usd;
        if let Some(priced) = bucket.priced_cached_input_tokens {
            self.priced |= priced > 0.0;
            self.unknown |= priced < cached;
            return;
        }
        // Older servers only price savings for records split by category, so an unsplit cost
        // means some are unknown.
        let known = bucket.unpriced_records == 0.0
            && match bucket.category_cost_usd {
                None => bucket.cost_source == CostSource::ModelPriced,
                Some(split) => bucket.cost_usd - split.total() < 1e-5,
            };
        self.priced |= known || bucket.cache_savings_usd != 0.0;
        self.unknown |= !known;
    }

    pub fn status(&self) -> SavingsStatus {
        match (self.any, self.unknown, self.priced) {
            (false, ..) | (true, true, false) => SavingsStatus::Unavailable,
            (true, false, _) => SavingsStatus::Complete,
            (true, true, true) => SavingsStatus::Partial,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpeedCost {
    pub fast: f64,
    pub ultrafast: f64,
    /// How much of it is on top of the standard rate.
    pub premium: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    pub environment: String,
    pub server_behind: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    pub total: Amount,
    pub tokens: TokenTotals,
    pub records: f64,
    pub unpriced_records: f64,
    pub sessions: u64,
    /// Highest cost first, as are the models.
    pub providers: Vec<ProviderTotals>,
    pub models: Vec<ModelTotals>,
    pub daily: BTreeMap<String, Period>,
    pub hourly: BTreeMap<String, Period>,
    pub savings: CacheSavings,
    pub category_cost: CategoryCost,
    pub speed_cost: SpeedCost,
    pub duplicates: Vec<String>,
    pub mismatches: Vec<Mismatch>,
}

impl Merged {
    /// Cost no category accounts for.
    pub fn unsplit_cost(&self) -> f64 {
        (self.total.cost - self.category_cost.total()).max(0.0)
    }

    pub fn standard_cost(&self) -> f64 {
        (self.total.cost - self.speed_cost.fast - self.speed_cost.ultrafast).max(0.0)
    }
}

/// Decides when two sources are the same folder: either their host, path and volume agree, or
/// their physical id does (one folder read by Windows and through WSL has two paths).
#[derive(Default)]
pub struct Identity {
    parent: HashMap<String, String>,
}

impl Identity {
    pub fn new<'a>(sources: impl IntoIterator<Item = &'a Source>) -> Self {
        let mut identity = Self::default();
        for source in sources {
            let print = &source.fingerprint;
            let Some(id) = &print.physical_source_id else { continue };
            let place = identity.root(place_key(print));
            let physical = identity.root(format!("\0{:?}\0{id}", print.provider));
            if place != physical {
                identity.parent.insert(place, physical);
            }
        }
        identity
    }

    fn root(&self, mut key: String) -> String {
        while let Some(next) = self.parent.get(&key) {
            key.clone_from(next);
        }
        key
    }

    pub fn key(&self, source: &Source) -> String {
        self.root(place_key(&source.fingerprint))
    }
}

fn place_key(print: &Fingerprint) -> String {
    format!(
        "{} {:?} {} {}",
        print.host_id, print.provider, print.resolved_home_path, print.volume_id
    )
}

type Cell<'a> = (&'a str, Option<&'a str>, Provider, &'a str);

fn cell(bucket: &Bucket) -> Cell<'_> {
    (&bucket.day, bucket.hour_start.as_deref(), bucket.provider, &bucket.model)
}

/// The indices of the buckets read from `source`. Older servers do not name the folder, which is
/// only clear when the provider has one.
fn buckets_of<'a>(
    summary: &'a Summary,
    source: &'a Source,
) -> impl Iterator<Item = (usize, &'a Bucket)> {
    let print = &source.fingerprint;
    let only =
        summary.sources.iter().filter(|other| other.fingerprint.provider == print.provider).count()
            == 1;
    summary.buckets.iter().enumerate().filter(move |(_, bucket)| {
        bucket.provider == print.provider
            && match &bucket.source_path {
                Some(path) => *path == print.resolved_home_path,
                None => only,
            }
    })
}

struct Owner {
    environment: usize,
    source: usize,
    sessions: u64,
}

struct Claims {
    owners: HashMap<String, Owner>,
    /// Buckets, by environment and index, only a newer partial scan has.
    extra: HashSet<(usize, usize)>,
    duplicates: Vec<String>,
}

/// Gives each folder to one environment: the best and then newest reading of it.
fn claim(reports: &[Reported], identity: &Identity) -> Claims {
    let read_at = |at: usize| parse_time(&reports[at].summary.read_at).unwrap_or(0);
    let mut order: Vec<usize> = (0..reports.len()).collect();
    order.sort_by(|&a, &b| {
        read_at(b).cmp(&read_at(a)).then_with(|| reports[a].environment.cmp(reports[b].environment))
    });

    let mut claims =
        Claims { owners: HashMap::new(), extra: HashSet::new(), duplicates: Vec::new() };
    for status in [SourceStatus::Ok, SourceStatus::Partial, SourceStatus::Failed] {
        for &environment in &order {
            let report = &reports[environment];
            for (at, source) in report.summary.sources.iter().enumerate() {
                if source.status != status {
                    continue;
                }
                let key = identity.key(source);
                if claims.owners.contains_key(&key) {
                    let home = &source.fingerprint.resolved_home_path;
                    claims.duplicates.push(format!("{}: {home}", report.label));
                    continue;
                }
                let owner = Owner { environment, source: at, sessions: source.distinct_sessions };
                claims.owners.insert(key, owner);
            }
        }
    }

    // A newer partial scan adds only the cells the full one lacks: two overlapping totals cannot
    // be told apart, so adding them up would count records twice.
    let mut seen: HashMap<String, HashSet<Cell>> = HashMap::new();
    for &environment in &order {
        let summary = reports[environment].summary;
        for source in summary.sources.iter().filter(|s| s.status == SourceStatus::Partial) {
            let key = identity.key(source);
            let Some(owner) = claims.owners.get_mut(&key) else { continue };
            let owning = reports[owner.environment].summary;
            let owned = &owning.sources[owner.source];
            if owned.status != SourceStatus::Ok
                || read_at(environment) <= read_at(owner.environment)
                || summary.model_filter != owning.model_filter
            {
                continue;
            }
            let seen = seen
                .entry(key)
                .or_insert_with(|| buckets_of(owning, owned).map(|(_, b)| cell(b)).collect());
            for (at, bucket) in buckets_of(summary, source) {
                if seen.insert(cell(bucket)) {
                    claims.extra.insert((environment, at));
                    owner.sessions = owner.sessions.max(source.distinct_sessions);
                }
            }
        }
    }
    claims
}

/// The cost in each environment after assigning shared folders, including T3 Code's share.
pub fn owned_costs(
    reports: &[Reported],
    identity: &Identity,
    mut add: impl FnMut(usize, Provider, f64, f64),
) {
    let claims = claim(reports, identity);
    for (environment, report) in reports.iter().enumerate() {
        let owned: HashSet<_> = report
            .summary
            .sources
            .iter()
            .enumerate()
            .filter(|(at, source)| {
                claims
                    .owners
                    .get(&identity.key(source))
                    .is_some_and(|o| o.environment == environment && o.source == *at)
            })
            .map(|(_, source)| {
                (source.fingerprint.provider, &source.fingerprint.resolved_home_path)
            })
            .collect();
        for (at, bucket) in report.summary.buckets.iter().enumerate() {
            if owned.iter().any(|&(provider, path)| {
                provider == bucket.provider && bucket.source_path.as_ref().is_none_or(|p| p == path)
            }) || claims.extra.contains(&(environment, at))
            {
                add(environment, bucket.provider, bucket.cost_usd, bucket.t3_cost_usd);
            }
        }
    }
}

pub fn merge(reports: Vec<Reported>) -> Merged {
    let mut merged = Merged::default();
    let (current, other): (Vec<_>, Vec<_>) = reports
        .into_iter()
        .partition(|report| (CONTRACT_SINCE..=CONTRACT).contains(&report.summary.contract_version));
    merged.mismatches = other
        .iter()
        .map(|report| Mismatch {
            environment: report.environment.to_owned(),
            server_behind: report.summary.contract_version < CONTRACT,
        })
        .collect();

    let identity = Identity::new(current.iter().flat_map(|report| &report.summary.sources));
    let claims = claim(&current, &identity);
    let mut providers: BTreeMap<Provider, (Amount, u64)> = BTreeMap::new();
    let mut models: Ordered<ModelTotals> = Ordered::default();

    for (environment, report) in current.iter().enumerate() {
        let mut owned: HashSet<(Provider, &str)> = HashSet::new();
        let mut owned_providers: HashSet<Provider> = HashSet::new();
        for (at, source) in report.summary.sources.iter().enumerate() {
            // By source, not environment: one server can reach a folder through two mounts.
            let owner = claims.owners.get(&identity.key(source));
            let Some(owner) = owner.filter(|o| o.environment == environment && o.source == at)
            else {
                continue;
            };
            let provider = source.fingerprint.provider;
            owned_providers.insert(provider);
            owned.insert((provider, &source.fingerprint.resolved_home_path));
            if owner.sessions > 0 {
                merged.sessions += owner.sessions;
                providers.entry(provider).or_default().1 += owner.sessions;
            }
        }
        for (at, bucket) in report.summary.buckets.iter().enumerate() {
            let counts = match &bucket.source_path {
                Some(path) => owned.contains(&(bucket.provider, path.as_str())),
                None => owned_providers.contains(&bucket.provider),
            };
            if counts || claims.extra.contains(&(environment, at)) {
                merged.add(bucket, &mut models);
                providers
                    .entry(bucket.provider)
                    .or_default()
                    .0
                    .add(bucket.cost_usd, bucket.totals.total());
            }
        }
    }

    merged.duplicates = claims.duplicates;
    merged.providers = providers
        .into_iter()
        .map(|(provider, (amount, sessions))| ProviderTotals { provider, amount, sessions })
        .collect();
    merged.providers.sort_by(|a, b| b.amount.cost.total_cmp(&a.amount.cost));
    merged.models = models.items;
    merged.models.sort_by(|a, b| {
        b.amount
            .cost
            .total_cmp(&a.amount.cost)
            .then_with(|| b.amount.tokens.total_cmp(&a.amount.tokens))
    });
    merged
}

impl Merged {
    fn add(&mut self, bucket: &Bucket, models: &mut Ordered<ModelTotals>) {
        let (cost, tokens, provider) = (bucket.cost_usd, bucket.totals.total(), bucket.provider);
        self.total.add(cost, tokens);
        self.tokens.add(&bucket.totals);
        self.records += bucket.records;
        self.unpriced_records += bucket.unpriced_records;
        self.savings.add(bucket);
        if let Some(split) = &bucket.category_cost_usd {
            self.category_cost.input += split.input;
            self.category_cost.cache_read += split.cache_read;
            self.category_cost.cache_write += split.cache_write;
            self.category_cost.output += split.output;
        }
        self.speed_cost.fast += bucket.fast_cost_usd.unwrap_or(0.0);
        self.speed_cost.ultrafast += bucket.ultrafast_cost_usd.unwrap_or(0.0);
        self.speed_cost.premium += bucket.speed_premium_usd.unwrap_or(0.0);

        self.daily.entry(bucket.day.clone()).or_default().add(provider, cost, tokens);
        if let Some(hour) = &bucket.hour_start {
            self.hourly.entry(hour.clone()).or_default().add(provider, cost, tokens);
        }

        let model = models.entry(&format!("{provider:?} {}", bucket.model), || ModelTotals {
            provider,
            model: bucket.model.clone(),
            amount: Amount::default(),
            tokens: TokenTotals::default(),
            records: 0.0,
            unpriced_records: 0.0,
            unpriced_tokens: 0.0,
        });
        model.amount.add(cost, tokens);
        model.tokens.add(&bucket.totals);
        model.records += bucket.records;
        model.unpriced_records += bucket.unpriced_records;
        model.unpriced_tokens += match bucket.unpriced_tokens {
            Some(unpriced) => unpriced,
            None if bucket.records > 0.0 => tokens * bucket.unpriced_records / bucket.records,
            None => 0.0,
        };
    }
}

/// What the sources have to say about readings that failed or are incomplete. `malformed` writes
/// the line for records that could not be read.
pub fn source_messages<'a>(
    sources: impl IntoIterator<Item = &'a Source> + Clone,
    malformed: impl Fn(u64) -> String,
) -> Vec<String> {
    let identity = Identity::new(sources.clone());
    let mut messages: Vec<String> = Vec::new();
    let mut skipped: HashMap<String, u64> = HashMap::new();
    for source in sources {
        let bad = source.malformed_records;
        let speaks = matches!(source.status, SourceStatus::Partial | SourceStatus::Failed)
            || source.fingerprint.provider == Provider::Cursor
            || (source.status == SourceStatus::Missing && bad > 0);
        if !speaks {
            continue;
        }
        let mut message = source.message.as_deref().unwrap_or_default();
        if bad > 0 {
            let most = skipped.entry(identity.key(source)).or_default();
            *most = (*most).max(bad);
            // Servers add this same warning to the message; what comes before it still counts.
            let warning = format!(
                "{bad} malformed or inconsistent usage record(s) were skipped; usage may be incomplete."
            );
            message = message.strip_suffix(warning.as_str()).map_or(message, str::trim);
        }
        if !message.is_empty() && !messages.iter().any(|known| known == message) {
            messages.push(message.to_owned());
        }
    }
    let total: u64 = skipped.values().sum();
    if total > 0 {
        messages.push(malformed(total));
    }
    messages
}
