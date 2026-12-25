//! The address a project is cloned from, and the folder that clone goes to.

/// The parts of an address that can be written for SSH and for HTTPS.
struct Address<'a> {
    ssh: bool,
    host: &'a str,
    path: &'a str,
}

/// Hosts that answer SSH under another name than HTTPS.
const SSH_NAMES: [(&str, &str); 4] = [
    ("ssh.github.com", "github.com"),
    ("altssh.gitlab.com", "gitlab.com"),
    ("altssh.bitbucket.org", "bitbucket.org"),
    ("ssh.bitbucket.org", "bitbucket.org"),
];

/// None for a local path, and for an address that only works as it is: one with a port, characters
/// the two forms escape differently, or a host whose two forms name repositories differently.
fn parse(url: &str) -> Option<Address<'_>> {
    let (ssh, host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        let ssh = match scheme {
            "ssh" => true,
            "https" | "http" => false,
            _ => return None,
        };
        let (host, path) = rest.split_once('/')?;
        (ssh, host.rsplit_once('@').map_or(host, |(_, host)| host), path)
    } else {
        let (host, path) = url.split_once(':')?;
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        // One letter is a Windows drive.
        if host.len() < 2 || path.starts_with('/') {
            return None;
        }
        (true, host, path)
    };
    let plain = |part: &str, more: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    let azure = ["dev.azure.com", "visualstudio.com"].iter().any(|it| host.ends_with(it));
    (plain(host, ".-") && plain(path, "._-~/") && !azure).then_some(Address { ssh, host, path })
}

/// The address over SSH and over HTTPS, when it can be written both ways.
pub fn both(url: &str) -> Option<[String; 2]> {
    let Address { ssh, host, path } = parse(url)?;
    let lower = host.to_ascii_lowercase();
    let other = if ssh {
        let web = SSH_NAMES.iter().find(|(name, _)| *name == lower).map_or(host, |it| it.1);
        format!("https://{web}/{path}")
    } else {
        let host = if lower == "bitbucket.org" { "ssh.bitbucket.org" } else { host };
        format!("git@{host}:{path}")
    };
    Some(if ssh { [url.to_owned(), other] } else { [other, url.to_owned()] })
}

pub fn is_ssh(url: &str) -> bool {
    parse(url).is_some_and(|it| it.ssh)
}

/// Older servers report the address as configured, with any login in it.
pub fn without_login(url: &str) -> String {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (login, host) = host.rsplit_once('@').unwrap_or(("", host));
    if scheme.contains("ssh") {
        let user = login.split(':').next().filter(|user| !user.is_empty());
        let user = user.map(|user| format!("{user}@")).unwrap_or_default();
        return format!("{scheme}://{user}{host}{path}");
    }
    format!("{scheme}://{host}{}", path.split('?').next().unwrap_or_default())
}

/// Where a clone goes: below the folder new projects go to, by name, or by host and owner as well.
pub fn destination(base: &str, url: &str, by_host: bool) -> String {
    let base = match base.trim() {
        "" => "~/".to_owned(),
        base if base.starts_with(['/', '~', '.', '\\']) || base.get(1..2) == Some(":") => {
            base.to_owned()
        }
        // `Desktop/dev` in settings means a folder at home.
        base => format!("~/{base}"),
    };
    let slash = if base.contains('\\') && !base.contains('/') { '\\' } else { '/' };
    let whole = by_host.then(|| parse(url)).flatten().map(|it| {
        let path = it.path.trim_matches('/');
        format!("{}/{}", it.host, path.strip_suffix(".git").unwrap_or(path))
    });
    let whole = whole.filter(|it| it.split('/').all(|part| !matches!(part, "" | "." | "..")));
    let folder = whole.unwrap_or_else(|| {
        let last = url.trim_end_matches(['/', '\\']).rsplit(['/', '\\', ':']).next();
        let last = last.unwrap_or_default();
        last.strip_suffix(".git").unwrap_or(last).to_owned()
    });
    let folder = if slash == '\\' { folder.replace('/', "\\") } else { folder };
    format!("{}{slash}{folder}", base.trim_end_matches(['/', '\\']))
}

/// The folder below its repository's top that a project opens at, "" at the top itself.
pub fn below(root: Option<&str>, folder: &str) -> String {
    let inside = root.and_then(|root| folder.strip_prefix(root.trim_end_matches(['/', '\\'])));
    let inside = inside.and_then(|rest| rest.strip_prefix(['/', '\\']));
    inside.unwrap_or_default().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_only_rewritten_when_both_forms_mean_the_same() {
        let of = |url| both(url).map(|[ssh, https]| (ssh, https));
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        let (ssh, https) = ("git@github.com:a/b.git", "https://github.com/a/b.git");
        assert_eq!(of(ssh), pair(ssh, https));
        assert_eq!(of(https), pair(ssh, https));
        let port443 = "ssh://git@ssh.github.com/a/b.git";
        assert_eq!(of(port443), pair(port443, https));
        for alone in [
            "https://git.example.com:8443/a/b",
            "https://dev.azure.com/org/project/_git/repo",
            "https://host/a%20b",
            "git@host:/srv/b.git",
            r"C:\code\b",
            "/srv/b.git",
            "file:///srv/b.git",
        ] {
            assert_eq!(of(alone), None, "{alone}");
        }
    }

    #[test]
    fn logins_are_left_behind() {
        assert_eq!(without_login("https://me:p@ss@host/a?token=x"), "https://host/a");
        assert_eq!(without_login("ssh://git:pw@host/a"), "ssh://git@host/a");
        assert_eq!(without_login("git@host:a/b"), "git@host:a/b");
    }

    #[test]
    fn a_clone_goes_below_the_projects_folder() {
        let url = "git@github.com:a/b.git";
        assert_eq!(destination("", url, false), "~/b");
        assert_eq!(destination("Desktop/dev/", url, false), "~/Desktop/dev/b");
        assert_eq!(destination("/srv", url, true), "/srv/github.com/a/b");
        assert_eq!(destination(r"C:\code", url, true), r"C:\code\github.com\a\b");
        assert_eq!(destination("/srv", "file:///x/b.git", true), "/srv/b");
        assert_eq!(below(Some("/srv/app/"), "/srv/app/web/ui"), "web/ui");
        assert_eq!(below(Some("/srv/app"), "/srv/apple"), "");
    }
}
