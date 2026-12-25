//! What the app says about limits: resets, banked credits, and why some are missing.
//! Port of `packages/shared/src/usageLimitsCopy.ts`.

use t3_prefs::{Translator, parse_time};

use crate::limits::{Machine, Redeem, labelled, unread_hub_accounts};
use crate::pools::resets_at;
use crate::wire::{LimitWindow, Limits, Ordered, ResetCredits, UnavailableReason};

const MINUTE: i64 = 60_000;

/// Why there are no figures to show, or `None` when there are.
pub fn limits_notice(tr: &Translator, limits: &Limits) -> Option<String> {
    if limits.needs_usage_access {
        return Some(tr.t("Allow usage access to show this agent's limits.", &[]));
    }
    if let Some(unavailable) = &limits.unavailable {
        return Some(unavailable.message.clone().unwrap_or_else(|| match unavailable.reason {
            UnavailableReason::Unsupported => tr.t("This account has no subscription limits.", &[]),
            UnavailableReason::ProbeFailed => tr.t("Could not read limits.", &[]),
        }));
    }
    limits.windows.is_empty().then(|| tr.t("No limits reported.", &[]))
}

pub fn notices(tr: &Translator, machines: &[Machine]) -> Vec<String> {
    let mut notices: Vec<String> = Vec::new();
    let mut add = |notice: String| {
        if !notices.contains(&notice) {
            notices.push(notice);
        }
    };
    let unread = unread_hub_accounts(machines);
    for machine in machines {
        let name = |subject: &str| labelled(machines, &machine.label, subject);
        for login in &machine.logins {
            let Some(limits) = login.reported() else { continue };
            // An account without limits is no news, and a usage link shows its own message.
            let bare = limits.unavailable.as_ref().is_some_and(|unavailable| {
                unavailable.reason == UnavailableReason::Unsupported
                    && (unavailable.message.is_none() || limits.external_usage.is_some())
            });
            if bare {
                continue;
            }
            if let Some(notice) = limits_notice(tr, limits) {
                let login = login.name.as_deref().unwrap_or(&login.driver);
                add(format!("{}: {notice}", name(login)));
            }
        }
        for source in &machine.sources {
            let named = name(&source.label);
            let accounts = if source.kind == "http" {
                source.quota_accounts.len()
            } else {
                source.accounts.len()
            };
            if let Some(error) = &source.error {
                add(format!("{named}: {error}"));
            } else if source.accounts.is_empty() && !source.unread_providers.is_empty() {
                add(tr.t(
                    "{source}: No Codex, Claude, or Grok accounts. Skipped {providers}.",
                    &[
                        ("source", named.as_str().into()),
                        ("providers", source.unread_providers.join(", ").into()),
                    ],
                ));
            } else if accounts == 0 {
                add(tr.t("{source}: No accounts reported.", &[("source", named.as_str().into())]));
            }
            for account in &source.accounts {
                let found = unread.iter().find(|(unread, _)| std::ptr::eq(*unread, account));
                if let Some((_, account_name)) = found
                    && let Some(notice) = limits_notice(tr, &account.usage_limits)
                {
                    add(format!("{named} · {account_name}: {notice}"));
                }
            }
        }
    }
    notices
}

pub const CHATGPT_USAGE: &str = "https://chatgpt.com/#settings/Usage";

/// A page that shows the usage of accounts this app cannot read.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageLink {
    pub label: String,
    pub url: String,
    pub driver: String,
    pub message: Option<String>,
    pub accounts: Vec<String>,
}

pub fn usage_links(tr: &Translator, machines: &[Machine]) -> Vec<UsageLink> {
    let mut links: Ordered<UsageLink> = Ordered::default();
    for machine in machines {
        for login in machine.logins.iter().filter(|login| login.authenticated) {
            let Some(limits) = login.reported() else { continue };
            let Some(page) = &limits.external_usage else { continue };
            let link = links.entry(&format!("{}\0{}", login.driver, page.url), || UsageLink {
                label: page.label.clone(),
                url: page.url.clone(),
                driver: login.driver.clone(),
                message: None,
                accounts: Vec::new(),
            });
            if link.message.is_none() {
                link.message = limits.unavailable.as_ref().and_then(|u| u.message.clone());
            }
            let provider = login.name.as_deref().unwrap_or(&login.instance);
            let account = tr.t(
                "{provider} on {environment}",
                &[("provider", provider.into()), ("environment", machine.label.as_str().into())],
            );
            if !link.accounts.contains(&account) {
                link.accounts.push(account);
            }
        }
    }
    links.items
}

impl UsageLink {
    pub fn explanation(&self, tr: &Translator) -> Option<String> {
        if self.url == CHATGPT_USAGE {
            return Some(tr.t(
                "T3 Code cannot show limits for ChatGPT connections. View your usage in ChatGPT, or use a Codex CLI subscription login to see limits here.",
                &[],
            ));
        }
        self.message.clone()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResetStyle {
    /// `resets in 2h 5m`
    Full,
    /// `in 2h 5m`
    In,
    /// `↻ 2h 5m`
    Refill,
}

pub fn resets_in(
    tr: &Translator,
    window: &LimitWindow,
    now: i64,
    style: ResetStyle,
) -> Option<String> {
    let left = resets_at(window)? - now;
    if left <= 0 {
        return Some(tr.t("resets now", &[]));
    }
    if left < MINUTE {
        return Some(tr.t("Resets momentarily", &[]));
    }
    let duration = [("duration", tr.countdown(left).into())];
    Some(match style {
        ResetStyle::Full => tr.t("resets in {duration}", &duration),
        ResetStyle::In => tr.t_in("time until a usage window resets", "in {duration}", &duration),
        ResetStyle::Refill => tr.t("↻ {duration}", &duration),
    })
}

/// A banked reset as offered to the person.
#[derive(Clone, Debug, PartialEq)]
pub struct CreditChoice {
    pub credit: Option<String>,
    pub summary: String,
    pub action: String,
    pub confirm: String,
    pub available: u32,
}

pub fn credit_choices(
    tr: &Translator,
    credits: &ResetCredits,
    redeem: &Redeem,
    now: i64,
) -> Vec<CreditChoice> {
    let expires =
        |at: &Option<String>| parse_time(at.as_deref()?).map(|at| tr.countdown((at - now).max(0)));
    if let (Some(options), Redeem::Login { .. }) = (&credits.options, redeem) {
        return options
            .iter()
            .map(|option| {
                let mut args = vec![
                    ("label", option.label.as_str().into()),
                    ("count", option.available_count.into()),
                ];
                let summary = match expires(&option.expires_at) {
                    Some(expires) => {
                        args.push(("expires", expires.into()));
                        tr.t("{label} · {count} left · expires in {expires}", &args)
                    }
                    None => tr.t("{label} · {count} left", &args),
                };
                CreditChoice {
                    credit: Some(option.credit_id.clone()),
                    summary,
                    action: tr.t_in("button that redeems a reset credit", "Use", &[]),
                    confirm: tr.t(
                        "{label}: {description} This cannot be undone.",
                        &[
                            ("label", option.label.as_str().into()),
                            ("description", option.description.as_str().into()),
                        ],
                    ),
                    available: option.available_count,
                }
            })
            .collect();
    }
    let count = credits.available_count;
    let summary = match expires(&credits.next_expires_at) {
        _ if count == 0 => tr.t("No reset credits banked", &[]),
        Some(expires) => tr.t(
            "{count} banked · expires in {expires}",
            &[("count", count.into()), ("expires", expires.into())],
        ),
        None => tr.t("{count} banked", &[("count", count.into())]),
    };
    vec![CreditChoice {
        credit: None,
        summary,
        action: tr.t("Use reset", &[]),
        confirm: tr.t(
            "This redeems one credit on your account and clears the current rate-limit windows. It cannot be undone.",
            &[],
        ),
        available: count,
    }]
}
