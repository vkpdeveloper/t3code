//! What this build's server says about itself in `apps/server/package.json`.

use std::sync::LazyLock;

pub struct Manifest {
    pub version: String,
    pub node_range: String,
}

pub static SERVER: LazyLock<Manifest> = LazyLock::new(|| {
    let text = include_str!("../../../../server/package.json");
    let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let field = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    Manifest { version: field(&json["version"]), node_range: field(&json["engines"]["node"]) }
});

/// Whether a Node version is in the server's range, such as `^22.16 || >=24.10`.
pub fn supports_node(version: &str) -> bool {
    in_range(version, &SERVER.node_range)
}

fn in_range(version: &str, range: &str) -> bool {
    let parse = |text: &str| {
        let text = text.trim().trim_start_matches('v');
        let mut parts = text.split(['.', '-']).map(|part| part.parse::<u32>().unwrap_or(0));
        [(); 3].map(|()| parts.next().unwrap_or(0))
    };
    let version = parse(version);
    range.split("||").map(str::trim).any(|part| {
        if let Some(low) = part.strip_prefix(">=") {
            version >= parse(low)
        } else {
            let low = parse(part.trim_start_matches('^'));
            version >= low && version[0] == low[0]
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_node_range() {
        let range = "^22.16 || ^23.11 || >=24.10";
        for good in ["22.16.0", "v22.19.0", "23.11.1", "24.10.0", "26.1.0"] {
            assert!(in_range(good, range), "{good}");
        }
        for bad in ["20.1.0", "22.15.9", "23.0.0", "24.9.9", ""] {
            assert!(!in_range(bad, range), "{bad}");
        }
        assert!(!SERVER.version.is_empty() && !SERVER.node_range.is_empty());
    }
}
