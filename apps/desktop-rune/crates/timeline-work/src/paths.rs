//! File paths as tool calls name them and as rows show them.

use serde_json::Value;

fn is_host_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with(['/', '~', '\\'])
        || bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `/home/me/atlas/src/a.ts` in the project `/home/me/atlas` as `atlas/src/a.ts`. A path outside
/// the project stays whole.
pub fn shown(path: &str, root: &str) -> String {
    let root = root.trim_end_matches(['/', '\\']);
    let name = root.rsplit(['/', '\\']).next().unwrap_or_default();
    if name.is_empty() {
        return path.to_owned();
    }
    match relative(path, root) {
        Some("") => name.to_owned(),
        Some(inside) if inside.starts_with(&format!("{name}/")) && inside == path => {
            inside.to_owned()
        }
        Some(inside) => format!("{name}/{inside}"),
        None => path.to_owned(),
    }
}

/// A path from the project's folder, or None when it lies elsewhere.
pub fn relative<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(['/', '\\']);
    if !is_host_path(path) {
        return Some(path.trim_start_matches("./"));
    }
    let rest = path.strip_prefix(root).filter(|_| !root.is_empty())?;
    if rest.is_empty() { Some(rest) } else { rest.strip_prefix(['/', '\\']) }
}

pub fn split_name(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |slash| slash + 1))
}

/// The files a tool call names, wherever its input keeps them.
pub fn in_tool_input(input: &Value) -> Vec<String> {
    const LIMIT: usize = 8;
    const PATHS: [&str; 8] = [
        "path",
        "filePath",
        "file_path",
        "relativePath",
        "filename",
        "fileName",
        "newPath",
        "oldPath",
    ];
    const NESTED: [&str; 7] =
        ["locations", "item", "input", "result", "rawInput", "data", "changes"];

    fn collect(value: &Value, depth: u8, found: &mut Vec<String>) {
        if depth > 4 || found.len() >= LIMIT {
            return;
        }
        if let Value::Array(values) = value {
            return values.iter().for_each(|value| collect(value, depth + 1, found));
        }
        for path in PATHS.iter().filter_map(|key| value.get(key)?.as_str()) {
            let path = path.trim();
            if !path.is_empty() && found.len() < LIMIT && !found.iter().any(|known| known == path) {
                found.push(path.to_owned());
            }
        }
        for nested in NESTED.iter().filter_map(|key| value.get(key)) {
            collect(nested, depth + 1, found);
        }
    }

    let mut found = Vec::new();
    collect(input, 0, &mut found);
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn paths_are_shown_from_the_project_folder() {
        let root = "/home/me/atlas/";
        assert_eq!(shown("/home/me/atlas/src/a.ts", root), "atlas/src/a.ts");
        assert_eq!(shown("./src/a.ts", root), "atlas/src/a.ts");
        assert_eq!(shown("atlas/src/a.ts", root), "atlas/src/a.ts");
        assert_eq!(shown("/home/me/atlas-two/a.ts", root), "/home/me/atlas-two/a.ts");
        assert_eq!(shown("/etc/hosts", root), "/etc/hosts");
        assert_eq!(shown("src/a.ts", ""), "src/a.ts");
    }

    #[test]
    fn nested_inputs_name_their_files_once() {
        let input =
            json!({ "file_path": "a.ts", "changes": [{ "path": "b.ts" }, { "path": "a.ts" }] });
        assert_eq!(in_tool_input(&input), ["a.ts", "b.ts"]);
    }
}
