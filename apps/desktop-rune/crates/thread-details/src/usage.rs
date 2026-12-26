//! The limits of the account the thread's agent runs on, and how full its context is.

use rune::{Color, Cursor, El, Side, Tx, col, el, row, text};
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{client, now_ms, server, t, t_in, tr};
use t3_store::Store;
use t3_ui::{Icon, agent_icon, disclosure_chevron, font, icon, motion};

use crate::feed::{LimitWindow, Limits, read};
use crate::limits::{Pace, Reading, Tone, weekly, windows};
use crate::row::{self as rows, lines, pressable, unit};
use crate::state::{is_unfolded, set_unfolded};

/// A label, a bar and a value. Rows of one section share the columns.
pub(crate) struct Gauge {
    pub key: &'static str,
    pub label: String,
    /// 0 to 100. Without it there is no bar.
    pub fill: Option<f32>,
    pub tick: Option<f32>,
    pub tone: Tone,
    pub value: String,
    pub details: String,
    /// Room for the widest value of the section.
    pub value_width: f32,
}

impl Gauge {
    pub fn draw(self, app: &App) -> El {
        let c = &app.colors;
        let color = match self.tone {
            Tone::Error => c.error,
            Tone::Warning => c.attention,
            Tone::Plain if self.fill.is_none() => c.text_muted,
            Tone::Plain => c.text_prose,
        };
        let bar = match self.fill {
            Some(fill) => bar(app, fill, self.tick, self.tone),
            None => el().grow(1.0),
        };
        row()
            .key(self.key)
            .w_full()
            .h(24.0)
            .px(10.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .hover_fill(c.hover())
            .focusable(true)
            .focus_ring(1.5, -1.5, c.focus)
            .label(format!("{}: {}", self.label, self.value))
            .help(self.details)
            .help_side(Side::Left)
            .child(
                el().w(48.0)
                    .child(text(self.label).font(font::SMALL).color(c.text_muted).truncate()),
            )
            .child(bar)
            .child(
                row().min_w(self.value_width).justify_end().child(
                    text(self.value).font(font::SMALL_MEDIUM.features("'tnum' 1")).color(color),
                ),
            )
    }
}

fn bar(app: &App, fill: f32, tick: Option<f32>, tone: Tone) -> El {
    let c = &app.colors;
    let color = match tone {
        Tone::Error => c.error,
        Tone::Warning => c.attention,
        Tone::Plain => c.text_muted,
    };
    let share = |percent: f32| (percent / 100.0).clamp(0.0, 1.0);
    let filled = (fill > 0.0).then(|| {
        el().key("fill")
            .absolute(0.0, 3.0)
            .w_frac(share(fill))
            .min_w(6.0)
            .h(3.0)
            .radius(1.5)
            .fill(color)
    });
    let tick = tick.map(|at| {
        el().pin_frac(Some(share(at)), Some(0.0), None, None).w(1.0).h(9.0).fill(c.text_prose)
    });
    el().grow(1.0)
        .min_w(24.0)
        .h(9.0)
        .child(el().absolute(0.0, 3.0).w_full().h(3.0).radius(1.5).fill(c.hairline))
        .children(filled)
        .children(tick)
}

pub(crate) fn context(app: &App, thread: &ThreadRef) -> Option<El> {
    let usage = app.get::<Store>().detail(thread)?.context_usage()?;
    let format = tr(app);
    let max = usage.max_tokens.filter(|max| *max > 0);
    let share = |tokens: u64, max: u64| tokens as f64 / max as f64 * 100.0;
    let used = max.map(|max| share(usage.used_tokens, max).clamp(0.0, 100.0).round() as i64);
    let threshold = usage.auto_compact_threshold.filter(|tokens| *tokens > 0);
    let tick =
        max.zip(threshold).filter(|(max, at)| at < max).map(|(max, at)| share(at, max) as f32);
    let tokens = format.context_tokens(usage.used_tokens);
    let count = |tokens: u64| format.count(tokens as i64);
    let headline = match used {
        Some(used) => t3_prefs::t!(app, "Context: {used}% used", used = used),
        None => t3_prefs::t!(app, "Context: {usedTokens} tokens used", usedTokens = tokens.clone()),
    };
    let of = max.map(|max| {
        t3_prefs::t!(
            app,
            "{used} of {max} tokens",
            used = count(usage.used_tokens),
            max = count(max)
        )
    });
    let input = usage.input_tokens.map(|input| match usage.cached_input_tokens {
        Some(cached) if cached > 0 => t3_prefs::t!(
            app,
            "Input: {tokens}, {cached} cached",
            tokens = count(input),
            cached = count(cached)
        ),
        _ => t3_prefs::t!(app, "Input: {tokens}", tokens = count(input)),
    });
    let output = usage.output_tokens;
    let output = output.map(|output| t3_prefs::t!(app, "Output: {tokens}", tokens = count(output)));
    let compacts = threshold.map(|at| {
        t3_prefs::t!(app, "Compacts automatically at about {tokens} tokens.", tokens = count(at))
    });
    let gauge = Gauge {
        key: "context",
        label: t_in(app, "context window row label", "Context", &[]),
        fill: used.map(|used| used as f32),
        tick,
        tone: match used {
            Some(90..) => Tone::Error,
            Some(80..) => Tone::Warning,
            _ => Tone::Plain,
        },
        value: match max {
            Some(max) => format!("{tokens} / {}", format.context_tokens(max)),
            None => tokens,
        },
        details: lines([Some(headline), of, input, output, compacts]),
        value_width: 0.0,
    };
    Some(unit().child(gauge.draw(app)))
}

fn driver_name(driver: &str) -> &str {
    match driver {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "acpRegistry" => "ACP Registry",
        "cursor" => "Grok Build",
        "githubCopilot" => "GitHub Copilot",
        "kiro" => "Kiro",
        "muse" => "Muse Code",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        other => other,
    }
}

fn notice(app: &App, limits: &Limits) -> Option<String> {
    if limits.needs_usage_access == Some(true) {
        return Some(t(app, "Allow usage access to show this agent's limits.", &[]));
    }
    if let Some(why) = &limits.unavailable {
        let known = match why.reason.as_str() {
            "unsupported" => "This account has no subscription limits.",
            _ => "Could not read limits.",
        };
        return Some(why.message.clone().unwrap_or_else(|| t(app, known, &[])));
    }
    limits.windows.is_empty().then(|| t(app, "No limits reported.", &[]))
}

fn open_usage(app: &mut App, tx: &mut Tx) {
    app.emit(tx, intent::Navigate(Route::Page("usage")));
}

pub(crate) fn limits(app: &App, thread: &ThreadRef) -> Option<El> {
    let record = app.get::<Store>().thread(thread)?;
    let instance = &record.model_selection.instance_id;
    let provider = server::provider(app, &thread.environment, instance)?;
    let limits: Limits = read(provider.rest.get("usageLimits")?)?;
    let name = provider.display_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    let name = name.unwrap_or(driver_name(&provider.driver)).to_owned();
    if let Some(notice) = notice(app, &limits) {
        return Some(unit().child(unavailable(app, notice)));
    }
    let windows = windows(&limits, &provider.driver, &record.model_selection.model);
    let weekly = weekly(&windows, &provider.driver);
    let now = now_ms();

    // Shared by the account's threads, the way its limits are.
    let fold = format!("limits.{}/{instance}", thread.environment);
    let default = weekly.is_none();
    let open = is_unfolded(app, &fold, default);
    let summary: Vec<&LimitWindow> = match weekly {
        Some(weekly) => vec![weekly],
        None if windows.len() > 3 => windows[..2].to_vec(),
        None => windows.clone(),
    };
    let hidden = if weekly.is_some() { 0 } else { windows.len() - summary.len() };
    let c = &app.colors;
    let shares = summary.iter().map(|window| {
        let reading = Reading::of(window, now);
        let color = tone_color(app, reading.tone);
        let share = format!("{}%", displayed(app, reading.left));
        motion::number(app, format!("limit-{}", window.id), share, font::SMALL, color)
    });
    let hidden =
        (hidden > 0).then(|| text(format!("+{hidden}")).font(font::SMALL).color(c.text_muted));
    let summary = row()
        .key("limits-summary")
        .gap(if weekly.is_some() { 6.0 } else { 12.0 })
        .items_center()
        .children(shares)
        .children(hidden);
    let which =
        weekly.filter(|_| !open).map(|weekly| rows::note(weekly.label.clone(), c.text_muted));
    let toggle = {
        let fold = fold.clone();
        move |app: &mut App, tx: &mut Tx| set_unfolded(app, tx, &fold, !open, default)
    };
    let head = rows::line("thread-details-limits")
        .expanded(open)
        .child(agent_icon(app, &provider.driver, 16.0))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(
                    text(name.clone())
                        .font(font::ROW_MEDIUM)
                        .color(c.text_prose)
                        .truncate()
                        .min_w(0.0)
                        .shrink(),
                )
                .children(which),
        )
        .children((!open).then_some(summary))
        .child(disclosure_chevron(app, open, 14.0));
    let tiles = tiles(app, &windows, now);
    let content = motion::expand("thread-details-limit-tiles", open, tiles);
    Some(unit().child(pressable(app, head, name, toggle)).child(content))
}

fn unavailable(app: &App, notice: String) -> El {
    let c = &app.colors;
    let label = t_in(app, "usage limits row label", "Limits", &[]);
    let body = row()
        .key("thread-details-limits-unavailable")
        .w_full()
        .h(24.0)
        .px(10.0)
        .items_center()
        .radius(8.0)
        .help(lines([Some(notice.clone()), Some(t(app, "Open usage", &[]))]))
        .help_side(Side::Left)
        .child(text(label.clone()).font(font::SMALL).color(c.text_muted))
        .child(el().grow(1.0))
        .child(text(t(app, "Unavailable", &[])).font(font::SMALL_MEDIUM).color(c.text_muted));
    pressable(app, body, format!("{label}: {notice}"), open_usage)
}

fn displayed(app: &App, left: i64) -> i64 {
    if client::settings(app).usage_limits_show_used { 100 - left } else { left }
}

fn tone_color(app: &App, tone: Tone) -> Color {
    match tone {
        Tone::Error => app.colors.error,
        Tone::Warning => app.colors.attention,
        Tone::Plain => app.colors.text_prose,
    }
}

/// Two short limits share a line. A long name has one to itself.
fn tiles(app: &App, windows: &[&LimitWindow], now: i64) -> El {
    let is_wide =
        |window: &LimitWindow| window.label.chars().count() > 9 || window.label.contains('·');
    let mut body = col().w_full().px(10.0).pt(2.0).gap(4.0);
    let mut left = windows;
    while let Some((first, rest)) = left.split_first() {
        let mut line = row().w_full().gap(8.0).child(tile(app, first, now));
        left = rest;
        if let Some((second, rest)) =
            rest.split_first().filter(|(it, _)| !is_wide(first) && !is_wide(it))
        {
            line = line.child(tile(app, second, now));
            left = rest;
        }
        body = body.child(line);
    }
    body
}

fn duration(app: &App, ms: i64) -> String {
    let (days, hours, minutes) = (ms / 86_400_000, ms / 3_600_000 % 24, ms / 60_000 % 60);
    if days > 0 {
        t3_prefs::t!(app, "{days}d {hours}h", days = days, hours = hours)
    } else if hours > 0 {
        t3_prefs::t!(app, "{hours}h {minutes}m", hours = hours, minutes = minutes)
    } else {
        t3_prefs::t!(app, "{minutes}m", minutes = minutes.max(1))
    }
}

fn tile(app: &App, window: &LimitWindow, now: i64) -> El {
    let c = &app.colors;
    let reading = Reading::of(window, now);
    let shown = displayed(app, reading.left);
    let shows_used = client::settings(app).usage_limits_show_used;
    let label = window.label.clone();
    let title = if shows_used {
        t3_prefs::t!(app, "{label}: {used}% used", label = label.clone(), used = shown)
    } else {
        t3_prefs::t!(app, "{label}: {left}% left", label = label.clone(), left = shown)
    };
    let pace = reading.pace.zip(reading.time_left).map(|(pace, time_left)| {
        let pace = match pace {
            Pace::Ahead => "Ahead of pace",
            Pace::On => "On pace",
            Pace::Under => "Under pace",
        };
        let left = t3_prefs::t!(app, "{timeLeft}% of the window left", timeLeft = time_left);
        format!("{} · {left}", t(app, pace, &[]))
    });
    let reset = reading.resets_at.map(|at| {
        t3_prefs::t!(
            app,
            "Resets in {duration} · {time}",
            duration = duration(app, at - now),
            time = tr(app).upcoming(at, now)
        )
    });
    let details = lines([Some(title), pace, reset]);
    let share = |percent: i64| (percent as f32 / 100.0).clamp(0.0, 1.0);
    let color = tone_color(app, reading.tone);
    let fill = if reading.tone == Tone::Plain { c.text.alpha(0.10) } else { color.alpha(0.15) };
    let tick = reading.time_left.map(|left| {
        let at = share(if shows_used { 100 - left } else { left });
        let line = el().w(1.0).h(22.0).fill(c.text.alpha(0.4));
        let place = row().h(rows::HEIGHT).items_center().child(line);
        place.pin_frac(Some(at.clamp(0.02, 0.98)), Some(0.0), None, None)
    });
    let body = row()
        .key(format!("limit-tile-{}", window.id))
        .w(0.0)
        .grow(1.0)
        .h(rows::HEIGHT)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .clip_rounded(6.0)
        .cursor(Cursor::Pointer)
        .fill(c.text.alpha(0.055))
        .help(lines([Some(details.clone()), Some(t(app, "Open usage", &[]))]))
        .help_side(Side::Left)
        .child(el().key("fill").absolute(0.0, 0.0).w_frac(share(shown)).h_full().fill(fill))
        .children(tick)
        .child(rows::name(app, label).font(font::SMALL))
        .children(reading.ahead.then(|| icon(Icon::TrendingUp, 12.0).color(color)))
        .child(motion::number(
            app,
            format!("limit-share-{}", window.id),
            format!("{shown}%"),
            font::SMALL_MEDIUM,
            color,
        ));
    pressable(app, body, details, open_usage)
}
