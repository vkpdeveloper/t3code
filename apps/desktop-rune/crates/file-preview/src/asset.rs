//! Signed file addresses, and downloads that run off the UI thread.

use std::io::Read;
use std::path::PathBuf;

use rune::Tx;
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId, RpcError, ThreadRef};

use crate::state::FileKey;

pub const MB: u64 = 1024 * 1024;

/// What this connection may do with the server's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grants {
    pub read: bool,
    pub write: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Show,
    /// Bytes as they are, for viewers that decode them and for saving a copy.
    Attachment,
    /// A page for the browser panel.
    Page,
    /// Likewise, with the project files beside it.
    ProjectPage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    #[serde(rename = "relativeUrl")]
    pub url: String,
    /// Changes when the file does.
    pub file_revision: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Over the limit, with the full size when the server says it.
    TooLarge(Option<u64>),
    Message(String),
}

pub fn create(
    app: &App,
    thread: &ThreadRef,
    key: &FileKey,
    purpose: Purpose,
    done: impl FnOnce(&mut App, &mut Tx, Result<Asset, RpcError>) + Send + 'static,
) {
    let path = key.absolute();
    let mut resource = match purpose {
        _ if t3_branch::draft(app, thread).is_some() => {
            // Absolute paths include the file revision. HTML needs a relative path for sibling assets.
            let path = if purpose == Purpose::ProjectPage { key.path.as_ref() } else { &path };
            json!({ "_tag": "draft-workspace-file", "cwd": key.cwd, "path": path })
        }
        Purpose::Show => json!({
            "_tag": "media-file", "threadId": thread.thread, "path": path, "hostOnly": true
        }),
        Purpose::Page | Purpose::Attachment => {
            json!({ "_tag": "media-file", "threadId": thread.thread, "path": path })
        }
        Purpose::ProjectPage => {
            json!({ "_tag": "workspace-file", "threadId": thread.thread, "path": path })
        }
    };
    if purpose == Purpose::Attachment {
        resource["disposition"] = json!("attachment");
    }
    let environment = thread.environment.clone();
    let reply = move |app: &mut App, tx: &mut Tx, result: Result<serde_json::Value, RpcError>| {
        let base = app.environments.get(&environment).map(|it| it.http_base.clone());
        let asset = result.and_then(|value| {
            serde_json::from_value::<Asset>(value)
                .map_err(|error| RpcError::Defect(error.to_string().into()))
        });
        let asset = asset.map(|asset| Asset {
            url: format!("{}{}", base.unwrap_or_default().trim_end_matches('/'), asset.url),
            ..asset
        });
        done(app, tx, asset);
    };
    app.call(&thread.environment, "assets.createUrl", json!({ "resource": resource }), reply);
}

/// Downloads at most `limit` bytes, turns them into `T` on the same thread, and hands that back.
pub fn download<T: Send + 'static>(
    app: &App,
    url: String,
    limit: u64,
    work: impl FnOnce(Vec<u8>) -> T + Send + 'static,
    done: impl FnOnce(&mut App, &mut Tx, Result<T, Failure>) + Send + 'static,
) {
    run(app, move || fetch(&url, limit).map(work), done);
}

pub fn save(
    app: &App,
    url: String,
    to: PathBuf,
    done: impl FnOnce(&mut App, &mut Tx, Result<(), String>) + Send + 'static,
) {
    let work = move || {
        let mut response = ureq::get(&url).call().map_err(|error| error.to_string())?;
        // Written beside the target first, so a broken download never replaces a good file.
        let mut part = to.clone().into_os_string();
        part.push(".part");
        let part = PathBuf::from(part);
        let mut write = || -> std::io::Result<()> {
            let mut file = std::fs::File::create(&part)?;
            std::io::copy(&mut response.body_mut().as_reader(), &mut file)?;
            std::fs::rename(&part, &to)
        };
        write().map_err(|error| {
            let _ = std::fs::remove_file(&part);
            error.to_string()
        })
    };
    run(app, work, done);
}

/// Runs `work` on another thread and `done` with its answer on the UI thread.
pub fn run<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else { return };
    let work = move || {
        let result = work();
        handle.update(move |app: &mut App, tx: &mut Tx| done(app, tx, result));
    };
    // Fails only when the system has no thread to give.
    let _ = rune::task::spawn("file-preview", work);
}

fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, Failure> {
    let mut response =
        ureq::get(url).call().map_err(|error| Failure::Message(error.to_string()))?;
    let length = response.headers().get("content-length");
    let length = length.and_then(|it| it.to_str().ok()).and_then(|it| it.parse::<u64>().ok());
    if length.is_some_and(|length| length > limit) {
        return Err(Failure::TooLarge(length));
    }
    let mut bytes = Vec::with_capacity(length.unwrap_or(0) as usize);
    let mut body = response.body_mut().as_reader().take(limit.saturating_add(1));
    body.read_to_end(&mut bytes).map_err(|error| Failure::Message(error.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(Failure::TooLarge(length));
    }
    Ok(bytes)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    authenticated: bool,
    permissions: Option<Vec<String>>,
    #[serde(default)]
    scopes: Vec<String>,
    auth: Option<SessionAuth>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionAuth {
    server_update_scope: Option<serde_json::Value>,
}

impl Session {
    fn allows(&self, scope: &str, before: &str) -> bool {
        let has = |list: &[String], scope: &str| list.iter().any(|it| it == scope);
        if !self.authenticated {
            return false;
        }
        if let Some(permissions) = &self.permissions {
            return has(permissions, scope);
        }
        // Servers from before file scopes existed grant them with the broader one.
        let knows_scopes = self.auth.as_ref().is_some_and(|it| it.server_update_scope.is_some());
        has(&self.scopes, scope) || (!knows_scopes && has(&self.scopes, before))
    }

    fn grants(&self) -> Grants {
        Grants {
            read: self.allows("filesystem:read", "orchestration:read"),
            write: self.allows("filesystem:write", "orchestration:operate"),
        }
    }
}

/// Asks what this connection may do. When there is no answer the server's own checks decide.
pub fn grants(
    app: &App,
    environment: &EnvironmentId,
    done: impl FnOnce(&mut App, &mut Tx, Grants) + Send + 'static,
) {
    let Some(server) = app.environments.get(environment) else { return };
    let url = format!("{}/api/auth/session", server.http_base.trim_end_matches('/'));
    let Some(signer) = t3_cloud::signer(app, environment) else { return };
    let work = move || {
        let session = signer.sign(ureq::get(&url)).call().ok();
        let session = session.and_then(|mut it| it.body_mut().read_json::<Session>().ok());
        session.map_or(Grants { read: true, write: true }, |session| session.grants())
    };
    run(app, work, done);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grants(session: serde_json::Value) -> (bool, bool) {
        let grants = serde_json::from_value::<Session>(session).unwrap().grants();
        (grants.read, grants.write)
    }

    #[test]
    fn old_servers_grant_files_with_the_broader_scope() {
        let scopes = ["orchestration:read", "filesystem:write"];
        assert_eq!(grants(json!({ "authenticated": true, "scopes": scopes })), (true, true));
        let auth = json!({ "serverUpdateScope": "server:update" });
        let new = json!({ "authenticated": true, "scopes": scopes, "auth": auth });
        assert_eq!(grants(new), (false, true));
        let read =
            json!({ "authenticated": true, "permissions": ["filesystem:read"], "scopes": scopes });
        assert_eq!(grants(read), (true, false));
        assert_eq!(grants(json!({ "authenticated": false })), (false, false));
    }
}
