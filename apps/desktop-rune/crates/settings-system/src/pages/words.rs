//! Sizes, failures and small text the pages share.

use rune::{El, text};
use serde_json::Value;
use t3_core::App;
use t3_prefs::{t, tr};
use t3_rpc::RpcError;
use t3_ui::font;

/// `0 B`, `1.25 KB`, `48.3 MB`, `812 GB`.
pub fn bytes(app: &App, value: f64) -> String {
    let (scaled, digits, unit) = scale(value);
    format!("{} {unit}", tr(app).decimal(scaled, digits))
}

fn scale(value: f64) -> (f64, usize, &'static str) {
    if value.round() < 1024.0 {
        return (value.round().max(0.0), 0, "B");
    }
    let round = |value: f64| {
        let two = (value * 100.0).round() / 100.0;
        let one = (value * 10.0).round() / 10.0;
        if two < 10.0 {
            (two, 2)
        } else if one < 100.0 {
            (one, 1)
        } else {
            (value.round(), 0)
        }
    };
    let units = ["KB", "MB", "GB", "TB"];
    let (mut at, mut next) = (0, value / 1024.0);
    let mut scaled = round(next);
    // The unit is chosen after rounding, so 1023.6 KB reads "1.00 MB".
    while scaled.0 >= 1024.0 && at < units.len() - 1 {
        next /= 1024.0;
        at += 1;
        scaled = round(next);
    }
    (scaled.0, scaled.1, units[at])
}

/// What went wrong, in the server's words where it has any.
pub fn why(app: &App, error: &RpcError) -> String {
    match error {
        RpcError::Failed(value) | RpcError::Defect(value) => {
            let named = |key: &str| value.get(key).and_then(Value::as_str);
            let said = named("message").or_else(|| named("reason")).or_else(|| named("detail"));
            said.map_or_else(|| t(app, "An error occurred.", &[]), str::to_owned)
        }
        other => other.to_string(),
    }
}

pub fn faint(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_faint).wrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_three_figures_and_round_before_choosing_the_unit() {
        assert_eq!(scale(1023.4), (1023.0, 0, "B"));
        assert_eq!(scale(1280.0), (1.25, 2, "KB"));
        assert_eq!(scale(1023.6 * 1024.0), (1.0, 2, "MB"));
        assert_eq!(scale(150.4 * 1024.0 * 1024.0), (150.0, 0, "MB"));
    }
}
