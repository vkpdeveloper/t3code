//! Replacing a Mac app with a newer one. The old app stays in a hidden folder beside it until the
//! new one has run for a moment. A small script outlives both and puts the old one back when the
//! new one does not start.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rune_update::tx::BundleTx;

/// macOS can take a while over the first start of an app it has not seen.
#[cfg(target_os = "macos")]
const START_LIMIT_SECONDS: u32 = 120;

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

    /// Called as soon as the program runs. The script gives up on a version that never gets here.
    pub fn mark_started(&self) {
        if self.previous().exists() {
            let _ = fs::write(self.folder.join("started"), std::process::id().to_string());
        }
    }

    /// Called once the app works. Only now the old one goes.
    pub fn settle(&self) -> Ended {
        let ended = if self.folder.join("put-back").exists() {
            Ended::PutBack
        } else if self.previous().exists() {
            // One step, so the script never puts back an app that is half deleted.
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
    fn replace(&self, new: &Path, open: &Path, limit: u32) -> Result<(), String> {
        let mut swap = BundleTx::new(&self.app);
        let error = |error: rune_update::model::UpdateError| explain(&error.to_string());
        swap.acquire_lock(false).map_err(error)?;
        let backup = swap.swap(new).map_err(error)?.backup_path.clone();
        let kept = fs::rename(&backup, self.previous()).map_err(|error| error.to_string());
        if let Err(reason) = kept {
            swap.rollback().map_err(error)?;
            return Err(explain(&reason));
        }
        if let Err(reason) = self.watch(open, limit) {
            fs::rename(self.previous(), &backup).map_err(|error| error.to_string())?;
            swap.rollback().map_err(error)?;
            return Err(reason);
        }
        Ok(())
    }

    fn watch(&self, open: &Path, limit: u32) -> Result<(), String> {
        let mut script = Command::new("/bin/sh");
        script.args(["-c", WATCH, "t3code-update"]).arg(&self.app).arg(&self.folder);
        script.arg(std::process::id().to_string()).arg(limit.to_string()).arg(open);
        script.current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut script, 0);
        script.spawn().map(drop).map_err(|error| error.to_string())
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
        self.replace(&new, Path::new("/usr/bin/open"), START_LIMIT_SECONDS)
    }

    /// Without a known developer, macOS takes every version for an app it has not met.
    #[cfg(target_os = "macos")]
    pub fn is_unknown_to_system(&self) -> bool {
        rune_update::macos::bundle::bundle_info(&self.app).is_ok_and(|info| info.team.is_none())
    }
}

/// app, its update folder, the pid of the old app, seconds to start, and what opens an app
const WATCH: &str = r#"
app=$1 folder=$2 pid=$3 limit=$4 open=$5
old=$folder/previous.app
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
waited=0
while [ -d "$old" ]; do
  if [ -s "$folder/started" ]; then
    kill -0 "$(cat "$folder/started")" 2>/dev/null || break
  else
    waited=$((waited + 1))
    [ "$waited" -gt "$limit" ] && break
  fi
  sleep 1
done
[ -d "$old" ] || exit 0
mv "$app" "$folder/failed.app" || exit 1
mv "$old" "$app" || { mv "$folder/failed.app" "$app"; exit 1; }
: > "$folder/put-back"
"$open" "$app"
"#;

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
    use std::time::Duration;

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
        fake(&bundle.app, "1", &format!("echo 1 >> '{}/opened'", root.display()));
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

        /// The script as `watch` starts it, after an old process that is gone.
        fn watch_after_quit(&self) -> std::process::Child {
            let mut gone = Command::new("true").spawn().unwrap();
            gone.wait().unwrap();
            let mut script = Command::new("/bin/sh");
            script.args(["-c", WATCH, "test"]).arg(&self.bundle.app).arg(&self.bundle.folder);
            script.args([gone.id().to_string(), "1".into()]).arg(&self.open).spawn().unwrap()
        }

        /// Swaps without the script, which would wait for the test itself to end.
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
        bundle.replace(&place.new_app(), &place.open, 1).unwrap();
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
        assert!(place.watch_after_quit().wait().unwrap().success());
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
        let mut new = Command::new("sleep").arg("2").spawn().unwrap();
        fs::write(bundle.folder.join("started"), new.id().to_string()).unwrap();
        let mut script = place.watch_after_quit();
        new.wait().unwrap();
        assert!(script.wait().unwrap().success());
        assert_eq!(version(&bundle.app), "1");
    }

    #[test]
    fn the_script_ends_without_a_change_when_the_new_app_works() {
        let place = place("script ends", "true");
        let bundle = &place.bundle;
        place.swap();
        let mut script = place.watch_after_quit();
        bundle.mark_started();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(bundle.settle(), Ended::Updated);
        assert!(script.wait().unwrap().success());
        assert_eq!(version(&bundle.app), "2");
        assert!(!place.root.join("opened").exists());
    }

    #[test]
    fn a_failure_half_way_leaves_the_app_as_it_was() {
        let place = place("half way", "true");
        let bundle = &place.bundle;
        // The new app is already in place when keeping the old one fails.
        fs::create_dir_all(bundle.previous().join("in the way")).unwrap();
        assert!(bundle.replace(&place.new_app(), &place.open, 1).is_err());
        assert_eq!(version(&bundle.app), "1");
        // Nothing to swap in.
        assert!(bundle.replace(&place.root.join("missing.app"), &place.open, 1).is_err());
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
