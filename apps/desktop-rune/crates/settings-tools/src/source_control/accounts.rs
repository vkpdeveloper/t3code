//! The logins a host's command line tool holds, and which one each host, owner and repository uses.

use rune::{El, Tx, col, row, text};
use serde_json::Value;
use t3_core::App;
use t3_prefs::server;
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, MenuItem, Select, font, icon,
    menu, settings_line, switch,
};

use super::forges::{Logins, forge_label};
use super::logins::{self, Choice, Group, Hosts, Rule, Saved};
use super::save;
use crate::common::{is_revealed, muted, t, toggle_revealed};
use crate::scope;

const ACTIVE: &str = "";

fn reveal_key(kind: &str) -> String {
    format!("logins-{kind}")
}

fn saved(app: &App, environment: &str, kind: &str) -> Saved {
    Saved::read(server::settings(app, environment).source_control_hosts.get(kind))
}

fn change(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    kind: &str,
    host: &str,
    edit: impl FnOnce(&mut Choice),
) {
    let hosts = logins::with_choice(&saved(app, environment, kind).hosts, host, edit);
    save(app, tx, environment, kind, logins::hosts_patch(kind, &hosts), Vec::new(), |_, _, _| {});
}

/// `owner/name` of every project whose repository is on this host.
fn repositories(app: &App, environment: &str, kind: &str, host: &str) -> Vec<String> {
    let projects = app.get::<Store>().projects().filter(|(id, _)| &***id == environment);
    let named = projects.filter_map(|(_, project)| {
        let identity = project.repository_identity.as_ref()?;
        let on_host = identity.canonical_key.split('/').next() == Some(host);
        if identity.provider.as_deref() != Some(kind) || !on_host {
            return None;
        }
        let owner = identity.owner.as_deref()?.trim().to_lowercase();
        let name = identity.name.as_deref()?.trim().to_lowercase();
        (!owner.is_empty() && !name.is_empty()).then(|| format!("{owner}/{name}"))
    });
    named.collect()
}

fn login(app: &App, revealed: bool, account: &str, number: usize) -> String {
    match revealed {
        true => account.to_owned(),
        false => t(app, "Account {number}", &[("number", &number.to_string())]),
    }
}

struct View<'a> {
    app: &'a App,
    environment: &'a str,
    kind: &'a str,
    logins: &'a Logins,
    revealed: bool,
    saving: bool,
}

/// `auth` is what the last scan said about the host's logins.
pub fn build(app: &App, environment: &str, kind: &str, logins: &Logins, auth: &Value) -> El {
    let hosts = saved(app, environment, kind).hosts;
    let groups = logins::groups(auth, &hosts);
    if groups.is_empty() {
        let line =
            "Sign in with {command} on the server host, then rescan to choose accounts here.";
        return muted(app, t(app, line, &[("command", logins.login_command)]));
    }
    let revealed = is_revealed(app, &reveal_key(kind));
    let label = forge_label(kind);
    let named = [("label", label), ("cli", logins.cli)];
    let about =
        t(app, "Choose which {cli} login each {label} host uses, or turn a host off.", &named);
    let (mark, toggle) = match revealed {
        true => (Icon::EyeOff, t(app, "Hide {label} accounts", &named)),
        false => (Icon::Eye, t(app, "Reveal {label} accounts", &named)),
    };
    let owned = reveal_key(kind);
    let toggle = Button::icon(mark, toggle)
        .key(format!("reveal-{kind}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .pressed(revealed)
        .on_press(move |app, _| toggle_revealed(app, &owned))
        .build(app);
    let view =
        View { app, environment, kind, logins, revealed, saving: super::is_saving(app, kind) };
    let head = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(muted(app, about).grow(1.0).shrink())
        .child(toggle);
    let groups = groups.iter().map(|group| view.host(group, &hosts));
    col().w_full().gap(16.0).child(head).children(groups)
}

impl View<'_> {
    fn key(&self, group: &Group, part: &str) -> String {
        format!("{part}-{}-{}", self.kind, group.host)
    }

    fn warning(&self, line: String) -> El {
        text(line).font(font::SMALL).color(self.app.colors.attention).wrap()
    }

    fn set(
        &self,
        group: &Group,
        edit: impl Fn(&mut Choice, &str) + 'static,
    ) -> impl Fn(&mut App, &str, &mut Tx) + 'static {
        let (environment, kind) = (self.environment.to_owned(), self.kind.to_owned());
        let host = group.host.clone();
        move |app, value, tx| {
            change(app, tx, &environment, &kind, &host, |choice| edit(choice, value));
        }
    }

    fn select(&self, group: &Group, key: String, label: String) -> Select {
        let accounts = group.selectable.iter().enumerate();
        accounts.fold(
            Select::new(key, label).size(FieldSize::Sm).width(CONTROL_WIDTH),
            |select, (index, account)| {
                select.option(account, login(self.app, self.revealed, account, index + 1))
            },
        )
    }

    fn host(&self, group: &Group, hosts: &Hosts) -> El {
        let app = self.app;
        let c = &app.colors;
        let choice = hosts.get(&group.host).cloned().unwrap_or_default();
        let known = |account: &String| group.selectable.contains(account);
        let stale = choice.account.as_ref().is_some_and(|account| !known(account));
        let locked = self.saving || !choice.enabled;
        let named = [("label", forge_label(self.kind)), ("host", &*group.host)];

        let only = match group.selectable.as_slice() {
            [account] => Some(self.signed_in_as(account)),
            _ => None,
        };
        let words = col()
            .gap(2.0)
            .min_w(0.0)
            .grow(1.0)
            .shrink()
            .child(text(group.host.clone()).font(font::SMALL_MEDIUM).color(c.text).truncate())
            .children(only);
        let turn = self.set(group, |choice, on| choice.enabled = on == "on");
        let on = switch(
            app,
            &self.key(group, "use"),
            &t(app, "Use {label} on {host}", &named),
            choice.enabled,
            move |app: &mut App, on, tx: &mut Tx| turn(app, if on { "on" } else { "" }, tx),
        );
        let head = row()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(words)
            .child(row().disabled(self.saving).child(on));

        let account = (group.selectable.len() > 1).then(|| {
            let active = match (&group.active, self.revealed) {
                (Some(account), true) => t(
                    app,
                    "Active {cli} account ({account})",
                    &[("cli", self.logins.cli), ("account", account)],
                ),
                _ => t(app, "Active {cli} account", &[("cli", self.logins.cli)]),
            };
            let title = if self.logins.rules { "Default account" } else { "Account" };
            let pinned = choice.account.as_deref().filter(|_| !stale).unwrap_or(ACTIVE);
            let label = t(app, "{label} account for {host}", &named);
            let base = Select::new(self.key(group, "account"), label)
                .size(FieldSize::Sm)
                .width(CONTROL_WIDTH)
                .option(ACTIVE, active);
            let accounts = group.selectable.iter().enumerate();
            let select = accounts.fold(base, |select, (index, account)| {
                select.option(account, login(app, self.revealed, account, index + 1))
            });
            let select = select.current(pinned).disabled(locked).on_change(self.set(
                group,
                |choice, account| {
                    choice.account = (account != ACTIVE).then(|| account.to_owned());
                },
            ));
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(muted(app, t(app, title, &[])).grow(1.0).shrink())
                .child(select.build(app))
        });
        let stale = stale.then(|| {
            let line =
                "The chosen login is no longer signed in, so the active {cli} login is used.";
            let clear = self.set(group, |choice, _| choice.account = None);
            let button = Button::new(t(app, "Use active login", &[]))
                .key(self.key(group, "use-active"))
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Xs)
                .disabled(self.saving)
                .on_press(move |app, tx| clear(app, "", tx));
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(self.warning(t(app, line, &[("cli", self.logins.cli)])).grow(1.0).shrink())
                .child(button.build(app))
        });
        let broken = group.broken.iter().enumerate().map(|(index, (account, why))| {
            let number = group.selectable.len() + index + 1;
            let login = login(app, self.revealed, account, number);
            match why {
                Some(why) => {
                    let named = [("login", &*login), ("error", why)];
                    muted(app, t(app, "{login} can't be used: {error}", &named))
                }
                None => {
                    let named = [("login", &*login), ("cli", self.logins.cli)];
                    let line = "{login} can't be used: {cli} reports this login as invalid.";
                    muted(app, t(app, line, &named))
                }
            }
        });
        let ruled = !choice.owners.is_empty() || !choice.repositories.is_empty();
        let rules = (self.logins.rules && (group.selectable.len() > 1 || ruled))
            .then(|| self.rules(group, &choice, locked));
        let variable = group.variable.as_ref().map(|variable| {
            let line = "{variable} is set on the server, so it overrides the account chosen here \
                        until it is unset.";
            self.warning(t(app, line, &[("variable", variable)]))
        });
        col()
            .key(self.key(group, "host"))
            .w_full()
            .gap(8.0)
            .child(head)
            .children(account)
            .children(stale)
            .children(broken)
            .children(rules)
            .children(variable)
    }

    fn signed_in_as(&self, account: &str) -> El {
        let app = self.app;
        let shown = crate::common::hidden(
            app,
            &reveal_key(self.kind),
            account,
            "Click to reveal account",
            "Click to hide account",
        );
        row().gap(4.0).items_center().child(muted(app, t(app, "Signed in as", &[]))).child(shown)
    }

    fn rules(&self, group: &Group, choice: &Choice, locked: bool) -> El {
        let app = self.app;
        let c = &app.colors;
        let names = repositories(app, self.environment, self.kind, &group.host);
        let (owners, repositories) = logins::candidates(&names, choice);
        let nothing = owners.is_empty() && repositories.is_empty();
        let trigger = Button::new(t(app, "Add override", &[]))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .lead(Icon::Plus)
            .disabled(locked || nothing || group.selectable.len() < 2)
            .build(app);
        let item = |rule: Rule, name: &String| {
            let (owned, group_of) = (name.clone(), group.clone());
            let add = self.set(group, move |choice, _| {
                let login = logins::new_rule_login(&group_of, choice, rule, &owned);
                choice.set_rule(rule, &owned, login);
            });
            let mark = if rule == Rule::Owner { Icon::Building } else { Icon::FolderGit2 };
            MenuItem::new(name).icon(mark).on_select(move |app, tx| add(app, "", tx))
        };
        let add = menu(app, &self.key(group, "add-rule"), trigger, |mut menu| {
            if !owners.is_empty() {
                menu = menu.label(t(app, "Repository owners", &[]));
            }
            menu = owners.iter().fold(menu, |menu, name| menu.item(item(Rule::Owner, name)));
            if !repositories.is_empty() {
                menu = menu.label(t(app, "Repositories", &[]));
            }
            let items = repositories.iter().map(|name| item(Rule::Repository, name));
            items.fold(menu, |menu, item| menu.item(item))
        });
        let head = row()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(muted(app, t(app, "Overrides", &[])).grow(1.0))
            .child(add);
        let saved = [Rule::Owner, Rule::Repository].into_iter().flat_map(|rule| {
            choice.rules(rule).iter().map(move |(name, login)| (rule, name, login))
        });
        let rows: Vec<_> = saved
            .enumerate()
            .flat_map(|(index, (rule, name, login))| {
                let line = self.rule(group, rule, name, login, locked);
                [(index > 0).then(|| settings_line(app).key(format!("over-{name}"))), Some(line)]
            })
            .flatten()
            .collect();
        let content = if rows.is_empty() {
            let line = "Every repository uses the default account. Add an override to use another \
                        login for one owner or repository.";
            muted(app, t(app, line, &[]))
        } else {
            col().w_full().radius(8.0).border(1.0, c.border).children(rows)
        };
        col().w_full().gap(8.0).child(head).child(content)
    }

    fn rule(&self, group: &Group, rule: Rule, name: &str, account: &str, locked: bool) -> El {
        let app = self.app;
        let c = &app.colors;
        let stale = !group.selectable.iter().any(|known| known == account);
        let about = if stale {
            let line = "This login is no longer signed in, so {name} uses the default account.";
            Some(self.warning(t(app, line, &[("name", name)])))
        } else if rule == Rule::Owner {
            Some(muted(app, t(app, "All of this owner's repositories", &[])))
        } else {
            None
        };
        let named = [("label", forge_label(self.kind)), ("name", name), ("host", &group.host)];
        let label = t(app, "{label} account for {name} on {host}", &named);
        let key = self.key(group, &format!("rule-{name}"));
        let owned = name.to_owned();
        let mut select = self.select(group, key.clone(), label).disabled(locked).on_change(
            self.set(group, move |choice, account| {
                choice.set_rule(rule, &owned, Some(account.to_owned()))
            }),
        );
        if !stale {
            select = select.current(account);
        }
        let owned = name.to_owned();
        let clear = self.set(group, move |choice, _| choice.set_rule(rule, &owned, None));
        let remove = Button::icon(Icon::X, t(app, "Remove override for {name}", &named))
            .key(format!("{key}-remove"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .disabled(locked)
            .on_press(move |app, tx| clear(app, "", tx));
        let mark = if rule == Rule::Owner { Icon::Building } else { Icon::FolderGit2 };
        row()
            .key(format!("{key}-row"))
            .w_full()
            .px(12.0)
            .py(8.0)
            .gap(12.0)
            .items_center()
            .child(icon(mark, 14.0).color(c.text_muted))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .shrink()
                    .gap(1.0)
                    .child(text(name.to_owned()).font(font::SMALL).color(c.text).truncate())
                    .children(about),
            )
            .child(select.build(app))
            .child(remove.build(app))
    }
}

/// The chosen project's own login, for a host whose repositories can each use another one.
pub fn project_row(app: &App) -> Option<El> {
    use super::forges::{Setup, setup};
    use t3_ui::SettingsRow;

    let environment = scope::environment(app)?;
    let project = app.get::<Store>().project(&environment, &scope::project(app)?)?;
    let identity = project.repository_identity.as_ref()?;
    let kind = identity.provider.as_deref()?;
    let Setup::Logins(logins) = setup(kind) else { return None };
    let host = identity.canonical_key.split('/').next()?.to_owned();
    let owner = identity.owner.as_deref()?.trim().to_lowercase();
    let name = format!("{owner}/{}", identity.name.as_deref()?.trim().to_lowercase());
    // Nothing is known until the scan answers. After it, a host it no longer lists keeps the row,
    // so a saved login can still be cleared.
    let scan = app.get::<super::SourceControl>().discovery.ready()?;
    if !logins.rules {
        return None;
    }
    let auth = super::provider(scan, kind).map_or(&Value::Null, |provider| &provider["auth"]);
    let hosts = saved(app, &environment, kind).hosts;
    let group = logins::groups(auth, &hosts).into_iter().find(|group| group.host == host);
    let group = group.unwrap_or_else(|| Group { host: host.clone(), ..Group::default() });
    let choice = hosts.get(&host).cloned().unwrap_or_default();
    let rule = choice.repositories.get(&name);
    if group.selectable.len() < 2 && rule.is_none() {
        return None;
    }
    let revealed = is_revealed(app, &reveal_key(kind));
    let saving = super::is_saving(app, kind);
    let view = View { app, environment: &environment, kind, logins, revealed, saving };
    let stale = rule.is_some_and(|account| !group.selectable.contains(account));
    let title = t(app, "{label} account", &[("label", forge_label(kind))]);
    let names = [("repository", &*name), ("owner", &*owner)];
    let about = match (&group.variable, stale) {
        (Some(variable), _) => t(
            app,
            "{variable} is set on the server, so it overrides this choice until it is unset.",
            &[("variable", variable)],
        ),
        (None, true) => {
            t(app, "The chosen login is no longer signed in, so the default account is used.", &[])
        }
        (None, false) => t(
            app,
            "The login pull requests in {repository} are read and written as. Default follows the \
             {owner} owner in Source control settings.",
            &names,
        ),
    };
    let follows = match logins::effective(&group, &choice, &owner).filter(|_| revealed) {
        Some(account) => t(app, "Default ({account})", &[("account", &account)]),
        None => t(app, "Default", &[]),
    };
    let owned = name.clone();
    let base = Select::new("project-login", title.clone())
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .option(ACTIVE, follows);
    let accounts = group.selectable.iter().enumerate();
    let select = accounts
        .fold(base, |select, (index, account)| {
            select.option(account, login(app, revealed, account, index + 1))
        })
        .current(rule.filter(|_| !stale).map_or(ACTIVE, String::as_str))
        .disabled(saving || !choice.enabled)
        .on_change(view.set(&group, move |choice, account| {
            let account = (account != ACTIVE).then(|| account.to_owned());
            choice.set_rule(Rule::Repository, &owned, account);
        }));
    let clear = stale.then(|| {
        let clear = view.set(&group, move |choice, _| {
            choice.set_rule(Rule::Repository, &name, None);
        });
        Button::new(t(app, "Clear override", &[]))
            .key("clear-project-login")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(saving)
            .on_press(move |app, tx| clear(app, "", tx))
            .build(app)
    });
    let key = reveal_key(kind);
    let (mark, said) = match revealed {
        true => (Icon::EyeOff, "Hide {label} accounts"),
        false => (Icon::Eye, "Reveal {label} accounts"),
    };
    let reveal = Button::icon(mark, t(app, said, &[("label", forge_label(kind))]))
        .key("reveal-project-login")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app, _| toggle_revealed(app, &key))
        .build(app);
    let control = row().gap(4.0).items_center().child(reveal).children(clear);
    let row = SettingsRow::new("project-login-row", title).description(about);
    Some(row.control(control.child(select.build(app))).build(app))
}
