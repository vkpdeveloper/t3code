use super::*;

fn load(code: &str) -> Translator {
    Translator::load(code, TimestampFormat::TwentyFourHour)
}

#[test]
fn english_catalog_keys_are_what_this_computes() {
    let catalog: HashMap<&str, Value> = serde_json::from_str(LANGUAGES[0].catalog).unwrap();
    let known = catalog
        .iter()
        .filter(|(key, value)| message::key(&message::from_catalog(value), None) == **key)
        .count();
    // The rest have a context, which the catalog does not hold, or are elements.
    assert!(known > 9000, "{known} of {}", catalog.len());
}

#[test]
fn messages_come_back_translated() {
    let german = load("de");
    assert_eq!(german.t("just now", &[]), "gerade eben");
    assert_eq!(german.t("{count}m ago", &[("count", 5.into())]), "vor 5 Min.");
    assert_ne!(german.t("New thread in {project}", &[("project", "x".into())]), "New thread in x");
}

#[test]
fn text_nobody_translated_stays_english() {
    let german = load("de");
    let files = "{n, plural, one {{n} zorble} other {{n} zorbles}} in {{braces}}";
    assert_eq!(german.t(files, &[("n", 1.into())]), "1 zorble in {braces}");
    assert_eq!(german.t(files, &[("n", 2.into())]), "2 zorbles in {braces}");
    assert_eq!(load("tlh").code(), "en");
}

#[test]
fn plurals_follow_the_language() {
    let tree =
        message::parse("{n, plural, =0 {none} one {# a} few {b} many {c} other {d}}").unwrap();
    let polish = Loaded::new(LANGUAGES.iter().find(|language| language.code == "pl").unwrap());
    let form = |n: i64| {
        let mut out = String::new();
        polish.render(&tree, &[("n", n.into())], &mut out);
        out
    };
    assert_eq!([0, 1, 3, 5, 22].map(form), ["none", "# a", "b", "c", "b"]);
}

#[test]
fn the_system_language_is_matched_loosely_but_not_traditional_chinese() {
    let pick = |tags: &[&str]| {
        resolve("system", &tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>()).code
    };
    assert_eq!(pick(&["pt_PT", "de"]), "pt-BR");
    assert_eq!(pick(&["zh-Hant-TW", "fr-CA"]), "fr");
    assert_eq!(pick(&["zh-Hans-CN"]), "zh");
    assert_eq!(pick(&["xx"]), "en");
}

#[test]
fn amounts_and_durations_read_as_in_the_web_app() {
    let (english, german) = (load("en"), load("de"));
    let tokens = [999, 1_000, 1_234, 12_345, 999_499, 999_500, 1_500_000_000];
    let expected = ["999", "1K", "1.23K", "12.3K", "999K", "1M", "1.5B"];
    assert_eq!(tokens.map(|n| english.tokens(n)), expected);
    assert_eq!(german.tokens(1_234), "1,23K");
    let durations = [340, 4_240, 59_500, 125_000, 3_600_000, 3_605_000];
    let expected = ["340ms", "4.2s", "1m 0s", "2m 5s", "1h", "1h 5s"];
    assert_eq!(durations.map(|ms| english.duration(ms)), expected);
    assert_eq!(english.usd(-12_345.6), "-$12,345.60");
    assert_eq!(german.usd(12_345.6), "12.345,60\u{a0}$");
    assert_eq!([0.0004, 0.5, 0.9999].map(|n| english.percent(n, 1)), ["<0.1%", "50.0%", ">99.9%"]);
    assert_eq!(english.context_tokens(1_250), "1.3k");
    let twelve = Translator::load("en", TimestampFormat::TwelveHour);
    assert_eq!(
        ["00:05", "12:00", "19:48"].map(|t| twelve.time_of_day(t)),
        ["12:05 AM", "12:00 PM", "7:48 PM"]
    );
    assert_eq!(german.time_of_day("7:48"), "07:48");
}
