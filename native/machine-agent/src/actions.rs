//! Changes T3 can ask for. Each checks its own rules here, so a confused or compromised caller
//! still cannot reach outside them.

use crate::protocol::Config;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};

pub fn kill_process(pid: u32, start_time_ms: u64) -> Result<(), String> {
    let mut system = System::new();
    let target = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let process = system
        .process(target)
        .ok_or("That process already exited.")?;
    // Start times are whole seconds, so allow one second either way; a reused pid differs by more.
    if (process.start_time() * 1000).abs_diff(start_time_ms) > 1000 {
        return Err("That process already exited.".into());
    }
    if std::process::id() == pid {
        return Err("The agent does not end itself.".into());
    }
    match process.kill_with(Signal::Term) {
        Some(true) => Ok(()),
        _ => Err("Could not end that process.".into()),
    }
}

fn roots(config: &Config) -> Vec<PathBuf> {
    let configured: Vec<PathBuf> = config.worktree_roots.iter().map(PathBuf::from).collect();
    let roots = if configured.is_empty() {
        crate::slow::default_worktree_roots()
    } else {
        configured
    };
    roots
        .into_iter()
        .filter_map(|root| root.canonicalize().ok())
        .collect()
}

/// The canonical path when it sits strictly inside a worktree root.
fn inside_roots(config: &Config, path: &str) -> Result<PathBuf, String> {
    let path = Path::new(path)
        .canonicalize()
        .map_err(|_| "That folder no longer exists.".to_string())?;
    let inside = roots(config)
        .iter()
        .any(|root| path != *root && path.starts_with(root));
    inside
        .then_some(path)
        .ok_or_else(|| "That folder is outside the worktree folders.".into())
}

pub fn delete_worktree(config: &Config, path: &str) -> Result<(), String> {
    let path = inside_roots(config, path)?;
    if !path.join(".git").is_file() {
        return Err("That folder is not a git worktree.".into());
    }
    let git = |args: &[&std::ffi::OsStr]| {
        Command::new("git")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|_| "git is not available.".to_string())
    };
    // Run from the main repository, which owns the worktree list.
    let common = git(&[
        "-C".as_ref(),
        path.as_os_str(),
        "rev-parse".as_ref(),
        "--path-format=absolute".as_ref(),
        "--git-common-dir".as_ref(),
    ])?;
    let common = String::from_utf8_lossy(&common.stdout).trim().to_string();
    if common.is_empty() {
        return Err("That folder is not a git worktree.".into());
    }
    let git_dir = format!("--git-dir={common}");
    let output = git(&[
        git_dir.as_ref(),
        "worktree".as_ref(),
        "remove".as_ref(),
        path.as_os_str(),
    ])?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        Ok(())
    } else if stderr.contains("modified or untracked files") {
        Err("It has uncommitted changes, so git kept it.".into())
    } else {
        Err(stderr.trim().to_string())
    }
}

pub fn clean_target(config: &Config, path: &str) -> Result<(), String> {
    let path = inside_roots(config, path)?;
    let is_cargo_target = path.file_name().is_some_and(|name| name == "target")
        && path
            .parent()
            .is_some_and(|parent| parent.join("Cargo.toml").is_file());
    if !is_cargo_target {
        return Err("That folder is not a Cargo target folder.".into());
    }
    fs::remove_dir_all(&path).map_err(|error| error.to_string())
}

pub fn restart_service(config: &Config, unit: &str) -> Result<(), String> {
    if !config
        .watched_services
        .iter()
        .any(|watched| watched == unit)
    {
        return Err("Only watched services can be restarted.".into());
    }
    let status = Command::new("systemctl")
        .args(["--user", "restart", unit])
        .stdin(Stdio::null())
        .status()
        .map_err(|_| "systemctl is not available.".to_string())?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("{unit} is not a user service or failed to restart."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_paths_outside_the_roots() {
        let root =
            std::env::temp_dir().join(format!("machine-agent-actions-{}", std::process::id()));
        let crate_dir = root.join("project/wt");
        fs::create_dir_all(crate_dir.join("target/debug")).unwrap();
        fs::write(crate_dir.join("Cargo.toml"), "").unwrap();
        let config = Config {
            worktree_roots: vec![root.to_string_lossy().into_owned()],
            watched_services: vec!["syncthing.service".into()],
        };

        assert!(clean_target(&config, "/tmp").is_err());
        assert!(clean_target(&config, &root.to_string_lossy()).is_err());
        assert!(clean_target(&config, &crate_dir.to_string_lossy()).is_err());
        assert!(delete_worktree(&config, &crate_dir.to_string_lossy()).is_err());
        let escape = format!("{}/project/wt/../../..", root.to_string_lossy());
        assert!(clean_target(&config, &escape).is_err());
        clean_target(&config, &crate_dir.join("target").to_string_lossy()).unwrap();
        assert!(!crate_dir.join("target").exists());

        assert!(restart_service(&config, "sshd.service").is_err());
        assert!(kill_process(std::process::id(), 0).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
