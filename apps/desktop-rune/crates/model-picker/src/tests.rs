use serde_json::{Value, json};
use t3_prefs::server::{ServerProvider, ServerSettings};
use t3_prefs::types::{FavoriteModel, ModelPreferencesByProvider, ModelSelection};
use t3_store::RuntimeMode;

use crate::catalog::{Catalog, Keep, short_name};
use crate::limits::{UsedUp, used_up, within_limits};
use crate::options::{self, Ultrathink};
use crate::picker::Change;
use crate::provider;
use crate::rules::{Draft, Given, Lock, Sticky, effective_mode, offered_modes, toggle_several};
use crate::search::{Fields, score};
use crate::select::pick;

struct Server {
    settings: ServerSettings,
    providers: Vec<ServerProvider>,
    preferences: ModelPreferencesByProvider,
    favorites: Vec<FavoriteModel>,
}

impl Server {
    fn new(providers: Value) -> Self {
        let providers: Vec<ServerProvider> = serde_json::from_value(providers).unwrap();
        let on = |it: &ServerProvider| {
            (it.instance_id.clone(), json!({ "driver": it.driver, "enabled": true }))
        };
        let instances: serde_json::Map<_, _> = providers.iter().map(on).collect();
        let settings = json!({ "providerInstances": instances });
        Self {
            settings: serde_json::from_value(settings).unwrap(),
            providers,
            preferences: ModelPreferencesByProvider::default(),
            favorites: Vec::new(),
        }
    }

    fn catalog(&self) -> Catalog<'_> {
        Catalog::new(&self.settings, None, &self.providers, &self.preferences, &self.favorites)
    }
}

fn provider(id: &str, driver: &str, models: Value) -> Value {
    json!({ "instanceId": id, "driver": driver, "enabled": true, "installed": true,
        "status": "ready", "auth": { "status": "authenticated" }, "models": models })
}

fn with(mut value: Value, more: Value) -> Value {
    value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    value
}

fn model(slug: &str) -> Value {
    json!({ "slug": slug, "name": slug })
}

fn effort(levels: &[&str], default: &str) -> Value {
    let level = |it: &&str| json!({ "id": it, "label": it, "isDefault": *it == default });
    json!({ "type": "select", "id": "effort", "label": "Effort",
        "options": levels.iter().map(level).collect::<Vec<_>>() })
}

fn two_providers() -> Server {
    let sonnet = with(
        model("sonnet"),
        json!({ "capabilities": { "optionDescriptors": [effort(&["low", "high"], "high")] } }),
    );
    let default = with(model("gpt-main"), json!({ "isDefault": true }));
    Server::new(json!([
        provider("codex", "codex", json!([model("gpt-old"), default])),
        provider("claudeAgent", "claudeAgent", json!([model("opus"), sonnet])),
    ]))
}

fn chosen(instance: &str, model: &str, options: Value) -> ModelSelection {
    serde_json::from_value(json!({ "instanceId": instance, "model": model, "options": options }))
        .unwrap()
}

fn plain(instance: &str, model: &str) -> ModelSelection {
    chosen(instance, model, Value::Null)
}

fn low() -> Value {
    json!([{ "id": "effort", "value": "low" }])
}

fn shown(given: &Given, catalog: &Catalog) -> (Option<String>, String) {
    let shown = given.shown(catalog);
    (shown.instance, shown.model)
}

fn is(instance: &str, model: &str) -> (Option<String>, String) {
    (Some(instance.into()), model.into())
}

#[test]
fn a_new_thread_uses_the_pick_then_the_project_default_then_the_first_provider() {
    let server = two_providers();
    let catalog = server.catalog();
    let mut given = Given::default();
    assert_eq!(shown(&given, &catalog), is("codex", "gpt-main"));
    given.project_default = Some(chosen("claudeAgent", "sonnet", low()));
    assert_eq!(shown(&given, &catalog), is("claudeAgent", "sonnet"));
    assert_eq!(given.shown(&catalog).options.len(), 1);

    let mut draft = Draft::default();
    draft.pick_by_hand(plain("codex", "gpt-old"));
    given.draft = Some(&draft);
    assert_eq!(shown(&given, &catalog), is("codex", "gpt-old"));
}

#[test]
fn the_last_picks_carry_over_to_the_next_thread() {
    let mut sticky = Sticky::default();
    sticky.pick(&chosen("claudeAgent", "sonnet", low()));
    sticky.pick(&plain("codex", "gpt-old"));
    let mut draft = Draft::default();
    draft.seed(&sticky, None);
    assert_eq!(draft.picked(), Some(&plain("codex", "gpt-old")));
    assert_eq!(draft.by_provider["claudeAgent"], chosen("claudeAgent", "sonnet", low()));

    // A project's own model comes before the last pick.
    draft.seed(&sticky, Some(plain("claudeAgent", "opus")));
    assert_eq!(draft.picked(), Some(&plain("claudeAgent", "opus")));
    assert!(!draft.is_explicit);
}

#[test]
fn a_started_thread_keeps_its_model_unless_another_is_picked_by_hand() {
    let server = two_providers();
    let catalog = server.catalog();
    let mut draft = Draft::default();
    draft.pick(plain("claudeAgent", "sonnet"));
    let given = |draft| Given {
        draft: Some(draft),
        thread: Some(plain("claudeAgent", "opus")),
        has_started: true,
        ..Given::default()
    };
    assert_eq!(shown(&given(&draft), &catalog), is("claudeAgent", "opus"));
    let draft = Draft { is_explicit: true, ..draft.clone() };
    assert_eq!(shown(&given(&draft), &catalog), is("claudeAgent", "sonnet"));
}

#[test]
fn a_started_thread_stays_with_its_provider_unless_it_can_be_handed_over() {
    let server = two_providers();
    let catalog = server.catalog();
    let mut draft = Draft::default();
    draft.pick_by_hand(plain("codex", "gpt-old"));
    let mut given = Given {
        draft: Some(&draft),
        thread: Some(plain("claudeAgent", "opus")),
        has_started: true,
        ..Given::default()
    };
    assert_eq!(shown(&given, &catalog), is("claudeAgent", "opus"));
    given.can_switch = true;
    assert_eq!(shown(&given, &catalog), is("codex", "gpt-old"));
}

#[test]
fn a_locked_thread_without_its_provider_names_it_and_does_not_move() {
    let mut server = two_providers();
    server.providers.retain(|it| it.driver == "codex");
    let given =
        Given { thread: Some(plain("claudeAgent", "opus")), has_started: true, ..Given::default() };
    let shown = given.shown(&server.catalog());
    assert_eq!((shown.instance, shown.missing), (None, Some("claudeAgent".into())));
    assert_eq!(shown.model, "opus");
}

#[test]
fn accounts_share_a_conversation_only_within_their_group() {
    let grouped = |id: &str, group: &str| {
        let group = json!({ "continuation": { "groupKey": group } });
        with(provider(id, "codex", json!([model("gpt")])), group)
    };
    let server =
        Server::new(json!([grouped("codex", "a"), grouped("work", "a"), grouped("other", "b")]));
    let catalog = server.catalog();
    let lock = Lock::new(&catalog, "codex", None);
    let allowed: Vec<_> =
        catalog.entries.iter().filter(|it| lock.allows(it)).map(|it| it.id()).collect();
    assert_eq!(allowed, ["codex", "work"]);
}

#[test]
fn a_model_that_disappears_is_kept_only_where_agents_list_their_own() {
    let server = Server::new(json!([
        provider("opencode", "opencode", json!([model("a/one")])),
        provider("claudeAgent", "claudeAgent", json!([model("opus")])),
    ]));
    let catalog = server.catalog();
    let on = |instance: &str| Given {
        thread: Some(chosen(instance, "gone", low())),
        has_started: true,
        ..Given::default()
    };
    assert_eq!(shown(&on("opencode"), &catalog), is("opencode", "gone"));
    assert_eq!(catalog.sendable(&chosen("opencode", "gone", low())).options.unwrap().len(), 1);
    assert_eq!(shown(&on("claudeAgent"), &catalog), is("claudeAgent", "opus"));
}

#[test]
fn an_unusable_provider_gives_way_to_one_that_works() {
    let mut server = two_providers();
    server.providers[0].status = t3_prefs::server::ProviderStatus::Error;
    let catalog = server.catalog();
    assert_eq!(catalog.selectable(None, |_| true).unwrap().id(), "claudeAgent");
}

#[test]
fn hidden_models_and_the_users_order_shape_the_list() {
    let mut server = two_providers();
    let preferences = json!({ "codex": { "hiddenModels": ["gpt-main"], "modelOrder": [] },
        "claudeAgent": { "hiddenModels": [], "modelOrder": ["sonnet"] } });
    server.preferences = serde_json::from_value(preferences).unwrap();
    let catalog = server.catalog();
    let slugs = |id: &str, chosen: Option<&str>, keep| {
        let models = catalog.models(catalog.entry(id).unwrap(), chosen, keep);
        models.iter().map(|it| it.slug().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(slugs("codex", None, Keep::default()), ["gpt-old"]);
    assert_eq!(slugs("claudeAgent", None, Keep::default()), ["sonnet", "opus"]);
    let keep = Keep { hidden: true, unavailable: true };
    assert!(slugs("codex", Some("gpt-main"), keep).contains(&"gpt-main".to_owned()));
}

#[test]
fn a_select_keeps_options_for_the_same_model_only() {
    let server = two_providers();
    let catalog = server.catalog();
    let current = chosen("claudeAgent", "sonnet", low());
    let to = |model: &str| Change::Model {
        instance: "claudeAgent".into(),
        model: model.into(),
        more: false,
    };
    assert_eq!(pick(&catalog, Some(&current), to("sonnet")), Some(current.clone()));
    assert_eq!(pick(&catalog, Some(&current), to("opus")), Some(plain("claudeAgent", "opus")));
}

#[test]
fn options_a_model_does_not_know_are_not_sent() {
    let server = two_providers();
    let catalog = server.catalog();
    let sent = |value: &str| {
        let options = json!([{ "id": "effort", "value": value }, { "id": "other", "value": true }]);
        serde_json::to_value(catalog.sendable(&chosen("claudeAgent", "sonnet", options)).options)
            .unwrap()
    };
    assert_eq!(sent("low"), low());
    assert_eq!(sent("max"), json!([{ "id": "effort", "value": "high" }]));
}

#[test]
fn old_ways_to_say_ultracode_and_fast_still_work() {
    let descriptors =
        |list: Value| serde_json::from_value(json!({ "optionDescriptors": list })).unwrap();
    let saved = |list: Value| serde_json::from_value::<Vec<_>>(list).unwrap();
    let claude = descriptors(json!([
        effort(&["high", "xhigh"], "high"),
        { "type": "boolean", "id": "ultracode", "label": "Ultracode" },
    ]));
    let old = saved(json!([{ "id": "effort", "value": "ultracode" }]));
    assert_eq!(
        serde_json::to_value(options::for_sending("claudeAgent", Some(&claude), &old)).unwrap(),
        json!([{ "id": "effort", "value": "xhigh" }, { "id": "ultracode", "value": true }])
    );
    let codex = descriptors(json!([{ "type": "select", "id": "serviceTier", "label": "Speed",
        "options": [{ "id": "default", "label": "Standard", "isDefault": true },
            { "id": "priority", "label": "Fast" }] }]));
    let old = saved(json!([{ "id": "fastMode", "value": true }]));
    assert_eq!(
        serde_json::to_value(options::for_sending("codex", Some(&codex), &old)).unwrap(),
        json!([{ "id": "serviceTier", "value": "priority" }])
    );
}

#[test]
fn a_pick_the_server_took_is_forgotten_unless_it_changed_meanwhile() {
    let mut draft = Draft::default();
    let first = plain("codex", "gpt-old");
    draft.pick_by_hand(first.clone());
    draft.pick_by_hand(plain("codex", "gpt-main"));
    draft.release(&first);
    assert_eq!(draft.picked(), Some(&plain("codex", "gpt-main")));
    draft.release(&plain("codex", "gpt-main"));
    assert!(draft.is_empty());
}

#[test]
fn one_model_left_of_several_becomes_the_choice() {
    let (one, two) = (plain("codex", "gpt-old"), plain("claudeAgent", "opus"));
    let both = toggle_several(&[], Some(one.clone()), two.clone()).unwrap();
    assert_eq!(both, [one.clone(), two.clone()]);
    assert_eq!(toggle_several(&both, None, one), Err(two));
}

#[test]
fn permissions_stay_within_the_agent_and_the_organization() {
    use RuntimeMode::{ApprovalRequired, Auto, AutoAcceptEdits, FullAccess};
    let some = offered_modes(&[Some(vec![FullAccess, ApprovalRequired])]);
    assert_eq!(some, [ApprovalRequired, FullAccess]);
    assert_eq!(offered_modes(&[Some(vec![FullAccess]), None]).len(), 4);
    assert_eq!(effective_mode(Auto, &some, None), ApprovalRequired);
    assert_eq!(effective_mode(FullAccess, &some, Some(Auto)), ApprovalRequired);
    let all = offered_modes(&[None]);
    assert_eq!(effective_mode(FullAccess, &all, Some(AutoAcceptEdits)), AutoAcceptEdits);
}

#[test]
fn a_used_up_allowance_moves_new_threads_to_the_fallback() {
    let mut server = two_providers();
    let window = |used: u32| {
        json!({ "windows": [{ "id": "primary", "usedPercent": used,
            "resetsAt": "2030-01-01T00:00:00.000Z" }] })
    };
    let (main, spare) = (plain("codex", "gpt-main"), plain("claudeAgent", "opus"));
    let now = t3_prefs::parse_time("2029-12-31T00:00:00.000Z").unwrap();
    let later = t3_prefs::parse_time("2030-01-02T00:00:00.000Z").unwrap();
    server.providers[0].rest.insert("usageLimits".into(), window(99));
    assert_eq!(within_limits(&server.catalog(), main.clone(), Some(&spare), now), main);
    server.providers[0].rest.insert("usageLimits".into(), window(100));
    assert_eq!(within_limits(&server.catalog(), main.clone(), Some(&spare), now), spare);
    assert_eq!(within_limits(&server.catalog(), main.clone(), Some(&spare), later), main);
    let resets_at = t3_prefs::parse_time("2030-01-01T00:00:00.000Z");
    assert_eq!(used_up(&server.catalog(), &main, now), Some(UsedUp { resets_at }));
    server.providers[0].rest["usageLimits"]["windows"][0]["overageAllowed"] = true.into();
    assert_eq!(within_limits(&server.catalog(), main.clone(), Some(&spare), now), main);
}

#[test]
fn search_ranks_exact_names_first_and_forgives_gaps() {
    let fields = |name, slug| Fields {
        name,
        short_name: name,
        service: "",
        driver: "claudeAgent",
        provider: "Claude",
        slug,
        is_favorite: false,
    };
    let sonnet = fields("Sonnet 5", "claude-sonnet-5");
    let old = fields("Sonnet 4.5", "claude-sonnet-4-5");
    assert!(score("sonnet 5", &sonnet) < score("sonnet 5", &old));
    assert!(score("snnt", &sonnet).is_some());
    assert!(score("claude 4", &old).is_some());
    assert_eq!(score("gpt", &sonnet), None);
}

#[test]
fn a_typed_ultrathink_is_seen_and_taken_out_again() {
    assert_eq!(Ultrathink::of("Ultrathink:\nfix it"), Ultrathink::Prefix);
    assert_eq!(options::without_ultrathink("Ultrathink:\nfix it"), "fix it");
    assert_eq!(Ultrathink::of("please ultrathink this"), Ultrathink::Body);
    assert_eq!(Ultrathink::of("fix it"), Ultrathink::None);
}

#[test]
fn names_are_short_and_accounts_of_one_agent_can_be_told_apart() {
    assert_eq!(short_name("Claude Opus 4.8", "claudeAgent"), "Opus 4.8");
    let server = Server::new(json!([
        provider("codex", "codex", json!([])),
        with(provider("codex_work", "codex", json!([])), json!({ "displayName": "Work" })),
        provider("claudeAgent", "claudeAgent", json!([])),
    ]));
    let catalog = server.catalog();
    let badges: Vec<_> =
        catalog.entries.iter().map(|it| provider::badge(&catalog.entries, it).is_some()).collect();
    assert_eq!(badges, [true, true, false]);
    assert_eq!(crate::context::tokens(9_940), "9.9k");
    assert_eq!(crate::context::tokens(999_600), "1m");
}

#[test]
fn the_parts_of_the_context_add_up_to_what_is_used() {
    use crate::context::{Part, parts};
    let usage = |input, cached, output| t3_store::ContextUsage {
        used_tokens: 179_000,
        input_tokens: Some(input),
        cached_input_tokens: Some(cached),
        output_tokens: Some(output),
        ..Default::default()
    };
    let split = vec![(Part::Cached, 176_000), (Part::New, 2_996), (Part::Output, 4)];
    assert_eq!(parts(&usage(178_996, 176_000, 4)), split);
    // Counted over a whole turn.
    assert_eq!(parts(&usage(900_000, 100_000, 4)), [(Part::Used, 179_000)]);
}
