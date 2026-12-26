//! What a message says and who sent it, worked out from the stored text. No drawing here.

use std::ops::Range;

use serde_json::Value;
use t3_store::{Actor, Attachment, Id, Status, UserMessage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    Person,
    Guest,
    /// T3 Code itself, on the person's behalf.
    App,
    Agent,
    Automation,
}

pub struct Presentation {
    pub text: String,
    pub sender: Sender,
    pub guest: Option<String>,
}

/// Sent with attachments that came without words, because the agent needs some to start.
const ATTACHMENTS_ONLY: &str = "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";

pub fn presentation(message: &UserMessage) -> Presentation {
    let shown = |text: &str, sender| Presentation { text: text.to_owned(), sender, guest: None };
    let guest = message.context.as_ref().and_then(|context| context.get("guest"));
    if let Some((name, text)) =
        guest.and_then(|guest| Some((guest.get("name")?.as_str()?, guest.get("text")?.as_str()?)))
    {
        return Presentation { guest: Some(name.to_owned()), ..shown(text, Sender::Guest) };
    }
    if message.scheduled_task_id.is_some() {
        return shown(&message.text, Sender::Automation);
    }
    let by_agent = message.created_by == Actor::Agent;
    if let Some(rest) = after_automation_prefix(&message.text)
        && (by_agent || message.message_id.starts_with("scheduled-task-message:"))
    {
        return shown(rest, Sender::Automation);
    }
    let words = message.text.trim();
    let words = words.strip_prefix("Ultrathink:").map_or(words, str::trim_start);
    let text = if words == ATTACHMENTS_ONLY { "" } else { &message.text };
    let sender = match (by_agent, &*message.creation_source) {
        (false, _) => Sender::Person,
        (true, "server") => Sender::App,
        (true, _) => Sender::Agent,
    };
    shown(text, sender)
}

/// Older servers named the automation in the message itself.
fn after_automation_prefix(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("[Triggered by schedule task: ")?;
    let (line, rest) = rest.split_once('\n')?;
    let line = line.strip_suffix('\r').unwrap_or(line);
    let blank = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n'));
    line.ends_with(']').then_some(blank)?
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Unread,
    Cancelled,
    Failed,
    Delivered,
}

pub fn is_steer(message: &UserMessage) -> bool {
    matches!(&*message.input_intent, "steer" | "promoted_queued_to_steer")
}

/// What to say about how a message arrived. `continues` when the message before it was a steer too.
pub fn delivery(steer: bool, status: Status, continues: bool) -> Option<Delivery> {
    match status {
        Status::Failed => Some(Delivery::Failed),
        _ if !steer => None,
        Status::Cancelled => Some(Delivery::Cancelled),
        _ if continues => None,
        Status::Pending => Some(Delivery::Unread),
        _ => Some(Delivery::Delivered),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Video,
    Audio,
    Other,
}

pub fn extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((_, end)) if (1..=8).contains(&end.len()) => end,
        _ => "",
    }
}

pub fn file_kind(name: &str, mime: &str) -> FileKind {
    let mime = mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    match mime.split('/').next().unwrap_or_default() {
        "image" => return FileKind::Image,
        "video" => return FileKind::Video,
        "audio" => return FileKind::Audio,
        _ => {}
    }
    if !matches!(&*mime, "" | "application/octet-stream" | "binary/octet-stream") {
        return FileKind::Other;
    }
    match &*extension(name).to_ascii_lowercase() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" | "ico" | "heic" => {
            FileKind::Image
        }
        "mp4" | "webm" | "mov" | "m4v" | "mkv" | "ogv" => FileKind::Video,
        "mp3" | "wav" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "flac" => FileKind::Audio,
        _ => FileKind::Other,
    }
}

/// Seconds of a voice recording, which its name (phones) or size (16 kHz mono WAV) tells.
pub fn voice_seconds(file: &Attachment) -> Option<f64> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let stem = file.name.strip_prefix("recording-");
    if let Some(stem) = stem.and_then(|stem| stem.strip_suffix("ms.m4a")) {
        let (started, length) = stem.split_once('-')?;
        let named = started.len() == 13 && digits(started) && digits(length);
        return named.then(|| length.parse::<f64>().ok()).flatten().map(|ms| ms / 1000.0);
    }
    let recorded = stem
        .and_then(|stem| stem.strip_suffix(".wav"))
        .is_some_and(|started| started.len() == 13 && digits(started));
    let dictated = file
        .name
        .strip_prefix("Voice")
        .and_then(|rest| rest.strip_suffix(".wav"))
        .is_some_and(|rest| rest.is_empty() || rest.strip_prefix(' ').is_some_and(digits));
    (recorded || dictated).then(|| file.size_bytes.saturating_sub(44) as f64 / 32_000.0)
}

/// A mention of a context record inside a message: `[label](t3-context://v1/kind/id)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub range: Range<usize>,
    pub label: String,
    pub kind: String,
    pub id: String,
}

pub const CONTEXT_SCHEME: &str = "t3-context://v1/";

pub fn references(text: &str) -> Vec<Reference> {
    let mut found: Vec<Reference> = Vec::new();
    let mut fences = None;
    for (at, _) in text.match_indices("](t3-context://v1/") {
        let floor = found.last().map_or(0, |last| last.range.end);
        let Some(open) = text[floor..at].rfind('[').map(|open| floor + open) else { continue };
        let label = &text[open + 1..at];
        let target = &text[at + 2 + CONTEXT_SCHEME.len()..];
        let Some(end) = target.find(')') else { continue };
        let Some((kind, id)) = target[..end].split_once('/') else { continue };
        let named = kind.starts_with(|c: char| c.is_ascii_lowercase())
            && kind.len() <= 40
            && kind.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        let numbered = (1..=128).contains(&id.len())
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if label.contains([']', '\n']) || label.chars().count() > 512 || !named || !numbered {
            continue;
        }
        let fences = fences.get_or_insert_with(|| fenced(text));
        if fences.iter().any(|fence| fence.contains(&open)) {
            continue;
        }
        let start = if text[..open].ends_with('!') { open - 1 } else { open };
        found.push(Reference {
            range: start..at + 2 + CONTEXT_SCHEME.len() + end + 1,
            label: clean_label(label, kind),
            kind: kind.to_owned(),
            id: id.to_owned(),
        });
    }
    found
}

fn clean_label(label: &str, kind: &str) -> String {
    let spaced = label.replace(['[', ']', '\\', '\r', '\n'], " ");
    let words = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(200).collect();
    if short.is_empty() { kind.to_owned() } else { short }
}

/// Code blocks that are closed. An open one is still being written, so its links count.
pub fn fenced(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut open: Option<(usize, char, usize)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_start_matches(' ');
        if line.len() - body.len() > 3 {
            continue;
        }
        let Some(mark) = body.chars().next().filter(|c| matches!(c, '`' | '~')) else { continue };
        let rest = body.trim_start_matches(mark);
        let length = body.len() - rest.len();
        match open {
            None if length >= 3 => open = Some((start, mark, length)),
            Some((from, opened, least))
                if mark == opened && length >= least && rest.trim().is_empty() =>
            {
                found.push(from..at);
                open = None;
            }
            _ => {}
        }
    }
    found
}

/// `text` with every reference swapped for what `with` returns.
pub fn replace_references(text: &str, mut with: impl FnMut(&Reference) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for reference in references(text) {
        out.push_str(&text[from..reference.range.start]);
        out.push_str(&with(&reference));
        from = reference.range.end;
    }
    out.push_str(&text[from..]);
    out
}

/// `text` without the references `drop` picks, nor the double space each would leave.
pub fn without_references(text: &str, drop: impl Fn(&Reference) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for reference in references(text).into_iter().filter(|reference| drop(reference)) {
        out.push_str(&text[from..reference.range.start]);
        from = reference.range.end;
        if text[from..].starts_with(' ') && (out.is_empty() || out.ends_with(' ')) {
            from += 1;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// The record a reference points at.
pub fn record<'a>(context: Option<&'a Value>, id: &str) -> Option<&'a Value> {
    let records = context?.get("records")?.as_array()?;
    records.iter().find(|record| field(record, "contextId") == Some(id))
}

pub fn field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name)?.as_str()
}

/// The first line with words in it, without the marks that only matter when it is formatted.
pub fn summary(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
    line.replace("**", "").replace('`', "")
}

/// A web address that opens T3 Code with this prompt filled in. None when there is nothing to
/// fill in, or too much for an address.
pub fn prompt_link(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.encode_utf16().count() > 8_000 {
        return None;
    }
    let mut link = String::from("https://app.t3.codes/new?prompt=");
    for byte in text.bytes() {
        match byte {
            b' ' => link.push('+'),
            b'*' | b'-' | b'.' | b'_' => link.push(byte as char),
            _ if byte.is_ascii_alphanumeric() => link.push(byte as char),
            _ => link.push_str(&format!("%{byte:02X}")),
        }
    }
    Some(link)
}

/// `[text, line]` of a link into the workspace such as `src/app.ts:12`. None for web addresses.
pub fn file_link(target: &str) -> Option<(String, Option<u32>)> {
    if target.contains("://") && !target.starts_with("file://") || target.starts_with("mailto:") {
        return None;
    }
    let path = target.strip_prefix("file://").unwrap_or(target);
    let (path, hash) = path.split_once('#').unwrap_or((path, ""));
    let mut parts = path.rsplitn(3, ':').collect::<Vec<_>>();
    parts.reverse();
    let numbers = parts.iter().rev().take_while(|part| part.parse::<u32>().is_ok()).count();
    let numbers = numbers.min(parts.len() - 1);
    let line = parts.get(parts.len() - numbers).and_then(|line| line.parse().ok());
    let line = line.or_else(|| hash.trim_start_matches('L').split('-').next()?.parse().ok());
    let path = parts[..parts.len() - numbers].join(":");
    (!path.is_empty()).then_some((path, line))
}

/// Where a conversation can go back to: how many of the person's turns stay.
///
/// `turns` holds each of their messages' run in order, and `rewindable` the runs' positions that
/// have a checkpoint. A message can be edited when the run before it has one.
pub fn rewind_target(
    turns: &[Id],
    run: &Id,
    starts_here: bool,
    rewindable: impl Fn(&Id) -> Option<i64>,
) -> Option<i64> {
    let at = turns.iter().position(|turn| turn == run)?;
    match at.checked_sub(1) {
        Some(before) => rewindable(&turns[before]),
        None => starts_here.then_some(0),
    }
}
