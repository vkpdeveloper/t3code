//! One JSON settings file, written on its own thread. The file is read again before each write and
//! only the changed paths are replaced, so fields this app does not know, and changes another app
//! made meanwhile, survive.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rune::{AppHandle, Tx};
use serde_json::{Map, Value};
use t3_core::App;

use crate::SaveFailed;

/// A value at a path of object keys, or `None` to remove it.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub path: Vec<String>,
    pub value: Option<Value>,
}

/// What turns `before` into `after`. Objects are compared key by key, anything else whole.
pub fn diff(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<Change> {
    fn walk(
        path: &[String],
        before: &Map<String, Value>,
        after: &Map<String, Value>,
        out: &mut Vec<Change>,
    ) {
        let at = |key: &String| [path, std::slice::from_ref(key)].concat();
        for key in before.keys().filter(|key| !after.contains_key(*key)) {
            out.push(Change { path: at(key), value: None });
        }
        for (key, new) in after {
            match (before.get(key), new) {
                (Some(old), new) if old == new => {}
                (Some(Value::Object(old)), Value::Object(new)) => walk(&at(key), old, new, out),
                _ => out.push(Change { path: at(key), value: Some(new.clone()) }),
            }
        }
    }
    let mut out = Vec::new();
    walk(&[], before, after, &mut out);
    out
}

fn apply(doc: &mut Map<String, Value>, path: &[String], value: Option<Value>) {
    match (path, value) {
        ([], _) => {}
        ([key], Some(value)) => drop(doc.insert(key.clone(), value)),
        ([key], None) => drop(doc.remove(key)),
        ([key, rest @ ..], value) => {
            let child = doc.entry(key.clone()).or_insert_with(|| Value::Object(Map::new()));
            if !child.is_object() {
                *child = Value::Object(Map::new());
            }
            if let Value::Object(child) = child {
                apply(child, rest, value);
            }
        }
    }
}

enum Job {
    Save(Vec<Change>),
    Flush(SyncSender<()>),
}

pub struct JsonFile {
    jobs: Option<Sender<Job>>,
    writer: Option<JoinHandle<()>>,
}

impl JsonFile {
    /// Reads `path` now and keeps a thread for writing it. `quiet` is how long changes settle
    /// first. Where the document has an object under `section`, the settings are that object.
    pub fn open(
        path: PathBuf,
        section: Option<&'static str>,
        quiet: Duration,
        handle: Option<AppHandle<App>>,
    ) -> (Map<String, Value>, Self) {
        let report = move |message: String| match &handle {
            Some(handle) => handle.update(move |app: &mut App, tx: &mut Tx| {
                app.emit(tx, SaveFailed { message });
            }),
            None => eprintln!("{message}"),
        };
        let mut doc = read(&path).unwrap_or_else(|why| {
            report(format!("Could not read {}: {why}", path.display()));
            Map::new()
        });
        let (jobs, inbox) = channel();
        let writer = std::thread::Builder::new()
            .name("t3-prefs-file".into())
            .spawn(move || write_jobs(&inbox, &path, section, quiet, &report))
            .ok();
        (std::mem::take(settings_in(&mut doc, section)), Self { jobs: Some(jobs), writer })
    }

    pub fn save(&self, changes: Vec<Change>) {
        if let (Some(jobs), false) = (&self.jobs, changes.is_empty()) {
            let _ = jobs.send(Job::Save(changes));
        }
    }

    pub fn flush(&self) {
        let (done, wait) = sync_channel(1);
        if self.jobs.as_ref().is_some_and(|jobs| jobs.send(Job::Flush(done)).is_ok()) {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

impl Drop for JsonFile {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn write_jobs(
    inbox: &Receiver<Job>,
    path: &Path,
    section: Option<&str>,
    quiet: Duration,
    report: &dyn Fn(String),
) {
    // Changes stay here until a write succeeds, so the next one carries them.
    let mut pending: Vec<Change> = Vec::new();
    while let Ok(first) = inbox.recv() {
        let mut waiting = Vec::new();
        let write_at = Instant::now() + quiet;
        let mut next = Some(first);
        while let Some(job) = next {
            match job {
                Job::Save(changes) => {
                    for change in changes {
                        pending.retain(|old| old.path != change.path);
                        pending.push(change);
                    }
                }
                Job::Flush(done) => {
                    waiting.push(done);
                    break;
                }
            }
            next = inbox.recv_timeout(write_at.saturating_duration_since(Instant::now())).ok();
        }
        if !pending.is_empty() {
            match write_changes(path, section, &pending) {
                Ok(()) => pending.clear(),
                Err(why) => report(format!("Could not save {}: {why}", path.display())),
            }
        }
        for done in waiting {
            let _ = done.send(());
        }
    }
}

/// A missing file is empty, and so is one that lost power mid-save, which can leave only zero bytes.
/// An unreadable one is an error, so defaults never replace it.
fn read(path: &Path) -> io::Result<Map<String, Value>> {
    match fs::read(path) {
        Ok(bytes) if bytes.iter().all(|byte| *byte == 0 || byte.is_ascii_whitespace()) => {
            Ok(Map::new())
        }
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(why) => Err(why),
    }
}

fn settings_in<'a>(
    doc: &'a mut Map<String, Value>,
    section: Option<&str>,
) -> &'a mut Map<String, Value> {
    match section {
        Some(key) if doc.get(key).is_some_and(Value::is_object) => {
            doc.get_mut(key).and_then(Value::as_object_mut).expect("checked above")
        }
        _ => doc,
    }
}

fn write_changes(path: &Path, section: Option<&str>, changes: &[Change]) -> io::Result<()> {
    let mut doc = read(path)?;
    let settings = settings_in(&mut doc, section);
    for change in changes {
        apply(settings, &change.path, change.value.clone());
    }
    let mut bytes = serde_json::to_vec_pretty(&doc)?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Renaming over a symlink would replace the link, so write beside what it points to.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let temp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&temp)?;
        if let Ok(existing) = fs::metadata(&target) {
            file.set_permissions(existing.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, &target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_diff_applied_to_the_old_value_gives_the_new_one() {
        let before = map(json!({"a": 1, "gone": true, "n": {"x": [1], "y": 2}}));
        let after = map(json!({"a": 1, "new": null, "n": {"x": [1, 2], "z": {}}}));
        let changes = diff(&before, &after);
        assert!(changes.iter().all(|change| change.path != ["a"]));
        let mut doc = before;
        for change in changes {
            apply(&mut doc, &change.path, change.value);
        }
        assert_eq!(doc, after);
    }

    #[test]
    fn a_file_emptied_by_a_power_cut_takes_new_settings() {
        let path = std::env::temp_dir().join(format!("t3-prefs-zeros-{}.json", std::process::id()));
        let change = Change { path: vec!["theme".into()], value: Some(json!("dark")) };
        fs::write(&path, [0; 64]).unwrap();
        write_changes(&path, None, std::slice::from_ref(&change)).unwrap();
        assert_eq!(read(&path).unwrap(), map(json!({"theme": "dark"})));

        fs::write(&path, "{ \"theme\": ").unwrap();
        assert!(write_changes(&path, None, &[change]).is_err(), "a damaged file is left alone");
        fs::remove_file(&path).unwrap();
    }
}
