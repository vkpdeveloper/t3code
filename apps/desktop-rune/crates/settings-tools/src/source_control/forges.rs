//! What each code host needs to be set up, as its settings show it.

use std::fmt::Write;

/// The access an API token needs to reach every repository of a Bitbucket account.
const BITBUCKET_SCOPES: [&str; 9] = [
    "read:user:bitbucket",
    "read:workspace:bitbucket",
    "read:repository:bitbucket",
    "write:repository:bitbucket",
    "admin:repository:bitbucket",
    "read:pullrequest:bitbucket",
    "write:pullrequest:bitbucket",
    "read:pipeline:bitbucket",
    "write:pipeline:bitbucket",
];

pub enum Setup {
    None,
    Logins(&'static Logins),
    Fields(&'static [Field]),
}

/// A host with a command line tool, whose logins and tokens are kept per hostname.
pub struct Logins {
    pub cli: &'static str,
    pub cli_label: &'static str,
    pub login_command: &'static str,
    pub variable: &'static str,
    pub access: &'static str,
    pub public_host: &'static str,
    token_page: &'static str,
    /// Owners and repositories can use another login than the rest of their host.
    pub rules: bool,
    pub app: Option<&'static SignInApp>,
}

impl Logins {
    pub fn token_page(&self, host: &str) -> String {
        format!("https://{host}/{}", self.token_page)
    }
}

pub struct SignInApp {
    pub name: &'static str,
    pub host: &'static str,
    pub install_page: &'static str,
    pub revoke_page: &'static str,
}

type HelpLink = (&'static str, fn() -> String);

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub placeholder: &'static str,
    pub secret: bool,
    /// A label and the page it opens.
    pub link: Option<HelpLink>,
}

static GITHUB: Logins = Logins {
    cli: "gh",
    cli_label: "GitHub CLI",
    login_command: "gh auth login",
    variable: "GH_TOKEN",
    access: "read and write access to pull requests and contents",
    public_host: "github.com",
    token_page: "settings/personal-access-tokens/new",
    rules: true,
    app: Some(&SignInApp {
        name: "T3 Code for GitHub",
        host: "github.com",
        install_page: "https://github.com/apps/t3-code-for-github/installations/new",
        revoke_page: "https://github.com/settings/apps/authorizations",
    }),
};

static TANSTACK: Logins = Logins {
    cli: "src",
    cli_label: "TanStack Source CLI",
    login_command: "src auth login --web",
    variable: "SRC_TOKEN",
    access: "read and write access to repositories, issues and pull requests",
    public_host: "source.tanstack.com",
    token_page: "settings/tokens",
    rules: false,
    app: None,
};

static BITBUCKET: [Field; 3] = [
    Field {
        key: "accessToken",
        label: "Access token",
        description: "Scoped to one repository, project, or workspace. Create it in that item's \
                      Bitbucket settings.",
        placeholder: "",
        secret: true,
        link: None,
    },
    Field {
        key: "email",
        label: "Atlassian account email",
        description: "With an API token instead of an access token.",
        placeholder: "you@example.com",
        secret: false,
        link: None,
    },
    Field {
        key: "apiToken",
        label: "API token",
        description: "Reaches every repository your Atlassian account can.",
        placeholder: "",
        secret: true,
        link: Some(("Create an API token", bitbucket_token_page)),
    },
];

static BITBUCKET_DATA_CENTER: [Field; 2] = [
    Field {
        key: "serverUrl",
        label: "Server URL",
        description: "The address you open Bitbucket at, including any path below the host.",
        placeholder: "https://bitbucket.example.com",
        secret: false,
        link: None,
    },
    Field {
        key: "accessToken",
        label: "HTTP access token",
        description: "Create it in Bitbucket under Manage account \u{2192} HTTP access tokens, \
                      with write access to repositories.",
        placeholder: "",
        secret: true,
        link: None,
    },
];

static GITCAFE: [Field; 1] = [Field {
    key: "token",
    label: "Token",
    description: "A git.cafe token, used before CAFE_TOKEN and the cafe login, so GitCafe works \
                  without the CLI signed in.",
    placeholder: "",
    secret: true,
    link: None,
}];

fn bitbucket_token_page() -> String {
    let scopes = format!("[\"{}\"]", BITBUCKET_SCOPES.join("\",\""));
    let mut page = "https://id.atlassian.com/manage-profile/security/api-tokens?autofillToken=\
                    &appId=bitbucket&selectedScopes="
        .to_owned();
    for byte in scopes.bytes() {
        if byte.is_ascii_alphanumeric() {
            page.push(byte.into());
        } else {
            let _ = write!(page, "%{byte:02X}");
        }
    }
    page + "&expiryDays=30"
}

pub fn setup(kind: &str) -> Setup {
    match kind {
        "github" => Setup::Logins(&GITHUB),
        "tanstack-source" => Setup::Logins(&TANSTACK),
        "bitbucket" => Setup::Fields(&BITBUCKET),
        "bitbucket-data-center" => Setup::Fields(&BITBUCKET_DATA_CENTER),
        "gitcafe" => Setup::Fields(&GITCAFE),
        _ => Setup::None,
    }
}

pub fn forge_label(kind: &str) -> &str {
    match kind {
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "bitbucket" => "Bitbucket",
        "bitbucket-data-center" => "Bitbucket Data Center",
        "forgejo" => "Forgejo",
        "azure-devops" => "Azure DevOps",
        "gitcafe" => "GitCafe",
        "tanstack-source" => "TanStack Source",
        "cursor-origin" => "Cursor Origin",
        kind => kind,
    }
}

/// The hosts this app can set up, with a name that outlives the scan it came from.
pub fn known(kind: &str) -> Option<&'static str> {
    let known = ["github", "tanstack-source", "bitbucket", "bitbucket-data-center", "gitcafe"];
    known.into_iter().find(|known| *known == kind)
}
