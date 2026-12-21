//! Encore-style profile state files for cooperating add-on modules.
//!
//! HanniBomb always publishes its own namespace. It also mirrors the documented
//! Encore API while Encore is not installed/enabled, avoiding two daemons
//! writing the same compatibility files at the same time.

use anyhow::{Context, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

const HANNIBOMB_COMPAT_DIR: &str = "/data/adb/.config/hannibomb";
const ENCORE_COMPAT_DIR: &str = "/data/adb/.config/encore";
const ENCORE_MODULE_DIR: &str = "/data/adb/modules/encore";

fn write_in_place(path: &Path, contents: &str) -> Result<()> {
    let parent = path.parent().context("compatibility file has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;

    // Encore add-ons may register inotify directly on the file. Keep its inode
    // stable and update it in place, matching Encore's truncate-and-write API.
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    file.write_all(contents.as_bytes())
        .with_context(|| format!("write {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("sync {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, contents: &str) -> Result<bool> {
    if fs::read_to_string(path).is_ok_and(|old| old == contents) {
        return Ok(false);
    }
    write_in_place(path, contents)?;
    Ok(true)
}

fn write_pair(dir: &str, profile: u8, gameinfo: &str) -> Result<()> {
    let dir = PathBuf::from(dir);
    // Publish session identity before the profile event; Encore add-ons commonly
    // watch current_profile and read gameinfo after receiving that notification.
    let gameinfo_changed = write_if_changed(&dir.join("gameinfo"), &format!("{gameinfo}\n"))?;
    let profile_path = dir.join("current_profile");
    let profile_content = format!("{profile}\n");
    if gameinfo_changed
        || !fs::read_to_string(&profile_path).is_ok_and(|old| old == profile_content)
    {
        // Re-emit the current profile even if its number is unchanged when the
        // game session changes. This matches Encore's watcher notification flow.
        write_in_place(&profile_path, &profile_content)?;
    }
    Ok(())
}

fn encore_is_active() -> bool {
    let module = Path::new(ENCORE_MODULE_DIR);
    module.is_dir() && !module.join("disable").exists() && !module.join("remove").exists()
}

fn profile_code(mode: crate::core::profile::ProfileMode) -> u8 {
    use crate::core::profile::ProfileMode;
    match mode {
        ProfileMode::Performance | ProfileMode::Fast => 1,
        ProfileMode::Balance => 2,
        ProfileMode::Powersave => 3,
    }
}

pub fn initialize_compat_files() {
    if let Err(error) = write_pair(HANNIBOMB_COMPAT_DIR, 0, "NULL 0 0") {
        tracing::warn!(
            target: "hannibomb::compat",
            "Cannot initialize HanniBomb profile interface: {error:#}"
        );
    }

    if !encore_is_active()
        && let Err(error) = write_pair(ENCORE_COMPAT_DIR, 0, "NULL 0 0")
    {
        tracing::warn!(
            target: "hannibomb::compat",
            "Cannot initialize Encore-compatible profile interface: {error:#}"
        );
    }
}

impl crate::daemon::engine::Daemon {
    pub(crate) fn publish_compat_state(&self, game_active: bool) -> Result<()> {
        let game_active = game_active && self.is_in_game_session();
        let profile = if game_active {
            crate::core::profile::ProfileMode::Performance
        } else {
            self.last
                .profile_mode
                .unwrap_or_else(|| self.default_mode())
        };
        let code = profile_code(profile);
        let gameinfo = if game_active {
            let pkg = self.last.pkg.as_deref().unwrap_or("NULL");
            let pid = self.last.pid.unwrap_or(0);
            let uid = crate::platform::common::procfs::get_process_uid(pid)
                .or_else(|| {
                    self.status_cache
                        .focused_uid()
                        .and_then(|uid| u32::try_from(uid).ok())
                })
                .unwrap_or(0);
            format!("{pkg} {pid} {uid}")
        } else {
            "NULL 0 0".to_owned()
        };

        write_pair(HANNIBOMB_COMPAT_DIR, code, &gameinfo)?;
        if !encore_is_active() {
            write_pair(ENCORE_COMPAT_DIR, code, &gameinfo)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::profile_code;
    use crate::core::profile::ProfileMode;

    #[test]
    fn encore_profile_codes_match_documented_values() {
        assert_eq!(profile_code(ProfileMode::Performance), 1);
        assert_eq!(profile_code(ProfileMode::Fast), 1);
        assert_eq!(profile_code(ProfileMode::Balance), 2);
        assert_eq!(profile_code(ProfileMode::Powersave), 3);
    }
}
