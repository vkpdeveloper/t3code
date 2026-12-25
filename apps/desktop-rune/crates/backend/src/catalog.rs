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
    /// macOS can ask for a password once per keychain item, so there every token shares one.
    Together {
        keychain: Credentials,
        known: Mutex<Option<BTreeMap<String, String>>>,
    },
    /// Debug builds stay out of the developer's keyring.
    File {
        path: PathBuf,
        lock: Mutex<()>,
    },
}

const SERVICE: &str = "T3 Code environments";
/// The shared item. Its service is its own, as older versions kept an item per environment id under
/// [`SERVICE`] and an id can be any text.
const TOGETHER: (&str, &str) = ("T3 Code machines", "tokens");

impl Secrets {
    pub fn new(home: &Home) -> Self {
        Self(Arc::new(if cfg!(debug_assertions) {
            Store::File { path: home.state.join("rune-tokens.json"), lock: Mutex::new(()) }
        } else if cfg!(target_os = "macos") {
            Store::Together { keychain: Credentials::system(), known: Mutex::new(None) }
        } else {
            Store::System(Credentials::system())
        }))
    }

    pub fn read(&self, environment: &str) -> Result<Option<String>, String> {
        match &*self.0 {
            Store::System(keyring) => read_item(keyring, SERVICE, environment),
            Store::Together { keychain, known } => {
                let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
                let tokens = open(keychain, &mut known)?;
                if let Some(token) = tokens.get(environment) {
                    return Ok(Some(token.clone()));
                }
                let Some(token) = read_item(keychain, SERVICE, environment)? else {
                    return Ok(None);
                };
                tokens.insert(environment.to_owned(), token.clone());
                // Without a save the old item stays, and is where the next start finds it.
                if save(keychain, tokens).is_ok() {
                    let _ = keychain.delete_account(SERVICE, environment);
                }
                Ok(Some(token))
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
            Store::Together { keychain, known } => {
                let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
                let tokens = open(keychain, &mut known)?;
                let mut next = tokens.clone();
                next.insert(environment.to_owned(), token.to_owned());
                save(keychain, &next)?;
                *tokens = next;
                let _ = keychain.delete_account(SERVICE, environment);
                Ok(())
            }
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
            Store::Together { keychain, known } => {
                let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
                let tokens = open(keychain, &mut known)?;
                if tokens.contains_key(environment) {
                    let mut next = tokens.clone();
                    next.remove(environment);
                    save(keychain, &next)?;
                    *tokens = next;
                }
                keychain.delete_account(SERVICE, environment).map(drop).map_err(|e| e.to_string())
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

fn read_item(store: &Credentials, service: &str, account: &str) -> Result<Option<String>, String> {
    let found = store.read_account(service, account).map_err(|e| e.to_string())?;
    Ok(found.map(|found| String::from_utf8_lossy(found.secret()).into_owned()))
}

/// The shared item, read once. One that is refused or makes no sense is an error, never an empty
/// list that the next save would keep.
fn open<'a>(
    keychain: &Credentials,
    known: &'a mut Option<BTreeMap<String, String>>,
) -> Result<&'a mut BTreeMap<String, String>, String> {
    if known.is_none() {
        let text = read_item(keychain, TOGETHER.0, TOGETHER.1)?;
        let tokens = text.map(|text| serde_json::from_str(&text)).transpose();
        *known = Some(tokens.map_err(|e| e.to_string())?.unwrap_or_default());
    }
    Ok(known.get_or_insert_default())
}

fn save(keychain: &Credentials, tokens: &BTreeMap<String, String>) -> Result<(), String> {
    let text = serde_json::to_vec(tokens).map_err(|e| e.to_string())?;
    keychain.write_account(TOGETHER.0, TOGETHER.1, &text).map_err(|e| e.to_string())
}

fn tokens(path: &PathBuf) -> BTreeMap<String, String> {
    std::fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_saved_apart_move_into_one_item() {
        let keychain = Credentials::memory();
        for name in ["one", "two", "three"] {
            keychain.write_account(SERVICE, name, name.to_uppercase().as_bytes()).unwrap();
        }
        let start = || {
            let known = Mutex::new(None);
            Secrets(Arc::new(Store::Together { keychain: keychain.clone(), known }))
        };
        let secrets = start();
        assert_eq!(secrets.read("one").unwrap().as_deref(), Some("ONE"));
        assert_eq!(secrets.read("two").unwrap().as_deref(), Some("TWO"));
        secrets.write("four", "FOUR").unwrap();
        secrets.delete("two").unwrap();
        secrets.delete("three").unwrap();
        for name in ["one", "two", "three", "four"] {
            assert!(keychain.read_account(SERVICE, name).unwrap().is_none(), "{name}");
        }

        let again = start();
        let found = ["one", "two", "three", "four"].map(|name| again.read(name).unwrap());
        assert_eq!(found, [Some("ONE".into()), None, None, Some("FOUR".into())]);

        keychain.write_account(TOGETHER.0, TOGETHER.1, b"{\"one\":null}").unwrap();
        assert!(start().write("five", "FIVE").is_err());
        let kept = read_item(&keychain, TOGETHER.0, TOGETHER.1).unwrap();
        assert_eq!(kept.as_deref(), Some("{\"one\":null}"));
    }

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
