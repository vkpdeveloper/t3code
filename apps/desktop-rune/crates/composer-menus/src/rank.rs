//! How well a name answers a query, lower being better. A port of
//! `packages/shared/src/searchRanking.ts` and the searches built on it.

use std::cmp::Ordering;

use t3_prefs::server::{Skill, SlashCommand};

use crate::fold::{fold, is_alphanumeric, is_mark, lower, nfc};

/// The score of each kind of match. A kind that is `None` does not count.
#[derive(Clone, Copy, Default)]
pub struct Bases {
    pub exact: i32,
    pub prefix: Option<i32>,
    pub boundary: Option<i32>,
    pub includes: Option<i32>,
    pub fuzzy: Option<i32>,
    pub markers: &'static [char],
    /// Where in the name the match is and how long the name is do not matter.
    pub ignore_position: bool,
}

const WORDS: &[char] = &[' ', '-', '_', '/'];
const NAME_PARTS: &[char] = &['-', '_', '/'];

impl Bases {
    /// Exact, prefix, start of a word and anywhere, two apart, as most names are ranked.
    const fn steps(base: i32) -> Self {
        Self {
            exact: base,
            prefix: Some(base + 2),
            boundary: Some(base + 4),
            includes: Some(base + 6),
            fuzzy: None,
            markers: WORDS,
            ignore_position: false,
        }
    }

    const fn fuzzy(self, base: i32) -> Self {
        Self { fuzzy: Some(base), ..self }
    }

    const fn parts_of_a_name(self) -> Self {
        Self { markers: NAME_PARTS, ..self }
    }

    const fn anywhere(self) -> Self {
        Self { ignore_position: true, ..self }
    }
}

fn length(text: &str) -> i32 {
    text.chars().count() as i32
}

/// `value` and `query` are folded the same way.
pub fn score(value: &str, query: &str, bases: Bases) -> Option<i32> {
    if value.is_empty() || query.is_empty() {
        return None;
    }
    if value == query {
        return Some(bases.exact);
    }
    let longer =
        if bases.ignore_position { 0 } else { (length(value) - length(query)).clamp(0, 64) };
    if let Some(base) = bases.prefix.filter(|_| value.starts_with(query)) {
        return Some(base + longer);
    }
    let place = |at: usize| if bases.ignore_position { 0 } else { length(&value[..at]) * 2 };
    if let Some(first) = value.find(query) {
        let starts = |(at, _): &(usize, &str)| value[..*at].ends_with(bases.markers);
        if let Some(base) = bases.boundary
            && let Some((at, _)) = value.match_indices(query).find(starts)
        {
            return Some(base + place(at) + longer);
        }
        if let Some(base) = bases.includes {
            return Some(base + place(first) + longer);
        }
    }
    let loose = letters_in_order(value, query, bases.ignore_position)?;
    bases.fuzzy.map(|base| base + loose)
}

/// The cost of the gaps when every letter of `query` is in `value`, in order.
fn letters_in_order(value: &str, query: &str, ignore_position: bool) -> Option<i32> {
    let mut letters = value.chars().enumerate();
    let (mut first, mut previous, mut gaps) = (None, None::<usize>, 0);
    for wanted in query.chars() {
        let (at, _) = letters.find(|(_, c)| *c == wanted)?;
        first.get_or_insert(at);
        gaps += previous.map_or(0, |previous| at - previous - 1);
        previous = Some(at);
    }
    let (first, last) = (first?, previous?);
    let spread = (last - first + 1) as i32 - length(query);
    let cost = gaps as i32 * 3 + spread;
    let position = first as i32 * 2 + (length(value) - length(query)).min(64);
    Some(if ignore_position { cost } else { cost + position })
}

fn by_score<T>(mut found: Vec<(i32, String, T)>) -> Vec<T> {
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| collate(&a.1, &b.1)));
    found.into_iter().map(|(_, _, item)| item).collect()
}

/// Names in the order people read them: case and accents only decide between equals.
pub fn collate(a: &str, b: &str) -> Ordering {
    fold(a).cmp(&fold(b)).then_with(|| b.cmp(a))
}

/// A skill's own name for people, or its command name.
pub fn skill_name(skill: &Skill) -> &str {
    let named = skill.display_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    named.unwrap_or(&skill.name)
}

fn score_skill(skill: &Skill, query: &str) -> Option<i32> {
    let query = lower(query);
    let scope = Bases { boundary: None, includes: Some(44), ..Bases::steps(40) };
    let text = |field: &Option<String>| lower(field.as_deref().unwrap_or_default());
    [
        score(&lower(&skill.name), &query, Bases::steps(0).fuzzy(100).parts_of_a_name()),
        score(&lower(skill_name(skill)), &query, Bases::steps(1).fuzzy(110)),
        score(&text(&skill.short_description), &query, Bases::steps(20)),
        score(&text(&skill.description), &query, Bases::steps(30)),
        score(&text(&skill.scope), &query, scope),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// The skills a `$` or `:` query finds, best first, or all of them in the agent's own order.
pub fn skills<'a>(skills: &[&'a Skill], query: &str) -> Vec<&'a Skill> {
    let query = query.trim().trim_start_matches(crate::fold::is_currency).to_lowercase();
    if query.is_empty() {
        return skills.to_vec();
    }
    let found = skills.iter().filter_map(|skill| {
        let name = format!("{}\0{}", skill_name(skill).to_lowercase(), skill.name);
        Some((score_skill(skill, &query)?, name, *skill))
    });
    by_score(found.collect())
}

/// What a `/` query searches.
#[derive(Clone, Copy, Debug)]
pub enum Command<'a> {
    BuiltIn { name: &'a str, description: &'a str },
    Agent { command: &'a SlashCommand, description: &'a str },
    Skill(&'a Skill),
}

impl Command<'_> {
    fn score(&self, query: &str) -> Option<i32> {
        let (name, description) = match self {
            Command::BuiltIn { name, description } => (*name, *description),
            Command::Agent { command, description } => (command.name.as_str(), *description),
            Command::Skill(skill) => {
                let named = query.strip_prefix("skill:").unwrap_or(query);
                if query == "skill" || named.is_empty() {
                    return Some(0);
                }
                let typing_skill = "skill".starts_with(query).then_some(i32::MAX);
                return score_skill(skill, named).or(typing_skill);
            }
        };
        // "/résumé" typed in full ranks above "/resume".
        let typed_in_full = nfc(name).to_lowercase() == nfc(query);
        let exact = if typed_in_full { 0 } else { 1 };
        let bases = Bases { exact, ..Bases::steps(0).fuzzy(100).parts_of_a_name() };
        let query = fold(query);
        let by_name = score(&fold(name), &query, bases);
        by_name.into_iter().chain(score(&fold(description), &query, Bases::steps(20))).min()
    }

    fn tie_breaker(&self) -> String {
        match self {
            Command::BuiltIn { name, .. } => format!("0\0{name}"),
            Command::Agent { command, .. } => format!("1\0{}", command.name),
            Command::Skill(skill) => format!("2\0{}", skill.name),
        }
    }
}

/// The commands a `/` query finds, best first, or all of them as given.
pub fn commands<'a>(commands: Vec<Command<'a>>, query: &str) -> Vec<Command<'a>> {
    let query = query.trim().trim_start_matches('/').to_lowercase();
    if query.is_empty() {
        return commands;
    }
    let scored = commands.into_iter().filter_map(|command| {
        let score = command.score(&query)?;
        Some((score, command.tie_breaker(), command))
    });
    by_score(scored.collect())
}

/// The names an `@` query can find a model by.
#[derive(Clone, Copy, Debug, Default)]
pub struct ModelNames<'a> {
    pub name: &'a str,
    pub short_name: &'a str,
    pub slug: &'a str,
    pub sub_provider: &'a str,
    pub driver: &'a str,
    pub provider: &'a str,
}

const MODEL_LIMIT: usize = 8;

/// The models an `@` query finds, best first. One letter finds none, as it would push the files out.
pub fn models<T>(models: Vec<(ModelNames, T)>, query: &str) -> Vec<T> {
    let spaced = fold(query).replace([':', '/'], " ").trim().to_owned();
    let split = spaced.replace('-', " ").trim().to_owned();
    if split.chars().filter(|c| !c.is_whitespace()).count() < 2 {
        return Vec::new();
    }
    let ranked = |words: &str| {
        let words: Vec<&str> = words.split_whitespace().collect();
        let mut found: Vec<(i32, usize)> = models
            .iter()
            .enumerate()
            .filter_map(|(at, (names, _))| Some((score_model(names, &words)?, at)))
            .collect();
        found.sort();
        found.truncate(MODEL_LIMIT);
        found
    };
    let mut found = ranked(&spaced);
    if found.is_empty() && split != spaced {
        found = ranked(&split);
    }
    let mut models: Vec<Option<T>> = models.into_iter().map(|(_, model)| Some(model)).collect();
    found.into_iter().filter_map(|(_, at)| models[at].take()).collect()
}

fn score_model(names: &ModelNames, words: &[&str]) -> Option<i32> {
    let ModelNames { name, short_name, slug, sub_provider, driver, provider } = *names;
    let all = fold(&[name, short_name, slug, sub_provider, driver, provider].join(" "));
    let starts_a_word = |word: &&str| {
        all.match_indices(*word).any(|(at, _)| {
            all[..at].chars().next_back().is_none_or(|c| !is_alphanumeric(c) && !is_mark(c))
        })
    };
    if !words.iter().all(starts_a_word) {
        return None;
    }
    let field = |text: &str| fold(text.trim());
    let whole = words.join(" ");
    let same = |text: &str| field(text).split_whitespace().collect::<Vec<_>>().join(" ") == whole;
    if [name, short_name, slug].into_iter().any(same) {
        return Some(-1000);
    }
    let shown = [name, short_name, sub_provider, driver, provider];
    let shown = shown.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ");
    let fields = [name, short_name, sub_provider, driver, provider, &shown, slug].map(field);
    let slots = || fields.iter().zip((0..).step_by(10));
    words.iter().try_fold(0, |total, word| {
        let direct =
            slots().find_map(|(field, slot)| score(field, word, Bases::steps(slot).anywhere()));
        let loose = || {
            let gaps = |(field, slot): (&String, i32)| {
                Some(slot + 100 + letters_in_order(field, word, true)?)
            };
            slots().filter_map(gaps).min().filter(|_| length(word) >= 3)
        };
        Some(total + direct.or_else(loose)?)
    })
}

/// How well a pull request found by the host answers `query`, higher being better. The host also
/// searches bodies and commits, which the row does not show.
pub fn score_pull_request(
    number: u64,
    title: &str,
    branch: &str,
    author: &str,
    repository: &str,
    query: &str,
) -> i32 {
    let query = fold(query.trim());
    if number.to_string() == query.trim_start_matches('#') {
        return 100;
    }
    let title = fold(title);
    if title == query {
        return 90;
    }
    if title.contains(&query) {
        return 80;
    }
    for (field, score) in [(branch, 60), (author, 50), (repository, 40)] {
        if fold(field).contains(&query) {
            return score;
        }
    }
    10
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, description: &str) -> Skill {
        serde_json::from_value(serde_json::json!({
            "name": name, "path": format!("/skills/{name}"), "enabled": true,
            "description": description,
        }))
        .unwrap()
    }

    #[test]
    fn skills_rank_by_name_before_description() {
        let all = [
            skill("agent-browser", "Browse with github pages"),
            skill("building-ui", "Interfaces"),
            skill("ui", "Interfaces"),
            skill("gh-fix-ci", "Fix failing checks"),
        ];
        let all: Vec<&Skill> = all.iter().collect();
        let found = |query| skills(&all, query).iter().map(|s| s.name.as_str()).collect::<Vec<_>>();
        assert_eq!(found(""), ["agent-browser", "building-ui", "ui", "gh-fix-ci"]);
        assert_eq!(found("ui"), ["ui", "building-ui"]);
        assert_eq!(found("gfc"), ["gh-fix-ci"]);
        assert_eq!(found("github"), ["agent-browser"]);
        assert_eq!(found("$zzz"), Vec::<&str>::new());
    }

    #[test]
    fn commands_rank_exact_then_prefix_then_text() {
        let built_in = |name, description| Command::BuiltIn { name, description };
        let review = skill("review", "Look over the change");
        let all = vec![
            built_in("model", "Switch response model for this thread"),
            built_in("side", "Ask a side question in a new side chat"),
            built_in("clear", "Start a fresh session"),
            built_in("resume", "Go on"),
            built_in("résumé", "Write one"),
            Command::Skill(&review),
        ];
        let found = |query| {
            let name = |command: &Command| match command {
                Command::BuiltIn { name, .. } => (*name).to_owned(),
                Command::Agent { command, .. } => command.name.clone(),
                Command::Skill(skill) => format!("skill:{}", skill.name),
            };
            commands(all.clone(), query).iter().map(name).collect::<Vec<_>>()
        };
        assert_eq!(found("mod"), ["model"]);
        assert_eq!(found("s")[0], "side");
        assert_eq!(found("résumé")[..2], ["résumé", "resume"]);
        assert_eq!(found("skill:rev"), ["skill:review"]);
        assert_eq!(found("fresh"), ["clear"]);
    }

    #[test]
    fn models_need_two_letters_and_match_word_starts() {
        let names =
            |name, slug, provider| ModelNames { name, slug, provider, ..Default::default() };
        let all = || {
            vec![
                (names("GPT-5.4", "gpt-5.4", "Codex"), "gpt"),
                (names("Claude Opus 4.8", "claude-opus-4-8", "Claude"), "opus"),
                (names("Opus", "opus", "Claude"), "exact"),
            ]
        };
        assert_eq!(models(all(), "o"), Vec::<&str>::new());
        assert_eq!(models(all(), "opus"), ["exact", "opus"]);
        assert_eq!(models(all(), "claude:opus"), ["opus", "exact"]);
        assert_eq!(models(all(), "pus"), Vec::<&str>::new());
        assert_eq!(models(all(), "gpt-5"), ["gpt"]);
    }

    #[test]
    fn pull_requests_rank_number_title_branch_author() {
        let score = |query| score_pull_request(12, "Fix sync", "t3/retry", "ana", "o/r", query);
        let order = ["#12", "fix sync", "sync", "retry", "ana", "o/r", "elsewhere"].map(score);
        assert!(order.is_sorted_by(|a, b| a > b), "{order:?}");
    }
}
