//! The environments the user added, and their access tokens. The list is a plain file; tokens go
//! to the system's credential store. This app cannot read the Electron app's list, which only
//! Electron can decrypt, so it keeps its own beside it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use rune::credentials::Credentials;
use serde::{Deserialize, Serialize};

use crate::paths::{Home, write_private};
use crate::ssh::SshTarget;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub environment_id: String,
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(flatten)]
    pub route: Route,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Route {
    #[serde(rename_all = "camelCase")]
    Bearer {
        http_base: String,
    },
    Ssh {
        target: SshTarget,
    },
}

fn yes() -> bool {
    true
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    version: u32,
    environments: Vec<Saved>,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    path: PathBuf,
    pub environments: Vec<Saved>,
}

impl Catalog {
    pub fn load(home: &Home) -> Self {
        let path = home.state.join("rune-environments.json");
        let environments = match std::fs::read(&path) {
            Ok(text) => match serde_json::from_slice::<File>(&text) {
                Ok(file) => file.environments,
                Err(error) => {
                    // Keep what the next save would otherwise replace.
                    let _ = std::fs::rename(&path, path.with_extension("json.unreadable"));
                    eprintln!("could not read {}: {error}", path.display());
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self { path, environments }
    }

    pub fn put(&mut self, saved: Saved) {
        match self.environments.iter_mut().find(|e| e.environment_id == saved.environment_id) {
            Some(existing) => *existing = saved,
            None => self.environments.push(saved),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let file = File { version: 1, environments: self.environments.clone() };
        write_private(&self.path, &serde_json::to_vec_pretty(&file)?)
    }
}

/// Access tokens by environment id. Every call can block, so none runs on the UI thread.
#[derive(Clone)]
pub struct Secrets(Arc<Store>);

enum Store {
    System(Credentials),
    /// Debug builds stay out of the developer's keyring.
    File {
        path: PathBuf,
        lock: Mutex<()>,
    },
}

const SERVICE: &str = "T3 Code environments";

impl Secrets {
    pub fn new(home: &Home) -> Self {
        Self(Arc::new(if cfg!(debug_assertions) {
            Store::File { path: home.state.join("rune-tokens.json"), lock: Mutex::new(()) }
        } else {
            Store::System(Credentials::system())
        }))
    }

    pub fn read(&self, environment: &str) -> Result<Option<String>, String> {
        match &*self.0 {
            Store::System(keyring) => {
                let found =
                    keyring.read_account(SERVICE, environment).map_err(|e| e.to_string())?;
                Ok(found.map(|found| String::from_utf8_lossy(found.secret()).into_owned()))
            }
            Store::File { path, lock } => {
                let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(tokens(path).remove(environment))
            }
        }
    }

    pub fn write(&self, environment: &str, token: &str) -> Result<(), String> {
        match &*self.0 {
            Store::System(keyring) => keyring
                .write_account(SERVICE, environment, token.as_bytes())
                .map_err(|e| e.to_string()),
            Store::File { .. } => self.edit(|tokens| {
                tokens.insert(environment.to_owned(), token.to_owned());
            }),
        }
    }

    pub fn delete(&self, environment: &str) -> Result<(), String> {
        match &*self.0 {
            Store::System(keyring) => {
                keyring.delete_account(SERVICE, environment).map(drop).map_err(|e| e.to_string())
            }
            Store::File { .. } => self.edit(|tokens| {
                tokens.remove(environment);
            }),
        }
    }

    fn edit(&self, change: impl FnOnce(&mut BTreeMap<String, String>)) -> Result<(), String> {
        let Store::File { path, lock } = &*self.0 else { return Ok(()) };
        let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = tokens(path);
        change(&mut all);
        let text = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
        write_private(path, &text).map_err(|e| e.to_string())
    }
}

fn tokens(path: &PathBuf) -> BTreeMap<String, String> {
    std::fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_list_reads_back() {
        let dir = std::env::temp_dir().join(format!("t3-catalog-{}", crate::random::hex::<8>()));
        let home = Home::at(&dir);
        let mut catalog = Catalog::load(&home);
        catalog.put(Saved {
            environment_id: "one".into(),
            label: "Studio".into(),
            enabled: true,
            route: Route::Bearer { http_base: "https://studio.example/".into() },
        });
        let ssh = Saved {
            environment_id: "two".into(),
            label: "Box".into(),
            enabled: false,
            route: Route::Ssh { target: SshTarget::new("box") },
        };
        catalog.put(ssh.clone());
        catalog.put(Saved { label: "Renamed".into(), ..ssh });
        catalog.save().unwrap();
        let loaded = Catalog::load(&home).environments;
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(loaded, catalog.environments);
        assert_eq!(
            loaded.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            ["Studio", "Renamed"]
        );
    }
}
