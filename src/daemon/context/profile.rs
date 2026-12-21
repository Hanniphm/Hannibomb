use super::DaemonContext;
use crate::core::profile::ProfileMode;
use crate::core::stats::FpsStats;
use anyhow::{Context, Result, anyhow};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("settings path has no parent"))?;
    std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_file_name(format!(
        "settings.toml.profile.{}.{}.tmp",
        std::process::id(),
        nonce
    ));
    let result: Result<()> = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .with_context(|| format!("create {}", temp.display()))?;
        file.write_all(bytes)
            .with_context(|| format!("write {}", temp.display()))?;
        file.sync_all()
            .with_context(|| format!("sync {}", temp.display()))?;
        std::fs::rename(&temp, path).with_context(|| format!("replace {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Update one string key in a TOML section without reserializing the document.
/// This preserves comments, unknown extension keys, and all unrelated settings.
fn set_toml_string(content: &str, section: &str, key: &str, value: &str) -> String {
    let mut output = Vec::new();
    let mut in_section = false;
    let mut section_seen = false;
    let mut key_written = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section && !key_written {
                output.push(format!("{key} = \"{value}\""));
                key_written = true;
            }
            in_section = trimmed == format!("[{section}]");
            section_seen |= in_section;
            output.push(line.to_string());
            continue;
        }

        if in_section {
            if let Some((found_key, _)) = trimmed.split_once('=') {
                if found_key.trim() == key {
                    output.push(format!("{key} = \"{value}\""));
                    key_written = true;
                    continue;
                }
            }
        }
        output.push(line.to_string());
    }

    if in_section && !key_written {
        output.push(format!("{key} = \"{value}\""));
        key_written = true;
    }
    if !section_seen {
        if !output.is_empty() && !output.last().is_some_and(|line| line.is_empty()) {
            output.push(String::new());
        }
        output.push(format!("[{section}]"));
        output.push(format!("{key} = \"{value}\""));
    }

    let mut result = output.join("\n");
    result.push('\n');
    result
}

/// Persist both profile fields as one daemon-owned transaction. This prevents
/// the app, Quick Settings tile, and daemon from racing separate TOML writes.
fn persist_selected_profile(mode: ProfileMode) -> Result<Option<Vec<u8>>> {
    let path = crate::core::config::settings_path();
    let previous = if path.exists() {
        Some(std::fs::read(&path)?)
    } else {
        None
    };
    let content = match previous.as_deref() {
        Some(raw) => {
            let raw_text = std::str::from_utf8(raw).context("settings.toml is not UTF-8")?;
            let sanitized = crate::core::config::sanitize_toml_content(&path, raw_text);
            sanitized.into_owned()
        }
        None => toml::to_string_pretty(&crate::core::config::Settings::default())
            .context("serialize default settings")?,
    };
    let updated = set_toml_string(&content, "daemon", "default_mode", mode.as_str());
    let updated = set_toml_string(&updated, "fas", "default_mode", mode.as_str());
    atomic_write(&path, updated.as_bytes())?;
    Ok(previous)
}

fn effective_profile(
    requested: ProfileMode,
    game_session: bool,
    screen_awake: bool,
    powersave_requested: bool,
) -> ProfileMode {
    if game_session && screen_awake {
        ProfileMode::Performance
    } else if !screen_awake || powersave_requested {
        ProfileMode::Powersave
    } else {
        requested
    }
}

fn restore_previous_settings(previous: Option<Vec<u8>>) -> Result<()> {
    let path = crate::core::config::settings_path();
    match previous {
        Some(bytes) => atomic_write(&path, &bytes),
        None => {
            if path.exists() {
                std::fs::remove_file(&path)
                    .with_context(|| format!("remove {}", path.display()))?;
            }
            Ok(())
        }
    }
}

impl DaemonContext {
    /// Apply profile mode with concurrency protection.
    pub fn set_profile(&self, mode: ProfileMode) -> Result<String> {
        let _profile_guard = self
            .profile_lock
            .lock()
            .map_err(|_| anyhow!("profile lock poisoned"))?;
        let gov_guard = self.balance_governor.read();
        let balance_gov = gov_guard
            .as_deref()
            .map(|s| s.as_str())
            .unwrap_or("schedutil");

        // Persist the preference before applying it. The daemon owns this
        // write so UI and Quick Settings callers cannot overwrite one another.
        let previous_settings = match persist_selected_profile(mode) {
            Ok(previous) => previous,
            Err(e) => return Ok(format!("ERR SET_PROFILE persist: {e:#}\n")),
        };

        // A user profile selection explicitly supersedes a manually enabled
        // Android Battery Saver. The low-battery latch and live-game priority
        // remain authoritative, so Performance cannot bypass the <15% policy.
        let (game_session, screen_awake) = self
            .current_state
            .read()
            .ok()
            .map(|state| (state.game_session, state.screen_awake))
            .unwrap_or((false, true));
        let game_active = game_session && screen_awake;
        let mut power_policy = self
            .power_policy
            .lock()
            .map_err(|_| anyhow!("power policy lock poisoned"))?;
        let desired_android_saver =
            power_policy.desired_android_saver_for_profile(mode, game_active);
        let saver_sync_ok =
            match crate::platform::binder::set_power_save_mode_enabled(desired_android_saver) {
                Ok(true) => true,
                Ok(false) | Err(_) => crate::platform::binder::is_power_save_mode()
                    .is_ok_and(|actual| actual == desired_android_saver),
            };

        if saver_sync_ok {
            power_policy.on_profile_selected(mode, game_active);
            power_policy.mark_android_saver_command(desired_android_saver);
            // The Binder power-save cache is process-global; invalidate it so
            // the next daemon tick observes the profile-selection command.
            crate::core::system_status::SystemStatusCache::new().invalidate_power_cache();
        } else {
            tracing::warn!(
                target: "hannibomb::power",
                "Profile selection could not synchronize Android Battery Saver (desired={})",
                desired_android_saver
            );
        }

        let respect_battery_saver = std::fs::read_to_string(
            crate::core::config::settings_path(),
        )
        .ok()
        .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
        .and_then(|value| {
            value.get("daemon")
                .and_then(|daemon| daemon.get("respect_battery_saver"))
                .and_then(toml::Value::as_bool)
        })
        .unwrap_or(false);

        let powersave_requested = if saver_sync_ok {
            power_policy.powersave_requested(false, respect_battery_saver)
        } else {
            power_policy.powersave_requested(
                crate::platform::binder::is_power_save_mode().unwrap_or(false),
                respect_battery_saver,
            )
        };
        let effective_mode =
            effective_profile(mode, game_session, screen_awake, powersave_requested);
        drop(power_policy);

        let r = match effective_mode {
            ProfileMode::Performance => crate::core::profile::apply_performance(balance_gov),
            ProfileMode::Balance => crate::core::profile::apply_balance(balance_gov),
            ProfileMode::Powersave => crate::core::profile::apply_powersave(),
            ProfileMode::Fast => crate::core::profile::apply_fast(balance_gov),
        };
        match r {
            Ok(_) => {
                if let Ok(mut m) = self.active_mode.write() {
                    *m = mode;
                }
                Ok(format!(
                    "OK SET_PROFILE {mode:?} (active {effective_mode:?})\n"
                ))
            }
            Err(e) => {
                if let Err(restore_error) = restore_previous_settings(previous_settings) {
                    return Ok(format!(
                        "ERR SET_PROFILE apply: {e:#}; rollback: {restore_error:#}\n"
                    ));
                }
                Ok(format!("ERR SET_PROFILE {e:?}\n"))
            }
        }
    }

    /// Set target FPS on FAS controller if active.
    pub async fn set_fps(&self, fps: u32) {
        if let Some(fas) = &self.fas_controller
            && let Ok(mut guard) =
                tokio::time::timeout(std::time::Duration::from_millis(50), fas.lock()).await
        {
            guard.set_target_fps(fps);
        }
    }

    /// Get current target FPS from FAS controller (or 60 default).
    pub async fn get_fps(&self) -> u32 {
        if let Some(fas) = &self.fas_controller
            && let Ok(guard) =
                tokio::time::timeout(std::time::Duration::from_millis(50), fas.lock()).await
        {
            return guard.get_target_fps();
        }
        60
    }

    /// Drain pending eBPF frames and compute windowed FPS stats from FAS controller.
    pub async fn get_fps_stats_windowed(&self, window_ms: u64) -> Option<FpsStats> {
        let fas = self.fas_controller.as_ref()?;
        let mut guard = match fas.try_lock() {
            Ok(g) => g,
            Err(_) => tokio::time::timeout(std::time::Duration::from_millis(50), fas.lock())
                .await
                .ok()?,
        };
        guard.drain_ebpf_only();
        Some(guard.fps_stats_windowed(window_ms))
    }

    /// Retrieve FPS window stats from FAS controller using default 500 ms window.
    pub async fn get_fps_stats(&self) -> Option<FpsStats> {
        self.get_fps_stats_windowed(500).await
    }

    /// Get current measured and target FPS formatted response.
    pub async fn get_fps_response(&self) -> String {
        let target = self.get_fps().await;
        let is_monitored = self
            .current_state
            .read()
            .ok()
            .map(|s| s.pkg.is_some())
            .unwrap_or(false);
        let measured = if is_monitored {
            self.current_state
                .read()
                .ok()
                .and_then(|s| s.fps)
                .or_else(|| {
                    crate::core::fps::SysfsFpsReader::new()
                        .read()
                        .map(|r| r.fps)
                })
        } else {
            None
        };
        match measured {
            Some(m) => format!("FPS={m:.1} TARGET={target}\n"),
            None => format!("FPS=0 TARGET={target}\n"),
        }
    }

    /// Get display supported refresh rates formatted as JSON array.
    pub fn get_supported_rates(&self) -> String {
        let rates: Vec<u32> = self
            .supported_modes
            .iter()
            .map(|m| m.fps.round() as u32)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        serde_json::to_string(&rates)
            .map(|json| format!("{json}\n"))
            .unwrap_or_else(|e| format!("ERR JSON {e:?}\n"))
    }
}

#[cfg(test)]
mod profile_persistence_tests {
    use super::set_toml_string;

    #[test]
    fn selected_profile_patch_preserves_other_settings_and_comments() {
        let original = r#"# user setting
[daemon]
log_level = "debug"
default_mode = "balance"

[fas]
enabled = true
default_mode = "balance"

[custom]
keep_me = 42
"#;
        let updated = set_toml_string(original, "daemon", "default_mode", "performance");
        let updated = set_toml_string(&updated, "fas", "default_mode", "performance");

        assert!(updated.contains("# user setting"));
        assert!(updated.contains("log_level = \"debug\""));
        assert!(updated.contains("[custom]\nkeep_me = 42"));
        assert_eq!(updated.matches("default_mode = \"performance\"").count(), 2);
        assert!(!updated.contains("default_mode = \"balance\""));
    }

    #[test]
    fn missing_profile_section_is_added_without_dropping_existing_content() {
        let updated = set_toml_string(
            "[daemon]\nlog_level = \"info\"\n",
            "fas",
            "default_mode",
            "fast",
        );
        assert!(updated.contains("[daemon]\nlog_level = \"info\""));
        assert!(updated.contains("[fas]\ndefault_mode = \"fast\""));
    }
}

#[cfg(test)]
mod effective_profile_tests {
    use super::effective_profile;
    use crate::core::profile::ProfileMode;

    #[test]
    fn game_performance_overrides_battery_saver() {
        assert_eq!(
            effective_profile(ProfileMode::Balance, true, true, true),
            ProfileMode::Performance
        );
    }

    #[test]
    fn policy_powersave_overrides_default_outside_games() {
        assert_eq!(
            effective_profile(ProfileMode::Performance, false, true, true),
            ProfileMode::Powersave
        );
    }

    #[test]
    fn screen_off_stays_powersave_even_with_a_stale_game_session() {
        assert_eq!(
            effective_profile(ProfileMode::Performance, true, false, false),
            ProfileMode::Powersave
        );
    }

    #[test]
    fn default_profile_is_used_when_no_power_override_exists() {
        assert_eq!(
            effective_profile(ProfileMode::Fast, false, true, false),
            ProfileMode::Fast
        );
    }
}
