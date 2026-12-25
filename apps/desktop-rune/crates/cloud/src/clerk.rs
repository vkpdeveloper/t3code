//! Clerk's Frontend API as a native app speaks it. The client token rotates: every answer may carry
//! the one the next request needs, so requests run one at a time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;

use crate::failure::{Failure, Kind};
use crate::http::{Body, Http, encode, origin, text};
use crate::vault::Vault;

/// The API version of the Clerk SDK the Electron app ships.
const VERSION: &str = "2026-11-18";
const TIMEOUT: Duration = Duration::from_secs(20);

pub struct Clerk {
    http: Http,
    base: String,
    hosted_app: String,
    vault: Vault,
    token: Mutex<Option<String>>,
    saved: AtomicBool,
}

/// The person who is signed in.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub picture_url: Option<String>,
    pub(crate) session: String,
}

/// The ways to sign in that this account system allows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Methods {
    pub providers: Vec<Provider>,
    pub email: bool,
    pub waitlist: bool,
    /// Clerk's own page for the profile, password and connected accounts.
    pub profile_url: Option<String>,
    prefers_password: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Provider {
    pub strategy: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Factor {
    Password,
    EmailCode,
    PhoneCode,
    /// A code from an authenticator app.
    App,
    BackupCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    First,
    Second,
    /// Proving the email address of a new account.
    SignUp,
}

/// One question the person answers to get in.
#[derive(Clone, Debug, PartialEq)]
pub struct Challenge {
    id: String,
    pub stage: Stage,
    pub factor: Factor,
    /// The id of the address or number a code goes to.
    target: Option<String>,
    /// That address or number with parts hidden.
    pub sent_to: Option<String>,
    pub others: Vec<Challenge>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Next {
    /// Signed in, with this session.
    Done(String),
    Ask(Challenge),
    /// Known to the provider but not here, so the sign-in becomes a sign-up.
    Transfer,
    Waitlist,
}

/// A sign-in that continues in the system browser.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowserSignIn {
    pub id: String,
    pub url: String,
}

impl Clerk {
    pub fn new(base: String, hosted_app: String, vault: Vault) -> Self {
        Self {
            http: Http::new(),
            base,
            hosted_app,
            vault,
            token: Mutex::default(),
            saved: AtomicBool::new(true),
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Whether the sign-in outlasts this run of the app.
    pub fn is_saved(&self) -> bool {
        self.saved.load(Ordering::Relaxed)
    }

    fn token(&self) -> MutexGuard<'_, Option<String>> {
        self.token.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, method: &str, path: &str, fields: &[(&str, &str)]) -> Result<Value, Failure> {
        self.send_with(&mut self.token(), method, path, fields)
    }

    /// Returns the `response` part of the answer.
    fn send_with(
        &self,
        token: &mut Option<String>,
        method: &str,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<Value, Failure> {
        let mark = if path.contains('?') { '&' } else { '?' };
        let mut url =
            format!("{}/v1{path}{mark}__clerk_api_version={VERSION}&_is_native=1", self.base);
        let method = match method {
            "GET" | "POST" => method,
            other => {
                url = format!("{url}&_method={other}");
                "POST"
            }
        };
        let held = token.as_ref().map(|token| ("authorization", format!("Bearer {token}")));
        let body = if method == "GET" { Body::None } else { Body::Form(fields) };
        let mut reply = self.http.send(method, &url, held.as_slice(), body, TIMEOUT)?;
        if let Some(next) = reply.authorization.take() {
            let next = next.strip_prefix("Bearer ").unwrap_or(&next).trim().to_owned();
            if !next.is_empty() && token.as_ref() != Some(&next) {
                self.saved.store(self.vault.save_token(&next), Ordering::Relaxed);
                *token = Some(next);
            }
        }
        if reply.is_ok() {
            let wrapped = reply.body.get_mut("response").map(Value::take);
            return Ok(wrapped.unwrap_or(reply.body));
        }
        Err(refusal(reply.status, &reply.body))
    }

    /// The account of an earlier run. Reaches the network only when one was saved.
    pub fn restore(&self) -> Result<Option<Account>, Failure> {
        {
            let mut token = self.token();
            if token.is_none() {
                *token = self.vault.token();
            }
            if token.is_none() {
                return Ok(None);
            }
        }
        self.account(None)
    }

    pub fn account(&self, session: Option<&str>) -> Result<Option<Account>, Failure> {
        self.send("GET", "/client", &[]).map(|client| read_account(&client, session))
    }

    pub fn methods(&self) -> Result<Methods, Failure> {
        self.send("GET", "/environment", &[]).map(|value| read_methods(&value))
    }

    pub fn start_browser(&self, strategy: &str, redirect: &str) -> Result<BrowserSignIn, Failure> {
        let fields = [("strategy", strategy), ("redirect_url", redirect)];
        let sign_in = self.send("POST", "/client/sign_ins", &fields)?;
        let url = sign_in["first_factor_verification"]["external_verification_redirect_url"]
            .as_str()
            .filter(|url| origin(url).is_some())
            .ok_or_else(Failure::unreadable)?;
        let id = text(&sign_in, "id").ok_or_else(Failure::unreadable)?;
        Ok(BrowserSignIn { id: id.into(), url: url.into() })
    }

    /// `nonce` came back from the browser; it hands the browser's sign-in to this app.
    pub fn finish_browser(&self, id: &str, nonce: Option<&str>) -> Result<Next, Failure> {
        let id = encode(id);
        let nonce = nonce.map(|nonce| format!("?rotating_token_nonce={}", encode(nonce)));
        let path = format!("/client/sign_ins/{id}{}", nonce.unwrap_or_default());
        match self.sign_in(&self.send("GET", &path, &[])?, false)? {
            Next::Transfer => self.sign_up(&[("transfer", "true")]),
            next => Ok(next),
        }
    }

    pub fn start_email(&self, email: &str, methods: &Methods) -> Result<Next, Failure> {
        match self.send("POST", "/client/sign_ins", &[("identifier", email)]) {
            Ok(sign_in) => self.sign_in(&sign_in, methods.prefers_password),
            Err(failure) if failure.is("form_identifier_not_found") => {
                if methods.waitlist {
                    return Ok(Next::Waitlist);
                }
                self.sign_up(&[("email_address", email)])
            }
            Err(failure) => Err(failure),
        }
    }

    fn sign_up(&self, fields: &[(&str, &str)]) -> Result<Next, Failure> {
        match self.send("POST", "/client/sign_ups", fields) {
            Ok(sign_up) => self.ready(read_sign_up(&sign_up).ok_or_else(|| self.finish_there())?),
            Err(failure) if failure.is("sign_up_restricted_waitlist") => Ok(Next::Waitlist),
            Err(failure) => Err(failure),
        }
    }

    fn sign_in(&self, sign_in: &Value, prefers_password: bool) -> Result<Next, Failure> {
        if let Some(error) =
            sign_in["first_factor_verification"].get("error").filter(|e| e.is_object())
        {
            return Err(said(error));
        }
        let next = read_sign_in(sign_in, prefers_password).ok_or_else(|| self.finish_there())?;
        self.ready(next)
    }

    /// Sends the code a question asks for before the question is shown.
    fn ready(&self, next: Next) -> Result<Next, Failure> {
        if let Next::Ask(challenge) = &next {
            self.send_code(challenge)?;
        }
        Ok(next)
    }

    pub fn send_code(&self, challenge: &Challenge) -> Result<(), Failure> {
        let (strategy, target) = match challenge.factor {
            Factor::EmailCode => ("email_code", "email_address_id"),
            Factor::PhoneCode => ("phone_code", "phone_number_id"),
            Factor::Password | Factor::App | Factor::BackupCode => return Ok(()),
        };
        let mut fields = vec![("strategy", strategy)];
        fields.extend(challenge.target.as_deref().map(|id| (target, id)));
        let id = encode(&challenge.id);
        let path = match challenge.stage {
            Stage::First => format!("/client/sign_ins/{id}/prepare_first_factor"),
            Stage::Second => format!("/client/sign_ins/{id}/prepare_second_factor"),
            Stage::SignUp => format!("/client/sign_ups/{id}/prepare_verification"),
        };
        self.send("POST", &path, &fields).map(drop)
    }

    pub fn answer(&self, challenge: &Challenge, secret: &str) -> Result<Next, Failure> {
        let (strategy, field) = match challenge.factor {
            Factor::Password => ("password", "password"),
            Factor::EmailCode => ("email_code", "code"),
            Factor::PhoneCode => ("phone_code", "code"),
            Factor::App => ("totp", "code"),
            Factor::BackupCode => ("backup_code", "code"),
        };
        let fields = [("strategy", strategy), (field, secret)];
        let id = encode(&challenge.id);
        let path = match challenge.stage {
            Stage::First => format!("/client/sign_ins/{id}/attempt_first_factor"),
            Stage::Second => format!("/client/sign_ins/{id}/attempt_second_factor"),
            Stage::SignUp => {
                let path = format!("/client/sign_ups/{id}/attempt_verification");
                let sign_up = self.send("POST", &path, &fields)?;
                return self.ready(read_sign_up(&sign_up).ok_or_else(|| self.finish_there())?);
            }
        };
        self.sign_in(&self.send("POST", &path, &fields)?, false)
    }

    pub fn join_waitlist(&self, email: &str) -> Result<(), Failure> {
        self.send("POST", "/waitlist", &[("email_address", email)]).map(drop)
    }

    /// A short-lived token the relay accepts for this session.
    pub fn session_token(&self, session: &str, template: &str) -> Result<String, Failure> {
        let path = format!("/client/sessions/{}/tokens/{}", encode(session), encode(template));
        let token = self.send("POST", &path, &[]).map_err(|failure| {
            if failure.kind == Kind::SignedOut { Failure::signed_out() } else { failure }
        })?;
        text(&token, "jwt").map(str::to_owned).ok_or_else(Failure::unreadable)
    }

    /// Forgets the account here even when Clerk cannot be told.
    pub fn sign_out(&self) -> Result<(), Failure> {
        // Held throughout, so a sign-in that starts now keeps the token it gets.
        let mut token = self.token();
        let told = self.send_with(&mut token, "DELETE", "/client/sessions", &[]).map(drop);
        *token = None;
        self.vault.forget_token();
        told
    }

    pub fn picture(&self, url: &str) -> Option<Vec<u8>> {
        self.http.bytes(url, 4 * 1024 * 1024)
    }

    /// Steps only Clerk's own pages can show, such as choosing a user name.
    fn finish_there(&self) -> Failure {
        Failure::new(
            Kind::Blocked,
            "Your account needs one more step. Sign in at {address}, then sign in here again.",
        )
        .with("address", self.hosted_app.trim_start_matches("https://"))
    }
}

fn said(error: &Value) -> Failure {
    let words = text(error, "long_message").or_else(|| text(error, "message"));
    let kind = Kind::Refused(text(error, "code").unwrap_or_default().into());
    match words {
        Some(words) => Failure::said(kind, words),
        None => Failure::new(kind, "T3 Connect sent an unexpected answer. Try again."),
    }
}

fn refusal(status: u16, body: &Value) -> Failure {
    let trace = text(body, "clerk_trace_id").map(str::to_owned);
    if status == 401 {
        return Failure::signed_out().traced(trace);
    }
    match body["errors"].get(0) {
        Some(error) => said(error).traced(trace),
        None if status >= 500 => {
            Failure::new(Kind::Other, "T3 Connect is unavailable. Try again.").traced(trace)
        }
        None => Failure::unreadable().traced(trace),
    }
}

fn read_methods(environment: &Value) -> Methods {
    let settings = &environment["user_settings"];
    let is = |value: &Value, key: &str| value[key].as_bool() == Some(true);
    let provider = |(strategy, value): (&String, &Value)| {
        let name = text(value, "name").unwrap_or(strategy.trim_start_matches("oauth_"));
        (is(value, "enabled") && is(value, "authenticatable"))
            .then(|| Provider { strategy: strategy.clone(), name: name.into() })
    };
    let social = settings["social"].as_object();
    let email = &settings["attributes"]["email_address"];
    Methods {
        providers: social.into_iter().flatten().filter_map(provider).collect(),
        email: is(email, "enabled") && is(email, "used_for_first_factor"),
        waitlist: settings["sign_up"]["mode"] == "waitlist",
        profile_url: text(&environment["display_config"], "user_profile_url")
            .filter(|url| url.starts_with("https://"))
            .map(str::to_owned),
        prefers_password: environment["display_config"]["preferred_sign_in_strategy"] == "password",
    }
}

fn read_account(client: &Value, session: Option<&str>) -> Option<Account> {
    let wanted = session.or_else(|| text(client, "last_active_session_id"));
    let active = |session: &&Value| session["status"] == "active";
    let mut sessions = client["sessions"].as_array()?.iter().filter(active);
    let session = sessions
        .clone()
        .find(|session| text(session, "id") == wanted)
        .or_else(|| sessions.next())?;
    let user = &session["user"];
    let primary = text(user, "primary_email_address_id");
    let emails = user["email_addresses"].as_array().map(Vec::as_slice).unwrap_or_default();
    let email = emails.iter().find(|email| text(email, "id") == primary).or(emails.first());
    let email = email.and_then(|email| text(email, "email_address")).map(str::to_owned);
    let names = [text(user, "first_name"), text(user, "last_name")];
    let name = names.into_iter().flatten().collect::<Vec<_>>().join(" ");
    let name = Some(name).filter(|name| !name.is_empty());
    Some(Account {
        id: text(user, "id")?.into(),
        name: name
            .or_else(|| text(user, "username").map(str::to_owned))
            .or_else(|| email.clone())
            .unwrap_or_default(),
        email,
        picture_url: text(user, "image_url").map(str::to_owned),
        session: text(session, "id")?.into(),
    })
}

/// `None` when only Clerk's own pages can show the next step.
fn read_sign_in(sign_in: &Value, prefers_password: bool) -> Option<Next> {
    let first = &sign_in["first_factor_verification"];
    if first["status"] == "transferable" {
        return Some(Next::Transfer);
    }
    let id = text(sign_in, "id")?;
    let (stage, factors) = match sign_in["status"].as_str()? {
        "complete" => return text(sign_in, "created_session_id").map(|id| Next::Done(id.into())),
        "needs_first_factor" => (Stage::First, &sign_in["supported_first_factors"]),
        "needs_second_factor" | "needs_client_trust" => {
            (Stage::Second, &sign_in["supported_second_factors"])
        }
        _ => return None,
    };
    let order: &[Factor] = match stage {
        Stage::First if prefers_password => &[Factor::Password, Factor::EmailCode],
        Stage::First | Stage::SignUp => &[Factor::EmailCode, Factor::Password],
        Stage::Second => &[Factor::App, Factor::PhoneCode, Factor::EmailCode, Factor::BackupCode],
    };
    let read = |value: &Value| {
        let (factor, target) = match value["strategy"].as_str()? {
            "password" => (Factor::Password, None),
            "email_code" => (Factor::EmailCode, text(value, "email_address_id")),
            "phone_code" => (Factor::PhoneCode, text(value, "phone_number_id")),
            "totp" => (Factor::App, None),
            "backup_code" => (Factor::BackupCode, None),
            _ => return None,
        };
        Some(Challenge {
            id: id.into(),
            stage,
            factor,
            target: target.map(str::to_owned),
            sent_to: text(value, "safe_identifier").map(str::to_owned),
            others: Vec::new(),
        })
    };
    let rank = |challenge: &Challenge| order.iter().position(|factor| *factor == challenge.factor);
    let mut asked: Vec<Challenge> = factors.as_array()?.iter().filter_map(read).collect();
    asked.retain(|challenge| rank(challenge).is_some());
    asked.sort_by_key(rank);
    asked.dedup_by_key(|challenge| challenge.factor);
    let mut asked = asked.into_iter();
    let main = asked.next()?;
    Some(Next::Ask(Challenge { others: asked.collect(), ..main }))
}

fn read_sign_up(sign_up: &Value) -> Option<Next> {
    if sign_up["status"] == "complete" {
        return text(sign_up, "created_session_id").map(|id| Next::Done(id.into()));
    }
    let list = |key: &str| sign_up[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let unverified = list("unverified_fields") == [Value::from("email_address")];
    (list("missing_fields").is_empty() && unverified).then_some(())?;
    Some(Next::Ask(Challenge {
        id: text(sign_up, "id")?.into(),
        stage: Stage::SignUp,
        factor: Factor::EmailCode,
        target: None,
        sent_to: text(sign_up, "email_address").map(str::to_owned),
        others: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_sign_in_asks_the_preferred_question_and_keeps_the_others() {
        let sign_in = json!({
            "id": "sia_1",
            "status": "needs_first_factor",
            "supported_first_factors": [
                { "strategy": "oauth_google" },
                { "strategy": "password" },
                { "strategy": "email_code", "email_address_id": "e1", "safe_identifier": "a***@b.c" },
            ],
        });
        let ask = |password| match read_sign_in(&sign_in, password) {
            Some(Next::Ask(challenge)) => challenge,
            other => panic!("{other:?}"),
        };
        assert_eq!(ask(true).factor, Factor::Password);
        let code = ask(false);
        assert_eq!((code.factor, code.target.as_deref()), (Factor::EmailCode, Some("e1")));
        assert_eq!(code.others.len(), 1);
    }

    #[test]
    fn steps_without_a_native_page_are_not_guessed() {
        let sign_in = json!({ "id": "sia_1", "status": "needs_protect_check" });
        assert_eq!(read_sign_in(&sign_in, false), None);
        let sign_up = json!({
            "id": "sua_1",
            "status": "missing_requirements",
            "missing_fields": ["username"],
            "unverified_fields": ["email_address"],
        });
        assert_eq!(read_sign_up(&sign_up), None);
    }

    #[test]
    fn an_unknown_provider_account_becomes_a_sign_up() {
        let sign_in = json!({
            "id": "sia_1",
            "status": "needs_identifier",
            "first_factor_verification": { "status": "transferable" },
        });
        assert_eq!(read_sign_in(&sign_in, false), Some(Next::Transfer));
    }

    #[test]
    fn only_an_active_session_is_an_account() {
        let user = json!({
            "id": "user_1",
            "first_name": "Ada",
            "last_name": null,
            "primary_email_address_id": "e2",
            "email_addresses": [
                { "id": "e1", "email_address": "old@example.com" },
                { "id": "e2", "email_address": "ada@example.com" },
            ],
        });
        let client = json!({
            "last_active_session_id": "s1",
            "sessions": [
                { "id": "s1", "status": "expired", "user": user },
                { "id": "s2", "status": "active", "user": user },
            ],
        });
        let account = read_account(&client, None).unwrap();
        assert_eq!((account.session.as_str(), account.name.as_str()), ("s2", "Ada"));
        assert_eq!(account.email.as_deref(), Some("ada@example.com"));
        assert_eq!(read_account(&json!({ "sessions": [] }), None), None);
    }
}
