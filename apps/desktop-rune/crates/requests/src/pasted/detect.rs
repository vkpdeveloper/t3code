//! Tells a pasted API key from other text. Only whole words with a documented prefix and length
//! count: a wrong guess gets in the way of an ordinary paste.

use std::sync::OnceLock;

use regex::Regex;

/// The alphabet of a key's random part, checked so that names and slugs do not match.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Random {
    Any,
    Letters,
    LettersAndDigits,
}

/// Name, whole shape with the documented prefix as group 1 and, where the rest is not all random,
/// the random part as group 2.
const SHAPES: [(&str, &str, Random); 18] = [
    ("OPENROUTER_API_KEY", "^(sk-or-v1-)[0-9a-f]{64}$", Random::Any),
    (
        "ANTHROPIC_API_KEY",
        "^(sk-ant-(?:api03|admin01)-)([A-Za-z0-9_-]{93})AA$",
        Random::LettersAndDigits,
    ),
    ("CLAUDE_CODE_OAUTH_TOKEN", "^(sk-ant-oat01-)[A-Za-z0-9_-]{80,120}$", Random::LettersAndDigits),
    (
        "OPENAI_API_KEY",
        "^(sk-(?:proj|svcacct|admin)-)(?:[A-Za-z0-9_-]{74}|[A-Za-z0-9_-]{58})T3BlbkFJ(?:[A-Za-z0-9_-]{74}|[A-Za-z0-9_-]{58})$",
        Random::LettersAndDigits,
    ),
    ("OPENAI_API_KEY", "^(sk-)[A-Za-z0-9]{20}T3BlbkFJ[A-Za-z0-9]{20}$", Random::LettersAndDigits),
    ("GITHUB_TOKEN", "^(gh[pousr]_)[A-Za-z0-9]{36}$", Random::LettersAndDigits),
    ("GITHUB_TOKEN", "^(github_pat_)[A-Za-z0-9]{22}_[A-Za-z0-9]{59}$", Random::LettersAndDigits),
    ("GOOGLE_API_KEY", "^(AIza)[0-9A-Za-z_-]{35}$", Random::LettersAndDigits),
    ("GROQ_API_KEY", "^(gsk_)[A-Za-z0-9]{52}$", Random::LettersAndDigits),
    ("XAI_API_KEY", "^(xai-)[A-Za-z0-9]{80}$", Random::LettersAndDigits),
    ("HF_TOKEN", "^(hf_)[A-Za-z]{34}$", Random::Letters),
    ("PERPLEXITY_API_KEY", "^(pplx-)[A-Za-z0-9]{48}$", Random::LettersAndDigits),
    ("REPLICATE_API_TOKEN", "^(r8_)[A-Za-z0-9]{37}$", Random::LettersAndDigits),
    (
        "STRIPE_SECRET_KEY",
        "^((?:sk|rk)_(?:live|test)_)[A-Za-z0-9]{24,247}$",
        Random::LettersAndDigits,
    ),
    ("NPM_TOKEN", "^(npm_)[A-Za-z0-9]{36}$", Random::LettersAndDigits),
    ("LINEAR_API_KEY", "^(lin_api_)[A-Za-z0-9]{40}$", Random::LettersAndDigits),
    ("SENDGRID_API_KEY", r"^(SG\.)[A-Za-z0-9_-]{22}\.[A-Za-z0-9_-]{43}$", Random::LettersAndDigits),
    (
        "SLACK_TOKEN",
        "^(xox[bp]-)[0-9]{6,}-[0-9]{6,}(?:-[0-9]{6,})?-[A-Za-z0-9]{24,64}$",
        Random::Any,
    ),
];

/// `NAME=value` as a shell or an env file has it.
const ASSIGNMENT: &str = r#"^(?:export[ \t]+)?([A-Za-z_][A-Za-z0-9_]{0,63})[ \t]*=[ \t]*(?:"([^\s"'#]+)"|'([^\s"'#]+)'|([^\s"'#]+))(?:[ \t]*#.*)?$"#;

/// Build tools give variables with these prefixes to every browser, so their values are public.
const PUBLIC: [&str; 9] = [
    "NEXT_PUBLIC_",
    "NUXT_PUBLIC_",
    "EXPO_PUBLIC_",
    "PUBLIC_",
    "VITE_",
    "REACT_APP_",
    "VUE_APP_",
    "GATSBY_",
    "STORYBOOK_",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// The name in front of it, or the usual one for its shape.
    pub name: String,
    pub value: String,
    /// The line it was on, to paste after all.
    pub line: String,
}

/// The keys of a paste, and the text without their lines. None when it has no key.
pub(crate) fn in_paste(text: &str) -> Option<(Vec<Found>, String)> {
    let mut found = Vec::new();
    let mut rest = String::new();
    for line in text.split_inclusive('\n') {
        match key(line) {
            Some(key) => found.push(key),
            None => rest.push_str(line),
        }
    }
    if rest.trim().is_empty() {
        rest.clear();
    }
    (!found.is_empty()).then_some((found, rest))
}

/// The key that is all there is on a line, maybe after its name.
pub(crate) fn key(line: &str) -> Option<Found> {
    static ASSIGNED: OnceLock<Regex> = OnceLock::new();
    let line = line.trim();
    // The shortest key is longer than 20, so most lines end here.
    if !(20..=512).contains(&line.len()) {
        return None;
    }
    let assigned = ASSIGNED.get_or_init(|| Regex::new(ASSIGNMENT).unwrap()).captures(line);
    let name = assigned.as_ref().map(|parts| parts[1].to_owned());
    if name.as_ref().is_some_and(|name| {
        let name = name.to_ascii_uppercase();
        PUBLIC.iter().any(|prefix| name.starts_with(prefix))
    }) {
        return None;
    }
    let value = assigned.and_then(|parts| Some((2..=4).find_map(|at| parts.get(at))?.as_str()));
    let value = value.unwrap_or(line);
    let usual = usual_name(value)?;
    let name = name.unwrap_or_else(|| usual.to_owned());
    Some(Found { name, value: value.to_owned(), line: line.to_owned() })
}

fn usual_name(value: &str) -> Option<&'static str> {
    static COMPILED: OnceLock<Vec<Regex>> = OnceLock::new();
    let compiled = COMPILED
        .get_or_init(|| SHAPES.iter().map(|(_, shape, _)| Regex::new(shape).unwrap()).collect());
    let (parts, (name, _, random)) = compiled
        .iter()
        .zip(&SHAPES)
        .find_map(|(shape, about)| Some((shape.captures(value)?, about)))?;
    let body = parts.get(2).map_or(&value[parts[1].len()..], |body| body.as_str());
    is_random(body, *random).then_some(*name)
}

/// Random text has both cases, with two capitals in a row somewhere. Names almost never do.
fn is_random(body: &str, of: Random) -> bool {
    let has = |test: fn(&u8) -> bool| body.as_bytes().iter().any(test);
    of == Random::Any
        || has(u8::is_ascii_lowercase)
            && body.as_bytes().windows(2).any(|pair| pair.iter().all(u8::is_ascii_uppercase))
            && (of == Random::Letters || has(u8::is_ascii_digit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_keys_out_of_a_paste_and_leaves_the_rest() {
        let github = format!("ghp_{}", "aB3dEF".repeat(6));
        let npm = format!("npm_{}", "xY7zAB".repeat(6));
        let env = format!("# local\r\nexport GH=\"{github}\" # mine\r\nPORT=3000\r\n{npm}");
        let (found, rest) = in_paste(&env).unwrap();
        assert_eq!(rest, "# local\r\nPORT=3000\r\n");
        let names: Vec<_> = found.iter().map(|it| (it.name.as_str(), it.value.as_str())).collect();
        assert_eq!(names, [("GH", github.as_str()), ("NPM_TOKEN", npm.as_str())]);
        assert_eq!(in_paste(&format!(" {github}\n")).unwrap().1, "");
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        let github = format!("ghp_{}", "aB3dEF".repeat(6));
        for text in [
            "a plain sentence that is long enough to look at",
            // Letters in one case, or only capitals that start words, are names.
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "npm_ReadTheManualBeforeYouAskAboutThis12",
            &format!("the token is {github}"),
            &format!("NEXT_PUBLIC_TOKEN={github}"),
        ] {
            assert_eq!(in_paste(text), None, "{text}");
        }
    }
}
