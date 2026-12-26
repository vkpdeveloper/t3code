//! Replacing a Mac app with a newer one. The old app stays in a hidden folder beside it until the
//! new one has run for a moment. A helper outlives both and puts the old one back when the
//! new one does not start.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use rune_update::linux::receipt::pid_alive;
#[cfg(target_os = "macos")]
use rune_update::macos::receipt::pid_alive;
use rune_update::tx::BundleTx;

/// macOS can take a while over the first start of an app it has not seen.
#[cfg(target_os = "macos")]
const READY_LIMIT: Duration = Duration::from_secs(10 * 60);

/// The app and the folder beside it that its updates go through. Both are on one disk, so an app
/// moves between them in one step.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bundle {
    pub app: PathBuf,
    folder: PathBuf,
}

/// How the last update ended, for the app that runs after it.
#[derive(Debug, PartialEq)]
pub(super) enum Ended {
    Nothing,
    /// This is the new version.
    Updated,
    /// The new version did not start, so this is the old one again.
    PutBack,
}

impl Bundle {
    pub fn at(app: PathBuf) -> Option<Self> {
        let name = app.file_name()?.to_str()?;
        name.ends_with(".app").then(|| {
            let folder = app.with_file_name(format!(".{name}.update"));
            Self { app: app.clone(), folder }
        })
    }

    /// The one this program is in.
    #[cfg(target_os = "macos")]
    pub fn own() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let contents = exe.parent()?.parent()?;
        if !contents.ends_with("Contents") {
            return None;
        }
        Self::at(contents.parent()?.to_path_buf())
    }

    fn previous(&self) -> PathBuf {
        self.folder.join("previous.app")
    }

    /// Where a download goes. Nothing in the folder is needed by then.
    pub fn staging(&self) -> Result<PathBuf, String> {
        let _ = fs::remove_dir_all(&self.folder);
        fs::create_dir_all(&self.folder).map_err(|error| explain(&error.to_string()))?;
        Ok(self.folder.join("update.zip"))
    }

    /// Why this app cannot be replaced where it is.
    pub fn refusal(&self) -> Option<&'static str> {
        let folder = self.app.parent()?;
        let script = "test -w \"$1\" && test -w \"$2\"";
        let mut check = Command::new("/bin/sh");
        check.args(["-c", script, "sh"]).arg(folder).arg(&self.app);
        refusal(&self.app, check.status().is_ok_and(|status| status.success()))
    }

    /// Called as soon as the program runs. The helper watches this process until it settles.
    pub fn mark_started(&self) {
        if self.previous().exists() {
            let temp = self.folder.join("starting");
            if fs::write(&temp, std::process::id().to_string()).is_ok() {
                let _ = fs::rename(temp, self.folder.join("started"));
            }
        }
    }

    /// Called once the app works. Only now the old one goes.
    pub fn settle(&self) -> Ended {
        let ended = if self.folder.join("put-back").exists() {
            Ended::PutBack
        } else if self.previous().exists() {
            // One step, so the helper never puts back an app that is half deleted.
            if fs::rename(self.previous(), self.folder.join("old.app")).is_err() {
                return Ended::Nothing;
            }
            Ended::Updated
        } else {
            Ended::Nothing
        };
        let _ = fs::remove_dir_all(&self.folder);
        ended
    }

    /// Swaps `new` in while this app still runs. On an error the app is what it was.
    fn replace(&self, new: &Path) -> Result<(), String> {
        let mut swap = BundleTx::new(&self.app);
        let error = |error: rune_update::model::UpdateError| explain(&error.to_string());
        swap.acquire_lock(false).map_err(error)?;
        let backup = swap.swap(new).map_err(error)?.backup_path.clone();
        let kept = fs::rename(&backup, self.previous()).map_err(|error| error.to_string());
        if let Err(reason) = kept {
            swap.rollback().map_err(error)?;
            return Err(explain(&reason));
        }
        if let Err(reason) = self.spawn_watchdog() {
            fs::rename(self.previous(), &backup).map_err(|error| error.to_string())?;
            swap.rollback().map_err(error)?;
            return Err(reason);
        }
        Ok(())
    }

    fn spawn_watchdog(&self) -> Result<(), String> {
        use std::os::unix::process::CommandExt;

        Command::new(self.previous().join("Contents/MacOS/t3code"))
            .arg("--watch-update")
            .arg(&self.app)
            .arg(std::process::id().to_string())
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(drop)
            .map_err(|error| error.to_string())
    }

    fn started(&self) -> Option<u32> {
        fs::read_to_string(self.folder.join("started")).ok()?.parse().ok()
    }

    fn watch(&self, limit: Duration, open: &Path) -> std::io::Result<()> {
        let start = Instant::now();
        while self.previous().exists() {
            let started = self.started();
            if started.is_some_and(|pid| !pid_alive(pid)) {
                break;
            }
            if start.elapsed() >= limit {
                if started.is_some() {
                    // Let a slow launch settle. Only recover if it exits without doing so.
                    return fs::write(self.folder.join("overdue"), "");
                }
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        if self.previous().exists() {
            self.restore()?;
            Command::new(open).arg(&self.app).status()?;
        }
        Ok(())
    }

    fn overdue(&self) -> bool {
        self.folder.join("overdue").exists()
            && self.previous().exists()
            && self.started().is_some_and(|pid| !pid_alive(pid))
    }

    fn restore(&self) -> std::io::Result<()> {
        // Claim the backup before settle can delete it. The live path always holds a complete app.
        let old = self.folder.join("restore.app");
        fs::rename(self.previous(), &old)?;
        #[cfg(target_os = "macos")]
        let exchanged = rune_update::tx::macos::renamex_swap(&old, &self.app);
        #[cfg(target_os = "linux")]
        let exchanged =
            rune_update::tx::linux::swap(&self.app, &old).map(drop).map_err(std::io::Error::other);
        if let Err(error) = exchanged {
            fs::rename(old, self.previous())?;
            return Err(error);
        }
        fs::write(self.folder.join("put-back"), "")
    }

    /// Unpacks a verified download, checks that it is this app, and swaps it in.
    #[cfg(target_os = "macos")]
    pub fn install(&self, zip: &Path, version: &str) -> Result<(), String> {
        use rune_update::macos::bundle::{bundle_info, find_app_bundle, unpack_zip, verify_bundle};
        use rune_update::trust::MacTeamPolicy;

        if let Some(refusal) = self.refusal() {
            return Err(refusal.into());
        }
        let unpacked = self.folder.join("new");
        let _ = fs::remove_dir_all(&unpacked);
        fs::create_dir_all(&unpacked).map_err(|error| explain(&error.to_string()))?;
        unpack_zip(zip, &unpacked)?;
        let new = find_app_bundle(&unpacked)?;
        // An app signed by a known developer is only replaced by one from the same developer.
        // Without that, the checksum in the release is all there is to go by.
        let own = bundle_info(&self.app)?;
        let team = own.team.map_or(MacTeamPolicy::Disabled, MacTeamPolicy::TeamId);
        verify_bundle(&new, &own.id, &team, false)?;
        if bundle_info(&new)?.version != version {
            return Err("The download is another version than the release says.".into());
        }
        // Marked as downloaded, an app without a known developer would not open.
        let quarantine = ["-dr", "com.apple.quarantine"];
        let _ = Command::new("/usr/bin/xattr").args(quarantine).arg(&new).output();
        self.replace(&new)
    }

    /// Without a known developer, macOS takes every version for an app it has not met.
    #[cfg(target_os = "macos")]
    pub fn is_unknown_to_system(&self) -> bool {
        rune_update::macos::bundle::bundle_info(&self.app).is_ok_and(|info| info.team.is_none())
    }
}

/// The helper must run before single-instance handling hands off to the running app.
#[cfg(target_os = "macos")]
pub(crate) fn before_launch() {
    use std::os::unix::process::CommandExt;

    let Some(own) = Bundle::own() else { return };
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--watch-update")) {
        let target = args.next().and_then(|path| Bundle::at(path.into()));
        let parent = args.next().and_then(|pid| pid.to_str()?.parse().ok());
        if let (Some(bundle), Some(pid)) = (target, parent)
            && bundle.previous() == own.app
        {
            let start = Instant::now();
            while pid_alive(pid) {
                if start.elapsed() >= READY_LIMIT {
                    std::process::exit(1);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let result = bundle.watch(READY_LIMIT, Path::new("/usr/bin/open"));
            std::process::exit(i32::from(result.is_err()));
        }
        std::process::exit(1);
    }
    if own.overdue() && own.restore().is_ok() {
        let _ = Command::new(own.app.join("Contents/MacOS/t3code"))
            .args(std::env::args_os().skip(1))
            .exec();
        std::process::exit(1);
    }
}

fn refusal(app: &Path, can_write: bool) -> Option<&'static str> {
    if app.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Some(
            "macOS runs this copy from a temporary place. Quit T3 Code, move it to your Applications folder and open it there to get updates.",
        );
    }
    match can_write {
        true => None,
        false if app.starts_with("/Volumes") => Some(
            "This copy runs from a disk image. Move T3 Code to your Applications folder and open it there to get updates.",
        ),
        false => Some(
            "T3 Code can\u{2019}t change the folder it is in. Download the new version and replace this copy yourself.",
        ),
    }
}

/// macOS keeps apps from changing other apps, and can take an update for that.
fn explain(reason: &str) -> String {
    if reason.contains("not permitted") {
        return "macOS did not let T3 Code replace itself. Allow it in System Settings, Privacy & Security, App Management, then try again.".into();
    }
    reason.to_owned()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn fake(app: &Path, version: &str, program: &str) {
        let dir = app.join("Contents/MacOS");
        fs::create_dir_all(&dir).unwrap();
        fs::write(app.join("Contents/version"), version).unwrap();
        write_program(&dir.join("t3code"), program);
    }

    fn write_program(path: &Path, text: &str) {
        fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn version(app: &Path) -> String {
        fs::read_to_string(app.join("Contents/version")).unwrap_or_default()
    }

    struct Place {
        bundle: Bundle,
        root: PathBuf,
        open: PathBuf,
    }

    /// Version 1 installed and version 2 unpacked.
    fn place(name: &str, new_program: &str) -> Place {
        let root = std::env::temp_dir().join(format!("t3 bundle {name} {}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bundle = Bundle::at(root.join("T3 Code.app")).unwrap();
        fake(
            &bundle.app,
            "1",
            &format!(
                "[ \"$1\" = --watch-update ] && exit 0; echo 1 >> '{}/opened'",
                root.display()
            ),
        );
        bundle.staging().unwrap();
        fake(&bundle.folder.join("new/T3 Code.app"), "2", new_program);
        let open = root.join("open");
        write_program(&open, "\"$1/Contents/MacOS/t3code\"");
        Place { bundle, root, open }
    }

    impl Place {
        fn new_app(&self) -> PathBuf {
            self.bundle.folder.join("new/T3 Code.app")
        }

        /// Swaps without the helper, which would wait for the test itself to end.
        fn swap(&self) {
            let mut swap = BundleTx::new(&self.bundle.app);
            swap.acquire_lock(false).unwrap();
            let backup = swap.swap(&self.new_app()).unwrap().backup_path.clone();
            fs::rename(backup, self.bundle.previous()).unwrap();
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_old_app_goes_only_once_the_new_one_works() {
        let place = place("works", "true");
        let bundle = &place.bundle;
        bundle.replace(&place.new_app()).unwrap();
        assert_eq!((version(&bundle.app), version(&bundle.previous())), ("2".into(), "1".into()));
        bundle.mark_started();
        assert_eq!(bundle.settle(), Ended::Updated);
        assert_eq!(version(&bundle.app), "2");
        assert!(!bundle.folder.exists());
        assert_eq!(bundle.settle(), Ended::Nothing);
    }

    #[test]
    fn a_new_app_that_does_not_start_makes_way_for_the_old_one() {
        let place = place("does not start", "exit 1");
        let bundle = &place.bundle;
        place.swap();
        assert_eq!(version(&bundle.app), "2");
        bundle.watch(Duration::ZERO, &place.open).unwrap();
        assert_eq!(version(&bundle.app), "1");
        assert_eq!(fs::read_to_string(place.root.join("opened")).unwrap(), "1\n");
        assert_eq!(bundle.settle(), Ended::PutBack);
        assert!(!bundle.folder.exists());
    }

    #[test]
    fn a_new_app_that_dies_right_after_it_started_makes_way_too() {
        let place = place("dies", "true");
        let bundle = &place.bundle;
        place.swap();
        let mut new = Command::new("true").spawn().unwrap();
        fs::write(bundle.folder.join("started"), new.id().to_string()).unwrap();
        new.wait().unwrap();
        bundle.watch(Duration::ZERO, &place.open).unwrap();
        assert_eq!(version(&bundle.app), "1");
    }

    #[test]
    fn an_overdue_app_is_only_restored_once_it_has_exited() {
        let place = place("overdue", "true");
        let bundle = &place.bundle;
        place.swap();
        bundle.mark_started();
        bundle.watch(Duration::ZERO, &place.open).unwrap();
        assert!(!bundle.overdue());
        assert_eq!(version(&bundle.app), "2");
        let mut gone = Command::new("true").spawn().unwrap();
        gone.wait().unwrap();
        fs::write(bundle.folder.join("started"), gone.id().to_string()).unwrap();
        assert!(bundle.overdue());
        bundle.restore().unwrap();
        assert_eq!(version(&bundle.app), "1");
        assert_eq!(bundle.settle(), Ended::PutBack);
    }

    #[test]
    fn a_slow_launch_can_still_settle_after_the_deadline() {
        let place = place("ready", "true");
        let bundle = &place.bundle;
        place.swap();
        bundle.mark_started();
        bundle.watch(Duration::ZERO, &place.open).unwrap();
        assert_eq!(bundle.settle(), Ended::Updated);
        assert!(!bundle.overdue());
        assert_eq!(version(&bundle.app), "2");
        assert!(!place.root.join("opened").exists());
    }

    #[test]
    fn a_failure_half_way_leaves_the_app_as_it_was() {
        let place = place("half way", "true");
        let bundle = &place.bundle;
        // The new app is already in place when keeping the old one fails.
        fs::create_dir_all(bundle.previous().join("in the way")).unwrap();
        assert!(bundle.replace(&place.new_app()).is_err());
        assert_eq!(version(&bundle.app), "1");
        // Nothing to swap in.
        assert!(bundle.replace(&place.root.join("missing.app")).is_err());
        assert_eq!(version(&bundle.app), "1");
    }

    #[test]
    fn it_refuses_where_it_cannot_replace_itself() {
        let translocated = "/private/var/folders/x/AppTranslocation/1-2/d/T3 Code.app";
        assert!(refusal(Path::new(translocated), true).unwrap().contains("temporary place"));
        let image = Path::new("/Volumes/T3 Code 1.0.0/T3 Code.app");
        assert!(refusal(image, false).unwrap().contains("disk image"));
        // Another disk one can write to is fine.
        assert_eq!(refusal(image, true), None);
        assert!(refusal(Path::new("/Applications/T3 Code.app"), false).is_some());

        let place = place("refuses", "true");
        assert_eq!(place.bundle.refusal(), None);
        fs::set_permissions(&place.root, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(place.bundle.refusal().is_some());
        fs::set_permissions(&place.root, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
