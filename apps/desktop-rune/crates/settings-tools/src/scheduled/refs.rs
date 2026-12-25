//! The branches a new worktree can start from.

use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_store::Store;

use super::form::Place;
use super::{Scheduled, state};
use crate::common::Load;

/// The most the server sends at once.
const PAGE: u64 = 200;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ref {
    pub name: String,
    #[serde(default)]
    pub is_remote: bool,
    pub is_default: bool,
}

pub struct Refs {
    environment: EnvironmentId,
    cwd: String,
    pub found: Load<Vec<Ref>>,
}

/// Looks up the branches of the form's project, unless they are here or a worktree is not wanted.
pub fn ask(app: &mut App) {
    let scheduled = app.get::<Scheduled>();
    let Some(form) = scheduled.form.as_ref().filter(|form| form.place == Place::Worktree) else {
        return;
    };
    let project = app.get::<Store>().project(&form.environment, &form.project);
    let Some(cwd) = project.map(|project| project.workspace_root.clone()) else { return };
    let environment = form.environment.clone();
    let known = scheduled.refs.as_ref();
    if known.is_some_and(|refs| refs.environment == environment && refs.cwd == cwd) {
        return;
    }
    state(app).refs =
        Some(Refs { environment: environment.clone(), cwd: cwd.clone(), found: Load::Loading });
    more(app, environment, cwd, Vec::new(), None);
}

fn more(
    app: &App,
    environment: EnvironmentId,
    cwd: String,
    mut found: Vec<Ref>,
    cursor: Option<u64>,
) {
    let mut input = json!({"cwd": cwd, "limit": PAGE});
    if let Some(cursor) = cursor {
        input["cursor"] = cursor.into();
    }
    app.call(&environment.clone(), "vcs.listRefs", input, move |app, tx: &mut Tx, answer| {
        let same = |refs: &&mut Refs| refs.environment == environment && refs.cwd == cwd;
        let Some(refs) = state(app).refs.as_mut().filter(same) else { return };
        tx.animated();
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => return refs.found = Load::Failed(why.to_string()),
        };
        found.extend(read(&answer["refs"]));
        match answer["nextCursor"].as_u64() {
            Some(next) if cursor.is_none_or(|cursor| next > cursor) => {
                more(app, environment, cwd, found, Some(next));
            }
            _ => refs.found = Load::Ready(found),
        }
    });
}

fn read(refs: &Value) -> Vec<Ref> {
    Vec::deserialize(refs).unwrap_or_default()
}

/// The branch a worktree starts from until someone picks one, `None` while that is being found.
pub fn default(app: &App) -> Option<String> {
    let known = app.get::<Scheduled>().refs.as_ref()?;
    match &known.found {
        Load::Loading => None,
        Load::Ready(refs) => Some(pick(refs).unwrap_or("main").to_owned()),
        Load::Failed(_) => Some("main".into()),
    }
}

fn pick(refs: &[Ref]) -> Option<&str> {
    let named = |name: &str| refs.iter().find(|found| found.name == name);
    let default = refs.iter().find(|found| found.is_default && !found.is_remote);
    let default = default.or_else(|| refs.iter().find(|found| found.is_default));
    let usual = ["main", "master", "origin/main", "origin/master"].into_iter().find_map(named);
    default.or(usual).map(|found| &*found.name)
}

/// Branches to choose from.
pub fn local(app: &App) -> impl Iterator<Item = &str> {
    let known = app.get::<Scheduled>().refs.as_ref();
    let found = known.and_then(|refs| refs.found.ready()).into_iter().flatten();
    found.filter(|found| !found.is_remote).map(|found| &*found.name)
}
