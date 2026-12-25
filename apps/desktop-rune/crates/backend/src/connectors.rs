//! How this app reaches its own server and paired ones. SSH has its own module.

use std::sync::{Arc, Mutex, PoisonError};

use crate::catalog::Secrets;
use crate::connection::{Blocked, Connector, Failure, FailureKind, Link, OnClose};
use crate::http;

/// Signs in to a server this app started, or was told to use while developing.
pub struct OwnServer {
    pub address: Arc<Mutex<Option<String>>>,
    pub credential: Credential,
    pub token: Option<String>,
}

pub enum Credential {
    /// Derives a fresh credential for each sign-in.
    Secret(String),
    Once(String),
}

impl Connector for OwnServer {
    fn open(&mut self, on_close: OnClose) -> Result<Link, Failure> {
        let address = self.address.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let base = address.ok_or_else(|| Failure::transient("The machine did not answer."))?;
        let token = match &self.token {
            Some(token) => token.clone(),
            None => {
                let credential = match &self.credential {
                    Credential::Secret(secret) => crate::random::bootstrap_token(secret),
                    Credential::Once(token) => token.clone(),
                };
                http::sign_in(&base, &credential)?
            }
        };
        self.token = Some(token.clone());
        http::open(&base, &token, None, on_close)
            .inspect_err(|failure| {
                if failure.is_sign_in() {
                    self.token = None;
                }
            })
            .map_err(|failure| {
                // The next try signs in again, so this one is not the user's to fix.
                if failure.is_sign_in() {
                    Failure { kind: FailureKind::Transient, ..failure }
                } else {
                    failure
                }
            })
    }
}

/// A server someone paired with, by its address.
pub struct Paired {
    pub http_base: String,
    pub environment: String,
    pub secrets: Secrets,
}

impl Connector for Paired {
    fn open(&mut self, on_close: OnClose) -> Result<Link, Failure> {
        let token = self
            .secrets
            .read(&self.environment)
            .map_err(|error| {
                // A locked keyring opens later.
                Failure::transient("The saved bearer credential is unavailable.").with_detail(error)
            })?
            .ok_or_else(|| {
                let text = "The saved bearer credential is unavailable.";
                Failure::blocked(Blocked::Authentication, text)
            })?;
        http::open(&self.http_base, &token, Some(&self.environment), on_close)
    }
}

/// `T3_URL` and `T3_TOKEN`: a throwaway server for development.
pub fn attached_server() -> Option<(String, String)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let url = std::env::var("T3_URL").ok()?;
    let token = std::env::var("T3_TOKEN").ok()?;
    let is_live = url::Url::parse(&url).ok()?.port_or_known_default() == Some(3773);
    if is_live {
        eprintln!("T3_URL names port 3773, where the real server runs. It is ignored.");
    }
    (!is_live).then(|| (url.trim_end_matches('/').to_owned(), token))
}
