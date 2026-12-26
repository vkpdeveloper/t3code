//! Which of two versions is behind, and which release track a version belongs to.

/// The version this app was released as. Local builds have the package's own, which is older than
/// any server, so they offer no updates.
pub fn app_version() -> &'static str {
    option_env!("T3CODE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Nightly builds are told apart by their date and number, everything else by `1.2.3` alone.
pub(crate) fn is_behind(server: &str, app: &str) -> bool {
    match (core(server), core(app)) {
        (Some(ours), Some(theirs)) => match (nightly(server), nightly(app)) {
            (Some(built), Some(newer)) => (ours, built) < (theirs, newer),
            _ => ours < theirs,
        },
        _ => server != app,
    }
}

fn core(version: &str) -> Option<[u64; 3]> {
    let version = version.split(['-', '+']).next()?;
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let core = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(core)
}

fn nightly(version: &str) -> Option<(u64, u64)> {
    let (date, number) = version.split_once("-nightly.")?.1.split_once('.')?;
    Some((date.parse().ok()?, number.parse().ok()?))
}

#[derive(Clone, Copy, PartialEq)]
enum Track {
    Stable,
    Nightly,
    Preview,
}

fn track(version: &str) -> Track {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let named = version.split_once('-').and_then(|(_, rest)| {
        let mut parts = rest.split('.');
        let track = match parts.next()? {
            "nightly" => Track::Nightly,
            "preview" => Track::Preview,
            _ => return None,
        };
        let (date, number) = (parts.next()?, parts.next()?);
        let whole = date.len() == 8 && digits(date) && digits(number) && parts.next().is_none();
        whole.then_some(track)
    });
    named.unwrap_or(Track::Stable)
}

/// Servers refuse to go from Stable to Nightly or back in an ordinary update.
pub(crate) fn crosses_track(from: &str, to: &str) -> bool {
    let (from, to) = (track(from), track(to));
    from != to && from != Track::Preview && to != Track::Preview
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_behind_by_its_release_and_a_nightly_by_its_build() {
        assert!(is_behind("0.1.9", "0.1.10"));
        assert!(!is_behind("0.1.10", "0.1.10"));
        assert!(!is_behind("0.2.0", "0.1.10"));
        // The same release under another name is not behind.
        assert!(!is_behind("0.1.10-nightly.20261201.4", "0.1.10"));
        assert!(is_behind("0.1.10-nightly.20261201.4", "0.1.10-nightly.20261201.12"));
        assert!(!is_behind("0.1.10-nightly.20261202.1", "0.1.10-nightly.20261201.12"));
    }

    #[test]
    fn only_stable_and_nightly_are_kept_apart() {
        assert!(crosses_track("0.1.9", "0.2.0-nightly.20261201.4"));
        assert!(crosses_track("0.1.9-nightly.20261201.4", "0.2.0"));
        assert!(!crosses_track("0.1.9", "0.2.0"));
        assert!(!crosses_track("0.1.9-preview.20261201.4", "0.2.0"));
    }
}
