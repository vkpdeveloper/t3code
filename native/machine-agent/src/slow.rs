//! Readings that are expensive or rarely change: services, containers, dev servers, pending
//! updates, and worktree and cache sizes.

use crate::paths::home;
use crate::protocol::{Cache, Container, DevServer, ServiceState, Services, Worktree};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, UNIX_EPOCH};

fn run(program: &str, args: &[&str]) -> Option<(bool, String)> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    ))
}

pub fn services(watched: &[String]) -> Option<Services> {
    if !cfg!(target_os = "linux") || !Path::new("/run/systemd/system").exists() {
        return None;
    }
    let failed = |user: bool| {
        let mut args = vec!["--failed", "--no-legend", "--plain", "--no-pager"];
        if user {
            args.insert(0, "--user");
        }
        run("systemctl", &args)
            .map(|(_, out)| parse_failed_units(&out))
            .unwrap_or_default()
    };
    let mut failed_units = failed(false);
    failed_units.extend(failed(true));
    let watched = watched
        .iter()
        .map(|unit| {
            // A user unit wins over a system unit of the same name.
            let user = run("systemctl", &["--user", "is-active", unit]);
            match user {
                Some((_, state)) if !matches!(state.trim(), "inactive" | "unknown" | "") => {
                    ServiceState {
                        unit: unit.clone(),
                        scope: "user",
                        state: state.trim().into(),
                    }
                }
                _ => {
                    let state = run("systemctl", &["is-active", unit])
                        .map(|(_, out)| out.trim().to_string())
                        .unwrap_or_else(|| "unknown".into());
                    ServiceState {
                        unit: unit.clone(),
                        scope: "system",
                        state,
                    }
                }
            }
        })
        .collect();
    Some(Services {
        failed_units,
        watched,
    })
}

pub fn parse_failed_units(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|unit| unit.contains('.'))
        .map(String::from)
        .collect()
}

pub fn docker_socket() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/var/run/docker.sock"),
        home().join(".docker/run/docker.sock"),
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(|dir| PathBuf::from(dir).join("docker.sock"))
            .unwrap_or_default(),
    ];
    candidates
        .into_iter()
        .find(|path| UnixStream::connect(path).is_ok())
}

/// Container names and states from the Docker API, or `None` when the socket is not readable.
pub fn containers() -> Option<Vec<Container>> {
    let mut stream = UnixStream::connect(docker_socket()?).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream
        .write_all(b"GET /containers/json?all=1 HTTP/1.0\r\nHost: docker\r\n\r\n")
        .ok()?;
    let mut response = Vec::new();
    stream
        .take(4 * 1024 * 1024)
        .read_to_end(&mut response)
        .ok()?;
    let response = String::from_utf8_lossy(&response);
    let (_, body) = response.split_once("\r\n\r\n")?;
    parse_containers(body)
}

pub fn parse_containers(body: &str) -> Option<Vec<Container>> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    Some(
        value
            .as_array()?
            .iter()
            .filter_map(|container| {
                let name = container["Names"][0].as_str()?.trim_start_matches('/');
                let state = container["State"].as_str()?;
                Some(Container {
                    name: name.into(),
                    state: state.into(),
                })
            })
            .collect(),
    )
}

/// Routes the portless proxy serves, as URLs; `None` when portless is not set up.
pub fn dev_servers() -> Option<Vec<DevServer>> {
    let dir = home().join(".portless");
    let routes = fs::read_to_string(dir.join("routes.json")).ok()?;
    let tld = fs::read_to_string(dir.join("proxy.tld")).ok();
    let port = fs::read_to_string(dir.join("proxy.port")).ok();
    Some(parse_portless_routes(
        &routes,
        tld.as_deref(),
        port.as_deref(),
    ))
}

pub fn parse_portless_routes(
    routes: &str,
    tld: Option<&str>,
    port: Option<&str>,
) -> Vec<DevServer> {
    let Ok(serde_json::Value::Array(routes)) = serde_json::from_str(routes) else {
        return Vec::new();
    };
    let tld = tld.map(str::trim).filter(|tld| !tld.is_empty());
    let port = port
        .and_then(|port| port.trim().parse::<u16>().ok())
        .unwrap_or(443);
    let mut servers: Vec<DevServer> = routes
        .iter()
        .filter_map(|route| route["hostname"].as_str())
        .map(|hostname| {
            let host = match tld {
                Some(tld) if !hostname.contains('.') => format!("{hostname}.{tld}"),
                _ => hostname.to_string(),
            };
            let url = match port {
                443 => format!("https://{host}"),
                80 => format!("http://{host}"),
                port => format!("http://{host}:{port}"),
            };
            let name = tld
                .and_then(|tld| host.strip_suffix(&format!(".{tld}")))
                .unwrap_or(&host)
                .to_string();
            DevServer { name, url }
        })
        .collect();
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    servers.dedup();
    servers
}

/// The package manager command that counts pending updates, if this OS has one we know.
pub fn update_command() -> Option<(&'static str, &'static [&'static str])> {
    if cfg!(target_os = "macos") {
        // `softwareupdate -l` makes softwareupdated fetch the catalog; this reads the result of
        // the system's own background check instead.
        return Some((
            "/usr/bin/defaults",
            &[
                "read",
                "/Library/Preferences/com.apple.SoftwareUpdate",
                "LastRecommendedUpdatesAvailable",
            ],
        ));
    }
    let exists = |path: &str| Path::new(path).exists();
    if exists("/usr/bin/apt") {
        Some(("/usr/bin/apt", &["list", "--upgradable"]))
    } else if exists("/usr/bin/checkupdates") {
        Some(("/usr/bin/checkupdates", &[]))
    } else if exists("/usr/bin/dnf") {
        Some(("/usr/bin/dnf", &["-q", "check-update"]))
    } else {
        None
    }
}

pub fn pending_updates() -> Option<u32> {
    let (program, args) = update_command()?;
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Some(count_pending_updates(program, &text))
}

pub fn count_pending_updates(program: &str, text: &str) -> u32 {
    if program.ends_with("defaults") {
        return text.trim().parse().unwrap_or(0);
    }
    let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let count = if program.ends_with("apt") {
        lines
            .filter(|line| line.contains("[upgradable from:"))
            .count()
    } else if program.ends_with("dnf") {
        // Obsoleting packages follow a header; everything before it is one update per line.
        lines
            .take_while(|line| !line.starts_with("Obsoleting"))
            .count()
    } else {
        lines.count()
    };
    count as u32
}

pub fn default_worktree_roots() -> Vec<PathBuf> {
    vec![home().join(".t3/worktrees")]
}

#[derive(Default)]
struct Usage {
    total: u64,
    unique: u64,
    modified: u64,
    // (device, inode) of multi-link files already counted, so a file linked twice inside the
    // worktree counts once.
    seen: HashSet<(u64, u64)>,
}

fn walk(path: &Path, usage: &mut Usage, targets: &mut Vec<PathBuf>, budget: &mut u64) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        // Walking is the expensive part; a short pause every few thousand entries keeps the
        // agent near idle even on a big tree.
        *budget += 1;
        if (*budget).is_multiple_of(2000) {
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Ok(modified) = metadata.modified() {
            let at = modified
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            usage.modified = usage.modified.max(at);
        }
        if metadata.is_dir() {
            let child = entry.path();
            if entry.file_name() == "target" && path.join("Cargo.toml").exists() {
                targets.push(child.clone());
            }
            walk(&child, usage, targets, budget);
        } else if metadata.is_file() {
            let bytes = metadata.blocks() * 512;
            if metadata.nlink() > 1 {
                if usage.seen.insert((metadata.dev(), metadata.ino())) {
                    usage.total += bytes;
                }
            } else {
                usage.total += bytes;
                usage.unique += bytes;
            }
        }
    }
}

fn directory_bytes(path: &Path) -> u64 {
    let mut usage = Usage::default();
    walk(path, &mut usage, &mut Vec::new(), &mut 0);
    usage.total
}

/// A worktree's size, the bytes only it holds, and the newest change inside it.
pub fn measure_worktree(path: &Path) -> (Worktree, Vec<PathBuf>) {
    let mut usage = Usage::default();
    let mut targets = Vec::new();
    walk(path, &mut usage, &mut targets, &mut 0);
    (
        Worktree {
            path: path.to_string_lossy().into_owned(),
            total_bytes: usage.total,
            unique_bytes: usage.unique,
            modified_at: usage.modified,
        },
        targets,
    )
}

/// Git worktrees up to two levels below each root, such as `<root>/<project>/<worktree>`.
pub fn find_worktrees(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let children = |dir: &Path| -> Vec<PathBuf> {
        fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                    .map(|entry| entry.path())
                    .collect()
            })
            .unwrap_or_default()
    };
    for root in roots {
        for first in children(root) {
            if first.join(".git").exists() {
                found.push(first);
                continue;
            }
            found.extend(
                children(&first)
                    .into_iter()
                    .filter(|second| second.join(".git").exists()),
            );
        }
    }
    found
}

pub fn scan_worktrees(roots: &[PathBuf]) -> (Vec<Worktree>, Vec<Cache>) {
    lower_priority();
    let mut worktrees = Vec::new();
    let mut caches = Vec::new();
    for path in find_worktrees(roots) {
        let (worktree, targets) = measure_worktree(&path);
        worktrees.push(worktree);
        caches.extend(targets.into_iter().map(|target| Cache {
            kind: "cargo-target",
            bytes: directory_bytes(&target),
            path: target.to_string_lossy().into_owned(),
        }));
    }
    let home = home();
    let global = [
        ("bun", home.join(".bun/install/cache")),
        ("pnpm", home.join(".local/share/pnpm/store")),
        ("pnpm", home.join("Library/pnpm/store")),
        ("npm", home.join(".npm/_cacache")),
        ("cargo-registry", home.join(".cargo/registry")),
        ("playwright", home.join(".cache/ms-playwright")),
        ("playwright", home.join("Library/Caches/ms-playwright")),
    ];
    for (kind, path) in global {
        if path.is_dir() {
            caches.push(Cache {
                kind,
                bytes: directory_bytes(&path),
                path: path.to_string_lossy().into_owned(),
            });
        }
    }
    worktrees.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
    caches.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    (worktrees, caches)
}

/// Lowest CPU priority for the calling thread. On Linux `setpriority` with who = 0 affects only
/// the calling thread, so the sampler keeps its normal priority.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        // SAFETY: PRIO_PROCESS (0) with who = 0 targets the calling thread on Linux.
        unsafe {
            setpriority(0, 0, 19);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("machine-agent-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hard_linked_files_count_once_and_are_not_unique() {
        let dir = temp_dir("links");
        let worktree = dir.join("wt");
        fs::create_dir_all(worktree.join("node_modules")).unwrap();
        fs::write(worktree.join(".git"), "gitdir: x").unwrap();
        fs::write(worktree.join("own.txt"), vec![1u8; 8192]).unwrap();
        fs::write(dir.join("store.bin"), vec![2u8; 16384]).unwrap();
        fs::hard_link(dir.join("store.bin"), worktree.join("node_modules/a.bin")).unwrap();
        fs::hard_link(dir.join("store.bin"), worktree.join("node_modules/b.bin")).unwrap();

        let (usage, _) = measure_worktree(&worktree);
        let own = fs::metadata(worktree.join("own.txt")).unwrap().blocks() * 512;
        let linked = fs::metadata(dir.join("store.bin")).unwrap().blocks() * 512;
        let git = fs::metadata(worktree.join(".git")).unwrap().blocks() * 512;
        assert_eq!(usage.unique_bytes, own + git);
        assert_eq!(usage.total_bytes, own + git + linked);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn finds_worktrees_and_cargo_targets() {
        let dir = temp_dir("find");
        fs::create_dir_all(dir.join("t3code/wt-a/native/target/release")).unwrap();
        fs::write(dir.join("t3code/wt-a/.git"), "gitdir: x").unwrap();
        fs::write(dir.join("t3code/wt-a/native/Cargo.toml"), "").unwrap();
        fs::create_dir_all(dir.join("t3code/not-a-worktree")).unwrap();
        fs::create_dir_all(dir.join("solo/.git")).unwrap();

        let mut found = find_worktrees(std::slice::from_ref(&dir));
        found.sort();
        assert_eq!(found, vec![dir.join("solo"), dir.join("t3code/wt-a")]);
        let (_, targets) = measure_worktree(&dir.join("t3code/wt-a"));
        assert_eq!(targets, vec![dir.join("t3code/wt-a/native/target")]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn turns_portless_routes_into_urls() {
        let routes = r#"[{"hostname":"app.dell","port":4100,"pid":1},{"hostname":"docs","port":4200,"pid":2},{"bad":1}]"#;
        assert_eq!(
            parse_portless_routes(routes, Some("dell\n"), None),
            vec![
                DevServer {
                    name: "app".into(),
                    url: "https://app.dell".into()
                },
                DevServer {
                    name: "docs".into(),
                    url: "https://docs.dell".into()
                },
            ]
        );
        assert_eq!(
            parse_portless_routes(routes, Some("dell"), Some("1355"))[0].url,
            "http://app.dell:1355"
        );
        assert!(parse_portless_routes("not json", None, None).is_empty());
    }

    #[test]
    fn parses_failed_units() {
        let text =
            "syncthing.service loaded failed failed Syncthing\nfoo.timer loaded failed failed x\n";
        assert_eq!(
            parse_failed_units(text),
            vec!["syncthing.service", "foo.timer"]
        );
        assert!(parse_failed_units("").is_empty());
    }

    #[test]
    fn parses_docker_containers() {
        let body = r#"[{"Names":["/db"],"State":"running"},{"Names":["/web"],"State":"exited"}]"#;
        let containers = parse_containers(body).unwrap();
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "db");
        assert_eq!(containers[1].state, "exited");
    }

    #[test]
    fn counts_pending_updates_per_package_manager() {
        assert_eq!(
            count_pending_updates(
                "/usr/bin/apt",
                "Listing...\ncurl/stable 8.1 amd64 [upgradable from: 8.0]\n"
            ),
            1
        );
        assert_eq!(
            count_pending_updates("/usr/bin/checkupdates", "a 1 -> 2\nb 1 -> 2\n"),
            2
        );
        assert_eq!(count_pending_updates("/usr/bin/defaults", "2\n"), 2);
        assert_eq!(
            count_pending_updates(
                "/usr/bin/dnf",
                "\nkernel.x86_64 5 baseos\nObsoleting Packages\nx\n"
            ),
            1
        );
    }
}
