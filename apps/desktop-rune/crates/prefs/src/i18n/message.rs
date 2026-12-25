//! Messages: the English source as code writes it, and the same tree as a catalog stores it.
//!
//! Source text is `"Delete {name}?"`, `"{count, plural, one {{count} file} other {{count} files}}"`
//! and `"{kind, select, mr {MR} other {PR}}"`. `{{` and `}}` outside a branch are literal braces.

use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(String),
    Var(String),
    Branch { var: String, plural: bool, forms: Vec<(String, Tree)> },
}

pub type Tree = Vec<Node>;

fn push(tree: &mut Tree, node: Node) {
    match (tree.last_mut(), node) {
        (_, Node::Text(text)) if text.is_empty() => {}
        (Some(Node::Text(before)), Node::Text(text)) => before.push_str(&text),
        (_, node) => tree.push(node),
    }
}

/// `None` where the braces do not add up.
pub fn parse(source: &str) -> Option<Tree> {
    let (tree, rest) = parse_until(source, false)?;
    rest.is_empty().then_some(tree)
}

/// Reads to the end, or inside a branch to its closing brace, which is left in the rest.
fn parse_until(mut rest: &str, nested: bool) -> Option<(Tree, &str)> {
    let mut tree = Tree::new();
    loop {
        let Some(at) = rest.find(['{', '}']) else {
            push(&mut tree, Node::Text(rest.into()));
            return (!nested).then_some((tree, ""));
        };
        push(&mut tree, Node::Text(rest[..at].into()));
        rest = &rest[at..];
        if !nested && (rest.starts_with("{{") || rest.starts_with("}}")) {
            push(&mut tree, Node::Text(rest[..1].into()));
            rest = &rest[2..];
        } else if rest.starts_with('}') {
            return nested.then_some((tree, rest));
        } else {
            let (node, after) = placeholder(&rest[1..])?;
            push(&mut tree, node);
            rest = after;
        }
    }
}

/// What follows an opening brace, through its closing one.
fn placeholder(text: &str) -> Option<(Node, &str)> {
    let end = text.find([',', '}'])?;
    let var = text[..end].trim().to_owned();
    let rest = &text[end + 1..];
    if text.as_bytes()[end] == b'}' {
        return (!var.is_empty()).then_some((Node::Var(var), rest));
    }
    let (kind, mut rest) = rest.split_once(',')?;
    let plural = match kind.trim() {
        "plural" => true,
        "select" => false,
        _ => return None,
    };
    let mut forms = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(rest) = rest.strip_prefix('}') {
            return Some((Node::Branch { var, plural, forms }, rest));
        }
        let (name, branch) = rest.split_once('{')?;
        let (tree, after) = parse_until(branch, true)?;
        forms.push((name.trim().to_owned(), tree));
        rest = &after[1..];
    }
}

/// A translation, in either form the catalogs use. Elements around words are dropped, so rich
/// text reads as plain text; their variables are named by number.
pub fn from_catalog(value: &Value) -> Tree {
    let mut tree = Tree::new();
    match value {
        Value::Array(parts) => parts.iter().for_each(|part| match part {
            Value::Array(slot) => {
                let var = slot.first().and_then(Value::as_str).unwrap_or_default().to_owned();
                push(
                    &mut tree,
                    match (slot.get(1), slot.get(2)) {
                        (Some(kind), Some(forms)) => branch(var, kind == "plural", forms),
                        _ => Node::Var(var),
                    },
                );
            }
            part => from_catalog(part).into_iter().for_each(|node| push(&mut tree, node)),
        }),
        Value::Object(element) => {
            let id = element.get("i").map(Value::to_string).unwrap_or_default();
            if element.contains_key("v") {
                push(&mut tree, Node::Var(id));
            } else if let Some(forms) = element.get("d").and_then(|data| data.get("b")) {
                push(&mut tree, branch(id, element["d"]["t"] == "p", forms));
            } else if let Some(child) = element.get("c") {
                tree = from_catalog(child);
            }
        }
        Value::String(text) => push(&mut tree, Node::Text(text.clone())),
        _ => {}
    }
    tree
}

fn branch(var: String, plural: bool, forms: &Value) -> Node {
    let forms = forms.as_object().into_iter().flatten();
    Node::Branch { var, plural, forms: forms.map(|(k, v)| (k.clone(), from_catalog(v))).collect() }
}

/// The catalog's name for a message with an optional context.
pub fn key(tree: &Tree, context: Option<&str>) -> String {
    let context = context.map(|text| format!("\"context\":{},", quote(text))).unwrap_or_default();
    hash(&format!("{{{context}\"dataFormat\":\"MESSAGE_TREE\",\"source\":{}}}", json(tree)))
}

/// The name of plain text the web app writes as an element.
pub fn element_key(text: &str) -> String {
    hash(&format!("{{\"dataFormat\":\"JSX\",\"source\":{}}}", quote(text)))
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

fn quote(text: &str) -> String {
    Value::from(text).to_string()
}

/// Written by hand because the hash needs sorted keys, whatever serde_json's features say.
fn json(tree: &Tree) -> String {
    let part = |node: &Node| match node {
        Node::Text(text) => quote(text),
        Node::Var(name) => format!("[{}]", quote(name)),
        Node::Branch { var, plural, forms } => {
            let mut forms: Vec<_> = forms.iter().collect();
            forms.sort_by(|a, b| a.0.cmp(&b.0));
            let forms = forms.iter().map(|(name, tree)| format!("{}:{}", quote(name), json(tree)));
            let kind = if *plural { "plural" } else { "select" };
            format!("[{},\"{kind}\",{{{}}}]", quote(var), forms.collect::<Vec<_>>().join(","))
        }
    };
    match tree.as_slice() {
        [] => "\"\"".into(),
        [Node::Text(text)] => quote(text),
        parts => format!("[{}]", parts.iter().map(part).collect::<Vec<_>>().join(",")),
    }
}

/// The message with its variables numbered as they come, so the same words match whatever the
/// variables are called and whatever elements surround them. Returns the names in that order.
pub fn shape(tree: &Tree) -> (String, Vec<&str>) {
    fn walk<'a>(tree: &'a Tree, out: &mut String, names: &mut Vec<&'a str>) {
        for node in tree {
            match node {
                Node::Text(text) => out.push_str(text),
                Node::Var(name) => {
                    out.push('\u{1}');
                    names.push(name);
                }
                Node::Branch { var, plural, forms } => {
                    out.push(if *plural { '\u{2}' } else { '\u{3}' });
                    names.push(var);
                    let mut forms: Vec<_> = forms.iter().collect();
                    forms.sort_by(|a, b| a.0.cmp(&b.0));
                    for (name, tree) in forms {
                        out.push_str(name);
                        out.push('\u{4}');
                        walk(tree, out, names);
                        out.push('\u{5}');
                    }
                }
            }
        }
    }
    let (mut out, mut names) = (String::new(), Vec::new());
    walk(tree, &mut out, &mut names);
    (out, names)
}

pub fn rename(tree: &mut Tree, from: &[String], to: &[&str]) {
    let renamed = |name: &mut String| {
        if let Some(new) = from.iter().position(|old| old == name).and_then(|at| to.get(at)) {
            *name = (*new).to_owned();
        }
    };
    for node in tree {
        match node {
            Node::Text(_) => {}
            Node::Var(name) => renamed(name),
            Node::Branch { var, forms, .. } => {
                renamed(var);
                forms.iter_mut().for_each(|(_, tree)| rename(tree, from, to));
            }
        }
    }
}
