//! How full the agent's context window is.

use rune::{El, col, row, text};
use rune_kit::Placement;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{Tone, font, hover_card, progress_ring};

/// None until the agent has said how much it used.
pub fn meter(app: &App, thread: &ThreadRef) -> Option<El> {
    let usage = app.get::<Store>().detail(thread)?.context_usage()?;
    let c = &app.colors;
    let limit = usage.max_tokens.filter(|max| *max > 0);
    let used = tokens(usage.used_tokens);
    let share = limit.map(|max| (usage.used_tokens as f32 / max as f32).min(1.0));
    let percent = share.map(|share| format!("{}%", percent(share)));
    let title = match &percent {
        Some(percent) => t(app, "Context: {used} used", &[("used", percent.as_str().into())]),
        None => t(app, "Context: {tokens} tokens used", &[("tokens", used.as_str().into())]),
    };
    let ink = match share {
        Some(share) if share >= 0.9 => Tone::Error.color(app),
        Some(share) if share >= 0.8 => Tone::Warning.color(app),
        _ => c.text_muted,
    };
    let shown = percent.unwrap_or_else(|| used.clone());
    let ring = share.map(|share| progress_ring(app, title.clone(), share, 14.0));
    let trigger = row()
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .items_center()
        .role("status")
        .label(title.clone())
        .children(ring)
        .child(text(shown).font(font::SMALL).font_features([(*b"tnum", 1)]).color(ink));
    let line = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let card = || {
        let of_limit = limit.map(|max| {
            let max = tokens(max);
            let args = [("used", used.as_str().into()), ("max", max.as_str().into())];
            line(t(app, "{used} of {max} tokens", &args))
        });
        let input = usage.input_tokens.map(|input| {
            let input = tokens(input);
            match usage.cached_input_tokens.filter(|cached| *cached > 0) {
                Some(cached) => {
                    let cached = tokens(cached);
                    let args =
                        [("tokens", input.as_str().into()), ("cached", cached.as_str().into())];
                    line(t(app, "Input: {tokens}, {cached} cached", &args))
                }
                None => line(t(app, "Input: {tokens}", &[("tokens", input.as_str().into())])),
            }
        });
        let output = usage.output_tokens.map(|output| {
            line(t(app, "Output: {tokens}", &[("tokens", tokens(output).as_str().into())]))
        });
        let compacts = usage.auto_compact_threshold.map(|at| {
            let args = [("tokens", tokens(at))];
            let args = args.each_ref().map(|(name, at)| (*name, at.as_str().into()));
            line(t(app, "Compacts automatically at about {tokens} tokens.", &args))
        });
        col()
            .max_w(260.0)
            .gap(2.0)
            .child(text(title.clone()).font(font::SMALL_MEDIUM).color(c.text))
            .children(of_limit)
            .children(input)
            .children(output)
            .children(compacts)
    };
    Some(hover_card(app, "composer-context", trigger, Placement::Top, card))
}

fn percent(share: f32) -> String {
    let percent = share * 100.0;
    if percent < 10.0 {
        let text = format!("{percent:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    } else {
        format!("{percent:.0}")
    }
}

/// 940, 9.9k, 120k, 1.2m.
pub fn tokens(count: u64) -> String {
    let short = |value: f64, unit: &str| {
        let text = format!("{value:.1}");
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    match count {
        0..1_000 => count.to_string(),
        1_000..10_000 => short(count as f64 / 1e3, "k"),
        10_000..999_500 => format!("{:.0}k", count as f64 / 1e3),
        _ => short(count as f64 / 1e6, "m"),
    }
}
