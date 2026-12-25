//! One account's part of a limit's bar, and everything known about it.

use rune::Cx;
use rune::{Color, El, LineCap, Shape, TextStyle, Tx, canvas_with, col, el, row, text};
use t3_core::App;
use t3_prefs::{parse_time, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Placement, agent_icon, font, hover_card, icon, separator,
};

use crate::credits;
use crate::limits::{Account, driver_name};
use crate::limits_view::{DRAWN, displayed};
use crate::look::{MEDIUM, accent, chip, initials, muted, tabular};
use crate::notices::{ResetStyle, credit_choices, resets_in};
use crate::pools::{Member, Pool, PoolWindow, remaining, time_left};
use crate::state::{Redemption, Usage};
use crate::wire::{LimitWindow, WindowKind};

const GAP: f32 = 4.0;
/// A bar this wide has room for names inside its segments.
const ROOMY: f32 = 672.0;

pub struct Bar<'a> {
    pub key: &'a str,
    pub pool: &'a Pool,
    pub window: &'a PoolWindow,
    pub width: f32,
}

pub fn name(account: &Account) -> &str {
    account.name.as_deref().unwrap_or_else(|| driver_name(&account.driver))
}

/// The account's name, or its address as a chip.
pub fn named(app: &App, account: &Account, style: TextStyle) -> El {
    match (&account.name, &account.email) {
        (None, Some(email)) => chip(email, 16.0),
        _ => text(name(account).to_owned()).font(style).color(app.colors.text).truncate().shrink(),
    }
}

fn banked(account: &Account) -> u32 {
    account.limits.reset_credits.as_ref().map_or(0, |credits| credits.available_count)
}

/// When it refills, and how many resets are banked.
fn badge(app: &App, account: &Account, window: &LimitWindow, color: Color) -> Option<El> {
    let now = app.get::<Usage>().now;
    let refill = resets_in(&tr(app), window, now, ResetStyle::Refill);
    let credits = banked(account);
    if refill.is_none() && credits == 0 {
        return None;
    }
    let style = tabular(font::TINY);
    let both = refill.is_some() && credits > 0;
    let mut badge = row().items_center().gap(6.0);
    badge = badge.children(refill.map(|refill| text(refill).font(style).color(color)));
    if both {
        badge = badge.child(text("·").font(style).color(app.colors.text_muted));
    }
    if credits > 0 {
        let count = text(credits.to_string()).font(tabular(font::TINY_MEDIUM));
        let ticket = icon(Icon::Ticket, 12.0).color(app.colors.text);
        badge = badge
            .child(row().items_center().gap(2.0).child(ticket).child(count.color(app.colors.text)));
    }
    Some(badge)
}

/// Diagonal lines over the part that comes back at the next reset.
fn hatch(color: Color) -> El {
    canvas_with(move |[width, height], _| {
        let count = ((width + height) / 7.0).ceil() as usize;
        (0..=count).fold(Shape::new(), |shape, line| {
            let x = line as f32 * 7.0;
            shape.line([x, 0.0], [x - height, height], 1.0, LineCap::Butt, color.alpha(0.3))
        })
    })
}

impl Bar<'_> {
    pub fn build(&self, app: &App, _: &mut Cx<App>) -> El {
        let count = self.pool.accounts.len();
        let roomy = self.width >= ROOMY;
        let height = if roomy { 32.0 } else { 20.0 };
        let mut segments = Vec::new();
        let mut legend = Vec::new();
        for (index, account) in self.pool.accounts.iter().enumerate() {
            let Some(member) = self.window.member(index) else {
                let capped =
                    self.window.kind == WindowKind::Monthly && account.limits.zero_spend_cap;
                let cell = el().key(account.key.clone()).h(height).min_w(0.0);
                segments.push(if capped { self.capped(app, cell, account, roomy) } else { cell });
                continue;
            };
            segments.push(self.segment(app, index, account, member, roomy, height));
            if !roomy {
                legend.push(self.legend(app, index, account, member));
            }
        }
        let bar = el().w_full().h(height).equal_columns(count).gaps(0.0, GAP).children(segments);
        col().min_w(0.0).gap(4.0).child(bar).children(legend)
    }

    fn capped(&self, app: &App, cell: El, account: &Account, roomy: bool) -> El {
        let c = &app.colors;
        let cap = text(t!(app, "$0 cap")).font(font::SMALL).color(c.text_muted);
        let who = roomy.then(|| named(app, account, font::SMALL));
        let line = row().w_full().h_full().items_center().gap(6.0).px(8.0);
        cell.radius(6.0)
            .border(1.0, c.border)
            .border_dash(3.0, 3.0)
            .child(line.children(who).child(cap))
    }

    fn segment(
        &self,
        app: &App,
        index: usize,
        account: &Account,
        member: &Member,
        roomy: bool,
        height: f32,
    ) -> El {
        let c = &app.colors;
        let usage = app.get::<Usage>();
        let used = t3_prefs::client::settings(app).usage_limits_show_used;
        let left = remaining(&member.window);
        let shown = displayed(app, left) as f32 / 100.0;
        let filled = if usage.drawn.contains(DRAWN) { shown } else { 0.0 };
        let color = accent(app, account.accent.as_deref(), &account.driver);
        let several = self.pool.accounts.len() > 1;
        let restores = self.window.refills.iter().any(|refill| refill.account == index);
        let coming = (100.0 - left as f64).min(member.refill) as f32 / 100.0;
        let hatched = left < 100 && restores && coming > 0.0;

        let mut fill = el()
            .key("fill")
            .pin(Some(0.0), Some(0.0), None, Some(0.0))
            .w_frac(filled)
            .radius(6.0)
            .fill(color.alpha(0.35))
            .animate_layout();
        let mut inside = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_rounded(6.0);
        if hatched && used && shown > 0.0 {
            let part = hatch(color).pin(None, Some(0.0), Some(0.0), Some(0.0));
            fill = fill.clip_rounded(6.0).child(part.w_frac((coming / shown).min(1.0)));
        }
        inside = inside.child(fill);
        if hatched && !used {
            let part = hatch(color).pin(None, Some(0.0), Some(0.0), Some(0.0)).w_frac(coming);
            inside = inside.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).child(part));
        }

        let count = self.pool.accounts.len() as f32;
        let width = ((self.width - GAP * (count - 1.0)) / count).max(1.0);
        let even = time_left(&member.window, usage.now).map(|left| displayed(app, left) as f32);
        // The mark needs 6 points to stand clear of the ends.
        let tick = even.filter(|_| width >= 6.0).map(|at| {
            let at = (at / 100.0).clamp(3.0 / width, 1.0 - 3.0 / width);
            // A name or a number in the bar keeps its middle clear.
            let whole = roomy && !several;
            let end = if whole {
                height
            } else if roomy {
                6.0
            } else {
                4.0
            };
            let part = |top: bool| {
                let line = el().w(2.0).h(end - if whole { 4.0 } else { 1.0 }).fill(c.text);
                let part = row().w(6.0).h(end).fill(c.canvas).center().child(line.radius(1.0));
                part.pin(Some(0.0), top.then_some(0.0), None, (!top).then_some(0.0))
            };
            el().key("even")
                .left_frac(at)
                .w(6.0)
                .h(height)
                .offset(-3.0, 0.0)
                .child(part(true))
                .children((!whole).then(|| part(false)))
        });
        inside = inside.children(tick);

        let label = if roomy {
            let badge = badge(app, account, &member.window, c.text)
                .map(|badge| badge.px(6.0).py(2.0).radius(4.0).fill(c.canvas.alpha(0.85)));
            let mut line = row().w_full().h_full().px(8.0).gap(6.0).items_center();
            if several {
                let percent = format!("{}%", displayed(app, left));
                let percent = text(percent).font(tabular(font::SMALL_MEDIUM)).color(c.text);
                line = line
                    .child(named(app, account, font::SMALL_MEDIUM))
                    .child(percent)
                    .child(el().grow(1.0));
            } else if even.is_none_or(|at| at <= 50.0) {
                // Away from the mark, which spans the whole height here.
                line = line.child(el().grow(1.0));
            }
            line.children(badge)
        } else {
            let number = text((index + 1).to_string()).font(font::MICRO);
            row().w_full().h_full().center().child(number.color(c.text.alpha(0.8)))
        };
        let segment = el()
            .w_full()
            .h(height)
            .min_w(0.0)
            .radius(6.0)
            .fill(c.row_highlight)
            .role("img")
            .label(self.spoken(app, account, &member.window))
            .focusable(true)
            .focus_ring(1.5, -1.5, c.focus)
            .child(inside)
            .child(label);
        self.with_details(app, "segment", index, account, member, segment)
    }

    fn with_details(
        &self,
        app: &App,
        part: &str,
        index: usize,
        account: &Account,
        member: &Member,
        content: El,
    ) -> El {
        let key = format!("{}-{part}-{}", self.key, account.key);
        hover_card(app, &key, content, Placement::Top, || {
            self.details(app, index, account, &member.window)
        })
    }

    fn legend(&self, app: &App, index: usize, account: &Account, member: &Member) -> El {
        let c = &app.colors;
        let color = accent(app, account.accent.as_deref(), &account.driver);
        let number = text((index + 1).to_string()).font(font::MICRO).color(c.text.alpha(0.8));
        let percent = format!("{}%", displayed(app, remaining(&member.window)));
        let line = row()
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(8.0)
            .radius(6.0)
            .items_center()
            .hover_fill(c.row_hover)
            .child(
                row().size(16.0, 16.0).radius(4.0).center().fill(color.alpha(0.35)).child(number),
            )
            .child(named(app, account, font::SMALL_MEDIUM))
            .child(text(percent).font(tabular(font::SMALL_MEDIUM)).color(c.text))
            .child(el().grow(1.0))
            .children(badge(app, account, &member.window, c.text_muted));
        self.with_details(app, "legend", index, account, member, line)
    }

    fn spoken(&self, app: &App, account: &Account, window: &LimitWindow) -> String {
        let now = app.get::<Usage>().now;
        let name = match (&account.name, &account.email) {
            (None, Some(email)) => initials(email),
            _ => name(account).to_owned(),
        };
        let left = remaining(window);
        let used = t3_prefs::client::settings(app).usage_limits_show_used;
        let credits = banked(account);
        let banked = (credits > 0).then(|| {
            t!(
                app,
                "{count, plural, one {{count} reset credit banked} other {{count} reset credits banked}}",
                count = credits
            )
        });
        let parts = [
            Some(match used {
                true => t!(app, "{name}: {used}% used", name = name, used = 100 - left),
                false => t!(app, "{name}: {remaining}% left", name = name, remaining = left),
            }),
            resets_in(&tr(app), window, now, ResetStyle::Full),
            time_left(window, now)
                .map(|left| t!(app, "{timeLeft}% of the window left", timeLeft = left)),
            banked,
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    fn details(&self, app: &App, index: usize, account: &Account, window: &LimitWindow) -> El {
        let c = &app.colors;
        let usage = app.get::<Usage>();
        let translator = tr(app);
        let now = usage.now;
        let used = t3_prefs::client::settings(app).usage_limits_show_used;
        let line = |label: String, value: String| {
            let value = text(value).font(tabular(font::SMALL)).color(c.text);
            row()
                .w_full()
                .gap(12.0)
                .child(muted(app, label).w(72.0))
                .child(value.grow(1.0).min_w(0.0).wrap())
        };
        let mark = match (&account.redeem, &account.email) {
            (Some(_), _) | (None, None) => agent_icon(app, &account.driver, 16.0),
            (None, Some(email)) => chip(email, 16.0),
        };
        let title = text(name(account).to_owned()).font(MEDIUM).color(c.text).truncate().shrink();
        let head = col()
            .w_full()
            .gap(2.0)
            .items_start()
            .child(row().w_full().items_center().gap(8.0).child(mark).child(title))
            .children(account.email.as_ref().map(|email| address(app, &account.key, email)));

        let signed_in: Vec<&str> =
            account.environments.iter().map(|(_, label)| label.as_str()).collect();
        let place = match &account.source {
            _ if !signed_in.is_empty() => Some((t!(app, "Signed in"), signed_in.join(", "))),
            Some(source) => {
                Some((t_in(app, "signed in through a source", "Via", &[]), source.clone()))
            }
            None => None,
        };
        let plan = account.plan.clone();
        let plan = plan.map(|plan| line(t_in(app, "subscription plan", "Plan", &[]), plan));
        let place = place.map(|(label, value)| line(label, value));
        let origin: Vec<El> = plan.into_iter().chain(place).collect();

        let left = remaining(window);
        let percent = format!("{}%", displayed(app, left));
        let mut facts = vec![match used {
            true => line(t_in(app, "consumed usage", "Used", &[]), percent),
            false => line(t_in(app, "remaining usage", "Left", &[]), percent),
        }];
        if let Some(at) = window.resets_at.as_deref().and_then(parse_time) {
            let mut when = translator.upcoming(at, now);
            if let Some(reset) = resets_in(&translator, window, now, ResetStyle::In) {
                when = format!("{when} · {reset}");
            }
            facts.push(line(t_in(app, "when the usage window resets", "Resets", &[]), when));
        }
        if let Some(even) = time_left(window, now) {
            let even = match used {
                true => t!(app, "{elapsed}% used by now", elapsed = 100 - even),
                false => t!(app, "{timeLeft}% left by now", timeLeft = even),
            };
            facts.push(line(t!(app, "Even pace"), even));
        }
        let refill = self.window.refills.iter().find(|refill| refill.account == index);
        if let Some(refill) = refill.filter(|refill| refill.restores > 0) {
            facts.push(line(
                t_in(app, "a reset credit restores part of the pool", "Restores", &[]),
                t!(app, "+{percent}% of pool", percent = refill.restores),
            ));
        }
        let group = |lines: Vec<El>| {
            (!lines.is_empty()).then(|| {
                let lines = col().w_full().gap(4.0).children(lines);
                col().w_full().gap(10.0).child(separator(app)).child(lines)
            })
        };
        col()
            .w(288.0)
            .gap(10.0)
            .child(head)
            .children(group(origin))
            .children(group(facts))
            .children(group(self.credits(app, account)))
    }

    fn credits(&self, app: &App, account: &Account) -> Vec<El> {
        let usage = app.get::<Usage>();
        let (Some(redeem), Some(credits)) = (&account.redeem, &account.limits.reset_credits) else {
            return Vec::new();
        };
        if credits.available_count == 0 {
            return Vec::new();
        }
        let busy = usage.redeems.get(&account.key) == Some(&Redemption::Using);
        let choices = credit_choices(&tr(app), credits, redeem, usage.now);
        let row_of = |(index, choice): (usize, crate::notices::CreditChoice)| {
            let summary = muted(app, choice.summary.clone()).wrap().grow(1.0).min_w(0.0);
            let action = (choice.available > 0).then(|| {
                let label = if busy { t!(app, "Using…") } else { choice.action.clone() };
                let (account, redeem) = (account.key.clone(), redeem.clone());
                Button::new(label)
                    .key(format!("credit-{}-{index}", account))
                    .kind(ButtonKind::Outline)
                    .size(ButtonSize::Xs)
                    .disabled(busy)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        credits::ask(app, tx, account.clone(), redeem.clone(), choice.clone());
                    })
                    .build(app)
            });
            row().w_full().items_center().gap(12.0).child(summary).children(action)
        };
        choices.into_iter().enumerate().map(row_of).collect()
    }
}

/// An address, hidden until pressed.
fn address(app: &App, account: &str, email: &str) -> El {
    let shown = app.get::<Usage>().revealed.contains(account);
    let help = match shown {
        true => t!(app, "Click to hide email"),
        false => t!(app, "Click to reveal email"),
    };
    let account = account.to_owned();
    let words = if shown { email.to_owned() } else { "•".repeat(12) };
    row()
        .key("address")
        .radius(4.0)
        .role("button")
        .label(t!(app, "Toggle account email visibility"))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, app.colors.focus)
        .help(help)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let revealed = &mut app.get_mut::<Usage>().revealed;
            if !revealed.remove(&account) {
                revealed.insert(account.clone());
            }
            tx.animated();
        })
        .child(muted(app, words).truncate())
}

/// What became of the resets used on this pool's accounts.
pub fn outcomes(app: &App, pool: &Pool) -> Vec<El> {
    let usage = app.get::<Usage>();
    let outcome = |account: &Account| {
        let said = match usage.redeems.get(&account.key)? {
            Redemption::Using => t!(app, "Using reset credit…"),
            Redemption::Done(said) => said.clone(),
        };
        let line = row().key(format!("redeem-{}", account.key)).w_full().items_center().gap(4.0);
        let line = line.role("status").child(named(app, account, font::SMALL_MEDIUM));
        Some(line.child(muted(app, said).wrap().shrink()))
    };
    pool.accounts.iter().filter_map(outcome).collect()
}
