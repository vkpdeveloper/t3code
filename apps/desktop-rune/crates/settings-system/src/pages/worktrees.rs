use rune::{Cx, El, Tx, el};
use t3_core::App;
use t3_prefs::server::{
    BranchNaming, KeepWorktreeWhen, ServerSettings, WorktreeCleanup, WorktreeRules,
    WorktreeSubmodules,
};
use t3_prefs::{t, t_in};
use t3_ui::{SettingsRow, SettingsSection, Toggle, text_area};

use super::controls::{advanced, draft, drafting, take_draft, text_field};
use super::retention::retention;
use super::scoped::{Scoped, choice, field, overridden};
use super::{page, storage, words};

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    let scoped = Scoped::new(app);
    page([creation(app, &scoped), branches(app, &scoped), cleanup(app, &scoped)])
}

fn mixed_word(app: &App) -> String {
    t_in(app, "values differ across targets", "Mixed", &[])
}

fn creation(app: &App, scoped: &Scoped) -> El {
    let mut section = SettingsSection::new(t_in(
        app,
        "settings section about creating worktrees",
        "Creation",
        &[],
    ));
    if !scoped.in_project() && scoped.all_can(app, "worktreesDirectory") {
        let field = field!(worktrees_directory);
        let shown = scoped.shown(app, field.get);
        let title = t(app, "Worktree location", &[]);
        let saved = if shown.mixed { "" } else { &shown.value };
        let hint = if shown.mixed { mixed_word(app) } else { t(app, "Default", &[]) };
        let change = scoped.clone();
        let input = text_field(
            app,
            "worktrees-directory",
            title.clone(),
            saved,
            hint,
            move |app, typed, tx| {
                change.set(app, tx, field, folder(&typed));
            },
        );
        let about = "Folder where new worktrees are created, on any drive, such as D:\\worktrees or ~/worktrees. Existing worktrees stay where they are. Leave empty to use the T3 home folder.";
        section = section.row(
            scoped
                .row(app, "storage-worktrees-location", &title, "worktreesDirectory", field)
                .description(t(app, about, &[]))
                .control(el().w(256.0).child(input))
                .build(app),
        );
    }
    section
        .row(scoped.switch_row(
            app,
            "start-from-origin",
            "Start from remote",
            "newWorktreesStartFromOrigin",
            "Uses the latest commit of the base branch’s tracked remote branch, even if its name differs. Otherwise uses the same-named branch on origin. Uses your local branch if that remote branch is missing.",
            field!(new_worktrees_start_from_origin),
        ))
        .row(advanced(
            app,
            "worktree-creation",
            &["worktree-submodules"],
            vec![submodules(app, scoped)],
        ))
        .build(app)
}

/// A folder pasted from a file manager or a shell can come in quotes.
fn folder(typed: &str) -> String {
    let typed = typed.trim();
    let quoted = ['"', '\''].iter().find_map(|q| typed.strip_prefix(*q)?.strip_suffix(*q));
    quoted.unwrap_or(typed).to_owned()
}

fn submodules(app: &App, scoped: &Scoped) -> El {
    let field = field!(worktree_submodules);
    let title = t(app, "Submodules", &[]);
    let shown = scoped.shown(app, field.get);
    let options = vec![
        (WorktreeSubmodules::Recursive, t(app, "Recursive", &[])),
        (WorktreeSubmodules::TopLevel, t(app, "Top level only", &[])),
        (WorktreeSubmodules::None, t(app, "Skip", &[])),
    ];
    let current = shown.value.unwrap_or_default();
    let current = (!shown.mixed).then_some(&current);
    let change = scoped.clone();
    let select = choice(
        app,
        "worktree-submodules",
        &title,
        options,
        current,
        160.0,
        move |app, value, tx| {
            change.set(app, tx, field, Some(value));
        },
    );
    let about = match scoped.in_project() {
        true => "How new worktrees in this project populate git submodules.",
        false => {
            "How new worktrees populate git submodules. Projects and their t3.json can override it."
        }
    };
    let row = scoped.row(app, "worktree-submodules", &title, "worktreeSubmodules", field);
    row.description(t(app, about, &[])).control(select).build(app)
}

fn branches(app: &App, scoped: &Scoped) -> El {
    let field = field!(branch_naming_mode);
    let title = t(app, "Worktree branch naming", &[]);
    let shown = scoped.shown(app, field.get);
    let options = vec![
        (BranchNaming::Static, t(app, "Static prefix", &[])),
        (BranchNaming::Semantic, t(app, "Semantic prefix", &[])),
        (BranchNaming::Custom, t(app, "Custom instructions", &[])),
    ];
    let current = (!shown.mixed).then_some(&shown.value);
    let change = scoped.clone();
    let select = choice(
        app,
        "worktree-branch-naming",
        &title,
        options,
        current,
        180.0,
        move |app, mode, tx| {
            change.set(app, tx, field, mode);
        },
    );
    let mut naming = scoped
        .row(app, "worktree-branch-naming", &title, "branchNamingMode", field)
        .description(t(
            app,
            "Choose how new worktree branches are named from your first message.",
            &[],
        ))
        .control(select);
    if current == Some(&BranchNaming::Semantic) {
        let about = "The model chooses a prefix that describes the work, such as feat/add-search, fix/login-timeout, or refactor/auth.";
        naming = naming.status(words::faint(app, t(app, about, &[])));
    }
    let detail = match current {
        Some(BranchNaming::Static) => Some(prefix(app, scoped)),
        Some(BranchNaming::Custom) => Some(instructions(app, scoped)),
        _ => None,
    };
    SettingsSection::new(t(app, "Branches", &[])).row(naming.build(app)).rows(detail).build(app)
}

fn prefix(app: &App, scoped: &Scoped) -> El {
    let field = field!(branch_name_prefix);
    let title = t(app, "Branch prefix", &[]);
    let shown = scoped.shown(app, field.get);
    let saved = if shown.mixed { "" } else { &shown.value };
    let hint = if shown.mixed { mixed_word(app) } else { t(app, "No prefix", &[]) };
    let change = scoped.clone();
    let input =
        text_field(app, "branch-prefix", title.clone(), saved, hint, move |app, typed, tx| {
            change.set(app, tx, field, typed.trim().to_owned());
        });
    let about = "For example, t3 or t3/ produces t3/add-search. Leave empty for no prefix.";
    scoped
        .row(app, "branch-prefix-row", &title, "branchNamePrefix", field)
        .description(t(app, about, &[]))
        .control(el().w(180.0).child(input))
        .build(app)
}

fn instructions(app: &App, scoped: &Scoped) -> El {
    const KEY: &str = "branch-instructions";
    let field = field!(branch_name_instructions);
    let title = t(app, "Branch naming instructions", &[]);
    let shown = scoped.shown(app, field.get);
    let saved = if shown.mixed { String::new() } else { shown.value };
    let hint = match shown.mixed {
        true => "Mixed. Enter instructions to apply to all selected targets.",
        false => "Use julius/ followed by the issue ID and a short description.",
    };
    let area = text_area(&draft(app, KEY, &saved), title.clone(), 4, 10)
        .placeholder(t(app, hint, &[]))
        .on_edit(drafting(KEY.into(), saved.clone()))
        .build(&app.kit);
    let change = scoped.clone();
    let area = el().key("branch-instructions-field").w_full().child(area).on_focus_within_change(
        move |app: &mut App, inside: bool, tx: &mut Tx| {
            if inside {
                return;
            }
            let typed = take_draft(app, KEY).map(|typed| typed.trim().to_owned());
            if let Some(typed) = typed.filter(|typed| *typed != saved) {
                change.set(app, tx, field, typed);
            }
        },
    );
    let about = "Appended to the naming prompt. The model returns the complete branch name; no prefix or suffix is added.";
    let row = scoped.row(app, "branch-instructions-row", &title, "branchNameInstructions", field);
    row.description(t(app, about, &[])).below(area).build(app)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Inherit,
    Off,
    Custom,
}

/// The rules in effect: a project's own, none while it is off, else the server's.
fn rules(settings: &ServerSettings) -> WorktreeRules {
    match &settings.worktree_cleanup {
        Some(WorktreeCleanup::Off) => WorktreeRules {
            worktree_keep_when: settings.storage_cleanup.worktrees.worktree_keep_when,
            ..WorktreeRules::default()
        },
        Some(WorktreeCleanup::Custom { rules }) => rules.clone(),
        None => settings.storage_cleanup.worktrees.clone(),
    }
}

/// Changes one rule for every target, as the project's own in a project.
fn update(scoped: &Scoped, app: &mut App, tx: &mut Tx, change: impl Fn(&mut WorktreeRules)) {
    let in_project = scoped.in_project();
    scoped.update(app, tx, |settings| {
        if in_project {
            let mut own = rules(settings);
            change(&mut own);
            settings.worktree_cleanup = Some(WorktreeCleanup::Custom { rules: own });
        } else {
            change(&mut settings.storage_cleanup.worktrees);
        }
    });
}

fn cleanup(app: &App, scoped: &Scoped) -> El {
    let section = SettingsSection::new(t(app, "Cleanup", &[]));
    if scoped.in_project() && !scoped.all_can(app, "projectWorktreeCleanup") {
        let why =
            t(app, "Update the selected machines to configure project worktree cleanup.", &[]);
        let notice = t3_ui::notice(app, t3_ui::Tone::Neutral, why, None);
        return section.plain().row(notice).build(app);
    }
    if !scoped.all_can(app, "storageCleanup") {
        return section.plain().row(storage::unsupported(app)).build(app);
    }
    let modes: Vec<Mode> = scoped
        .targets
        .iter()
        .map(|target| match overridden(app, target, "worktreeCleanup").map(|own| &own["mode"]) {
            Some(mode) if mode == "off" => Mode::Off,
            Some(mode) if mode == "custom" => Mode::Custom,
            _ => Mode::Inherit,
        })
        .collect();
    let mode = modes.first().copied().unwrap_or(Mode::Inherit);
    let mixed = modes.iter().any(|other| *other != mode);
    let mut section = section;
    if scoped.in_project() {
        section = section.row(project_mode(app, scoped, mode, mixed));
        if mixed || mode != Mode::Custom {
            return section.build(app);
        }
    }
    section.rows(rule_rows(app, scoped)).build(app)
}

fn project_mode(app: &App, scoped: &Scoped, mode: Mode, mixed: bool) -> El {
    let title = t(app, "Automatic worktree cleanup", &[]);
    let about = match mode {
        Mode::Off => "Keep this project's worktrees until you delete them manually.",
        Mode::Custom => "Use these rules for this project.",
        Mode::Inherit => "Use each machine's worktree cleanup settings.",
    };
    let options = vec![
        (Mode::Inherit, t(app, "Inherit", &[])),
        (Mode::Off, t(app, "Off", &[])),
        (Mode::Custom, t(app, "Custom", &[])),
    ];
    let change = scoped.clone();
    let current = (!mixed).then_some(&mode);
    let select = choice(
        app,
        "worktree-cleanup-mode",
        &title,
        options,
        current,
        140.0,
        move |app, mode, tx| match mode {
            Mode::Inherit => change.clear_overrides(app, tx, "worktreeCleanup"),
            Mode::Off => {
                change.update(app, tx, |s| s.worktree_cleanup = Some(WorktreeCleanup::Off))
            }
            Mode::Custom => update(&change, app, tx, |_| {}),
        },
    );
    SettingsRow::new("worktree-cleanup-mode", title)
        .description(t(app, about, &[]))
        .locked(scoped.locked(app, "worktreeCleanup"))
        .control(select)
        .build(app)
}

fn rule_rows(app: &App, scoped: &Scoped) -> Vec<El> {
    let shown = scoped.shown(app, rules);
    let all = scoped.read(app, rules);
    let current = shown.value;
    let row = |key: &str,
               title: &str,
               about: &str,
               wire: &str,
               mixed: bool,
               extra: Option<String>,
               control: El| {
        let wire = match scoped.in_project() {
            true => "worktreeCleanup".to_owned(),
            false => format!("storageCleanup.{wire}"),
        };
        let locked = scoped.locked(app, &wire).or_else(|| {
            if scoped.in_project() { None } else { scoped.locked(app, "worktreeCleanup") }
        });
        let mixed = mixed.then(|| t(app, "Mixed across selected machines", &[]));
        let status: Vec<String> = mixed.into_iter().chain(extra).collect();
        let row = SettingsRow::new(key, t(app, title, &[]))
            .description(t(app, about, &[]))
            .locked(locked)
            .control(control);
        match status.is_empty() {
            true => row.build(app),
            false => row.status(words::faint(app, status.join(". "))).build(app),
        }
    };
    let flag = |key: &str,
                title: &str,
                about: &str,
                wire: &str,
                get: fn(&mut WorktreeRules) -> &mut bool| {
        let read = |rules: &WorktreeRules| *get(&mut rules.clone());
        let mixed = all.iter().any(|rules| read(rules) != read(&current));
        let change = scoped.clone();
        let toggle = Toggle::new(format!("{key}-switch"), t(app, title, &[]), read(&current))
            .hide_label()
            .on_change(move |app, on, tx| update(&change, app, tx, |rules| *get(rules) = on))
            .switch(app);
        row(key, title, about, wire, mixed, None, toggle)
    };
    let days = |key: &str,
                title: &str,
                about: &str,
                wire: &str,
                min: f64,
                extra: Option<String>,
                get: fn(&mut WorktreeRules) -> &mut Option<f64>| {
        let read = |rules: &WorktreeRules| *get(&mut rules.clone());
        let mixed = all.iter().any(|rules| read(rules) != read(&current));
        let change = scoped.clone();
        let label = t(app, title, &[]);
        let control = retention(app, key, &label, read(&current), min, move |app, days, tx| {
            update(&change, app, tx, |rules| *get(rules) = days);
        });
        row(key, title, about, wire, mixed, extra, control)
    };

    let mut more = Vec::new();
    if !scoped.targets.is_empty() && scoped.all_can(app, "settledWorktreeCleanup") {
        let offline =
            (scoped.offline > 0).then(|| t(app, "Offline machines will not get this setting", &[]));
        more.push(days(
            "worktree-settled",
            "Delete settled worktrees",
            "Remove worktrees this many days after their thread settles. Set 0 days to remove them at the next cleanup. Branches and thread history are kept.",
            "worktreeSettledAfterDays",
            0.0,
            offline,
            |rules| &mut rules.worktree_settled_after_days,
        ));
    }
    more.push(flag(
        "worktree-unchanged",
        "Delete unchanged worktrees",
        "Remove worktrees with no commits beyond the default branch.",
        "worktreeUnchanged",
        |rules| &mut rules.worktree_unchanged,
    ));
    if scoped.all_can(app, "storageCleanupRun") {
        let keep = current.worktree_keep_when;
        let mixed = all.iter().any(|rules| rules.worktree_keep_when != keep);
        let about = match keep {
            KeepWorktreeWhen::AnyLocalFiles => "Includes ignored files, except node_modules.",
            KeepWorktreeWhen::TrackedChanges => {
                "Deletes untracked and ignored files, including .env."
            }
            KeepWorktreeWhen::UncommittedChanges => {
                "Keeps edits and untracked files. Deletes ignored files, including .env."
            }
        };
        let title = "Keep worktrees with local changes";
        let options = vec![
            (KeepWorktreeWhen::AnyLocalFiles, t(app, "Any local files", &[])),
            (KeepWorktreeWhen::UncommittedChanges, t(app, "Uncommitted changes", &[])),
            (KeepWorktreeWhen::TrackedChanges, t(app, "Edited tracked files", &[])),
        ];
        let change = scoped.clone();
        let shown = (!mixed).then_some(&keep);
        let label = t(app, title, &[]);
        let select = choice(
            app,
            "worktree-keep-when",
            &label,
            options,
            shown,
            190.0,
            move |app, keep, tx| {
                update(&change, app, tx, |rules| rules.worktree_keep_when = keep);
            },
        );
        more.push(row(
            "storage-worktree-keep-when",
            title,
            about,
            "worktreeKeepWhen",
            mixed,
            None,
            select,
        ));
    }
    vec![
        flag(
            "storage-worktrees",
            "Delete worktrees with deleted threads",
            "Remove unused worktrees when active or archived threads are deleted. Worktrees with local changes are kept.",
            "worktreeOnDelete",
            |rules| &mut rules.worktree_on_delete,
        ),
        flag(
            "worktree-merged",
            "Delete merged worktrees",
            "Remove worktrees whose pull request is merged and whose commits are included in the default branch.",
            "worktreeOnMerge",
            |rules| &mut rules.worktree_on_merge,
        ),
        days(
            "worktree-inactive",
            "Delete inactive worktrees",
            "Remove worktrees after their threads have been inactive for this many days. Branches and thread history are kept.",
            "worktreeAfterDays",
            1.0,
            None,
            |rules| &mut rules.worktree_after_days,
        ),
        advanced(
            app,
            "worktree-cleanup",
            &["storage-worktree-keep-when", "storage-worktrees"],
            more,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_follows_the_server_until_it_has_its_own_rules() {
        let mut settings = ServerSettings::default();
        settings.storage_cleanup.worktrees.worktree_on_merge = true;
        assert!(rules(&settings).worktree_on_merge);
        settings.worktree_cleanup = Some(WorktreeCleanup::Off);
        assert!(!rules(&settings).worktree_on_merge);
        settings.worktree_cleanup = Some(WorktreeCleanup::Custom {
            rules: WorktreeRules { worktree_unchanged: true, ..WorktreeRules::default() },
        });
        assert!(rules(&settings).worktree_unchanged);
    }

    #[test]
    fn a_pasted_folder_loses_its_quotes() {
        assert_eq!(folder(" '/srv/work trees' "), "/srv/work trees");
        assert_eq!(folder("~/it's"), "~/it's");
    }
}
