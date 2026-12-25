//! What stays on this device between runs, in the system's credential store and nowhere else.

use rune::credentials::Credentials;

use crate::dpop::Key;

const TOKEN: &str = "clerk-client";
const KEY: &str = "dpop-key";

pub struct Vault {
    store: Credentials,
    service: String,
}

impl Vault {
    /// `host` keeps a test account apart from the real one.
    pub fn new(store: Credentials, host: &str) -> Self {
        Self { store, service: format!("codes.t3.connect/{host}") }
    }

    pub fn token(&self) -> Option<String> {
        let saved = self.store.read_account(&self.service, TOKEN).ok()??;
        String::from_utf8(saved.secret().to_vec()).ok()
    }

    /// Returns false when the store refused, so the sign-in lasts only until the app quits.
    pub fn save_token(&self, token: &str) -> bool {
        self.store.write_account(&self.service, TOKEN, token.as_bytes()).is_ok()
    }

    pub fn forget_token(&self) {
        let _ = self.store.delete_account(&self.service, TOKEN);
    }

    /// This device's key. Environments remember approved devices by it, so it outlives a sign-out.
    pub fn key(&self) -> Option<Key> {
        let saved = self.store.read_account(&self.service, KEY).ok().flatten();
        if let Some(key) = saved.and_then(|saved| Key::restore(saved.secret())) {
            return Some(key);
        }
        let (key, bytes) = Key::generate()?;
        let _ = self.store.write_account(&self.service, KEY, &bytes);
        Some(key)
    }
}
