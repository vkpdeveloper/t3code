//! Shell commands as a row shows them: without the shell that ran them, or as a program's name.

/// The command inside `bash -lc "..."`, `cmd.exe /c "..."` and the like, with control characters
/// made visible so they cannot rearrange the row.
pub fn display(command: &str) -> String {
    visible_controls(unwrapped(command.trim()).as_ref())
}

pub fn visible_controls(text: &str) -> String {
    let show = |c: char| match c {
        '\n' | '\t' => c,
        '\u{7f}' => '\u{2421}',
        '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or(c),
        // Marks that turn the reading direction around.
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        _ => c,
    };
    text.chars().map(show).collect()
}

fn unwrapped(command: &str) -> std::borrow::Cow<'_, str> {
    let Some((program, rest)) = first_word(command) else { return command.into() };
    let shell = base_name(&program).to_ascii_lowercase();
    let shell = shell.trim_end_matches(".exe");
    let mut rest = rest;
    match shell {
        "sh" | "bash" | "zsh" | "dash" | "fish" => {
            while let Some((word, after)) = first_word(rest) {
                rest = after;
                let Some(flags) = word.strip_prefix('-') else { return command.into() };
                if !flags.starts_with('-') && flags.contains('c') {
                    return whole_word(rest).unwrap_or_else(|| command.to_owned()).into();
                }
                if flags.ends_with('o') {
                    let Some((_, after)) = first_word(rest) else { return command.into() };
                    rest = after;
                }
            }
            command.into()
        }
        "cmd" => {
            while let Some((word, after)) = first_word(rest) {
                rest = after;
                if word.eq_ignore_ascii_case("/c") {
                    return whole_word(rest).unwrap_or_else(|| rest.trim().to_owned()).into();
                }
                if !word.starts_with('/') {
                    break;
                }
            }
            command.into()
        }
        "powershell" | "pwsh" => {
            while let Some((word, after)) = first_word(rest) {
                rest = after;
                if word.eq_ignore_ascii_case("-command") || word.eq_ignore_ascii_case("-c") {
                    return whole_word(rest).unwrap_or_else(|| rest.trim().to_owned()).into();
                }
                if !word.starts_with('-') && !word.eq_ignore_ascii_case("bypass") {
                    break;
                }
            }
            command.into()
        }
        _ => command.into(),
    }
}

/// The text as one quoted word, or None when more follows it.
fn whole_word(text: &str) -> Option<String> {
    let (word, rest) = first_word(text)?;
    rest.trim().is_empty().then_some(word)
}

fn base_name(program: &str) -> &str {
    program.rsplit(['/', '\\']).next().unwrap_or(program)
}

/// Takes the next shell word off the front, with its quotes and escapes resolved.
fn first_word(text: &str) -> Option<(String, &str)> {
    let text = text.trim_start();
    if text.is_empty() {
        return None;
    }
    let (mut word, mut quote) = (String::new(), None);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => return Some((word, &text[at..])),
            (None, '\'' | '"') => quote = Some(c),
            (Some(open), c) if c == open => quote = None,
            (Some('"'), '\\') => match chars.peek() {
                Some(&(_, next)) if "\"\\$`".contains(next) => {
                    word.push(next);
                    chars.next();
                }
                _ => word.push('\\'),
            },
            // A Windows path keeps its separators.
            (None, '\\') => match chars.peek() {
                Some(&(_, next)) if !next.is_alphanumeric() => {
                    word.push(next);
                    chars.next();
                }
                _ => word.push('\\'),
            },
            _ => word.push(c),
        }
    }
    quote.is_none().then_some((word, ""))
}

/// The program a command is about: `vp` in `cd web && CI=1 sudo vp test`. None when it is not
/// plain, as in a loop or a condition.
pub fn program(command: &str) -> Option<String> {
    let command = unwrapped(command.trim());
    steps(&command).into_iter().find_map(|step| match step_program(&step) {
        Step::Skip => None,
        Step::Program(name) => Some(Some(name)),
        Step::Unclear => Some(None),
    })?
}

enum Step {
    Skip,
    Program(String),
    Unclear,
}

/// Splits at `&&`, `||`, `;`, `|` and line ends that are not inside quotes.
fn steps(command: &str) -> Vec<String> {
    let (mut steps, mut step, mut quote) = (Vec::new(), String::new(), None);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '\'' | '"') => quote = Some(c),
            (_, '\\') => {
                step.push(c);
                if let Some(next) = chars.next() {
                    step.push(next);
                }
                continue;
            }
            (None, '#') if step.trim().is_empty() => {
                while chars.next_if(|next| *next != '\n').is_some() {}
                continue;
            }
            // `2>&1` is a redirection, not the end of a step.
            (None, '&') if step.ends_with('>') => {}
            (None, '&' | '|' | ';' | '\n') => {
                steps.push(std::mem::take(&mut step));
                continue;
            }
            _ => {}
        }
        step.push(c);
    }
    steps.push(step);
    steps.retain(|step| !step.trim().is_empty());
    steps
}

fn step_program(step: &str) -> Step {
    const SETUP: [&str; 9] =
        ["cd", "source", ".", "export", "set", "unset", "pushd", "popd", "shopt"];
    const RUNNERS: [&str; 8] = ["sudo", "env", "nohup", "time", "timeout", "nice", "exec", "doas"];
    const FLAGS_WITH_VALUE: [&str; 8] = ["-u", "-g", "-n", "-f", "-o", "-k", "-s", "-C"];
    const CONTROL: [&str; 12] =
        ["if", "then", "else", "for", "while", "until", "case", "do", "{", "(", "test", "["];
    let mut rest = step;
    let mut runner = false;
    while let Some((word, after)) = first_word(rest) {
        rest = after;
        let assigns = word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if assigns {
            continue;
        }
        if runner && word.starts_with('-') {
            if FLAGS_WITH_VALUE.contains(&word.as_str()) {
                rest = first_word(rest).map_or("", |(_, after)| after);
            }
            continue;
        }
        // `timeout 10s vp`
        if runner && word.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let name = base_name(&word).trim_end_matches(".exe");
        if SETUP.contains(&name) || (name == "command" && rest.trim_start().starts_with("-v")) {
            return Step::Skip;
        }
        if RUNNERS.contains(&name) || name == "command" {
            runner = true;
            continue;
        }
        if CONTROL.contains(&name) || name.starts_with(['(', '{', '$', '`', '<', '>', '!']) {
            return Step::Unclear;
        }
        return if name.is_empty() { Step::Unclear } else { Step::Program(name.to_owned()) };
    }
    Step::Skip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_around_a_command_is_dropped() {
        for (command, shown) in [
            (r#"/bin/bash -lc "git status""#, "git status"),
            (r#"bash -eo pipefail -c "printf ok""#, "printf ok"),
            (r#"cmd.exe /c "npm test""#, "npm test"),
            (r#"zsh -lc 'echo "a b"'"#, r#"echo "a b""#),
            (r#"bash -lc "echo \"hi\"""#, r#"echo "hi""#),
            ("bash script.sh", "bash script.sh"),
            ("printf '\x1b[31m'", "printf '\u{241b}[31m'"),
        ] {
            assert_eq!(display(command), shown, "{command}");
        }
    }

    #[test]
    fn a_command_is_named_after_its_program() {
        for (command, name) in [
            (r#"bash -euo pipefail -c "ls -la""#, Some("ls")),
            ("zsh -lc 'CI=1 env -u DEBUG sudo -u root vp test run'", Some("vp")),
            ("cd packages/x && vp test run", Some("vp")),
            ("# comment\ngit status", Some("git")),
            ("source ~/.nvm/nvm.sh && nvm use", Some("nvm")),
            ("timeout 10s python3 script.py", Some("python3")),
            ("command -v pnpm >/dev/null && pnpm install", Some("pnpm")),
            ("/usr/bin/time -f '%e' node a.js", Some("node")),
            ("./scripts/build.sh 2>&1 | tail", Some("build.sh")),
            ("command -v git", None),
            ("if test -f a; then echo b; fi", None),
            ("for f in *; do echo $f; done", None),
        ] {
            assert_eq!(program(command).as_deref(), name, "{command}");
        }
    }
}
