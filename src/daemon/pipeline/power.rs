//! Unified profile / Android Battery Saver policy.
//!
//! A live game temporarily owns the power state and always requests Performance.
//! Outside games, manual Android Battery Saver or charge below 15% requests
//! Powersave. The 15% boundary is hysteretic: exactly 15% preserves the prior
//! low-battery state, while a reading above 15% clears the automatic request.

use crate::core::profile::ProfileMode;
use std::fs;
use std::path::PathBuf;

pub const LOW_BATTERY_THRESHOLD: u8 = 15;
const STATE_PATH: &str = "/data/adb/.config/hannibomb/power_policy.state";

#[derive(Debug, Clone)]
pub struct PowerPolicyController {
    manual_saver_requested: bool,
    auto_saver_active: bool,
    low_battery_active: bool,
    initialized: bool,
    game_override_active: bool,
    last_android_saver_command: Option<bool>,
    state_path: PathBuf,
}

impl Default for PowerPolicyController {
    fn default() -> Self {
        Self::load()
    }
}

impl PowerPolicyController {
    pub fn load() -> Self {
        Self::load_from(PathBuf::from(STATE_PATH))
    }

    fn load_from(state_path: PathBuf) -> Self {
        let mut state = Self {
            manual_saver_requested: false,
            auto_saver_active: false,
            low_battery_active: false,
            initialized: false,
            game_override_active: false,
            last_android_saver_command: None,
            state_path,
        };

        if let Ok(raw) = fs::read_to_string(&state.state_path) {
            let mut version_ok = false;
            for line in raw.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let enabled = value.trim() == "1";
                match key.trim() {
                    "version" => version_ok = line.trim() == "version=1",
                    "manual_saver_requested" => state.manual_saver_requested = enabled,
                    "auto_saver_active" => state.auto_saver_active = enabled,
                    "low_battery_active" => state.low_battery_active = enabled,
                    _ => {}
                }
            }
            state.initialized = version_ok;
        }

        state
    }

    /// Update the automatic low-battery latch. Unknown readings never cause a
    /// profile transition; exactly 15% retains the previous state.
    pub fn update_battery_level(&mut self, level: Option<u8>) -> bool {
        let previous = self.low_battery_active;
        if let Some(level) = level {
            if level < LOW_BATTERY_THRESHOLD {
                self.low_battery_active = true;
            } else if level > LOW_BATTERY_THRESHOLD {
                self.low_battery_active = false;
            }
        }

        if previous != self.low_battery_active && self.initialized {
            self.persist();
        }
        self.low_battery_active
    }

    /// Whether the current profile policy should select Powersave.
    pub fn powersave_requested(
        &self,
        android_saver_observed: bool,
        respect_battery_saver: bool,
    ) -> bool {
        (respect_battery_saver && android_saver_observed)
            || self.manual_saver_requested
            || self.low_battery_active
    }

    /// Resolve Android Saver state requested by an explicit profile selection.
    /// A live game suspends the OS Saver; low battery remains authoritative otherwise.
    pub fn desired_android_saver_for_profile(&self, mode: ProfileMode, game_active: bool) -> bool {
        !game_active && (mode == ProfileMode::Powersave || self.low_battery_active)
    }

    /// Commit a profile selection after Android accepted the matching Saver state.
    /// This clears a stale manual Android-Saver request when a non-Powersave profile
    /// is selected, while preserving the low-battery latch and game override.
    pub fn on_profile_selected(&mut self, mode: ProfileMode, game_active: bool) {
        self.manual_saver_requested = mode == ProfileMode::Powersave;
        self.auto_saver_active = self.low_battery_active;
        self.game_override_active = game_active;
        self.persist();
    }

    /// Reconcile Android's Battery Saver with HanniBomb's effective state.
    /// Returns `Some(value)` only when a Binder write is needed.
    pub fn reconcile_android_saver(
        &mut self,
        game_active: bool,
        android_saver_observed: bool,
    ) -> Option<bool> {
        if !self.initialized {
            // On first install, classify an already-enabled saver as automatic
            // when the battery is already below our threshold. Otherwise keep
            // it as a manual user request. The OS API exposes only the effective
            // state, not whether the user or Android's own threshold enabled it.
            self.manual_saver_requested = android_saver_observed && !self.low_battery_active;
            self.auto_saver_active = android_saver_observed && self.low_battery_active;
            self.initialized = true;
        }

        if self.last_android_saver_command == Some(android_saver_observed) {
            self.last_android_saver_command = None;
        }
        let command_pending = self.last_android_saver_command.is_some();

        let desired = if game_active {
            if self.game_override_active && !command_pending && android_saver_observed {
                // Saver was turned on externally while a game already owned
                // the state. Remember the request, then suspend it for gaming.
                self.manual_saver_requested = true;
            } else if !self.game_override_active && !command_pending && !self.auto_saver_active {
                // Capture a manual request that was active immediately before
                // game entry so it can be restored when the game exits.
                self.manual_saver_requested = android_saver_observed;
            }

            if self.low_battery_active && !self.manual_saver_requested {
                self.auto_saver_active = true;
            }
            self.game_override_active = true;
            false
        } else {
            let exiting_game = self.game_override_active;
            if !exiting_game && !command_pending && !self.auto_saver_active {
                // Outside a game, Android's current state is the authoritative
                // manual toggle. Ignore stale reads while our own Binder write
                // is still propagating through the status cache.
                self.manual_saver_requested = android_saver_observed;
            }

            if self.low_battery_active && !self.manual_saver_requested {
                self.auto_saver_active = true;
            }
            if !self.low_battery_active {
                self.auto_saver_active = false;
            }
            self.game_override_active = false;
            self.manual_saver_requested || self.low_battery_active
        };

        self.persist();
        if android_saver_observed != desired && self.last_android_saver_command != Some(desired) {
            Some(desired)
        } else {
            None
        }
    }

    /// Mark the requested Binder state as pending until a subsequent power
    /// query confirms it. This prevents stale cached reads from being mistaken
    /// for a manual user toggle.
    pub fn mark_android_saver_command(&mut self, enabled: bool) {
        self.last_android_saver_command = Some(enabled);
        self.persist();
    }

    fn persist(&self) {
        let content = format!(
            "version=1\nmanual_saver_requested={}\nauto_saver_active={}\nlow_battery_active={}\n",
            u8::from(self.manual_saver_requested),
            u8::from(self.auto_saver_active),
            u8::from(self.low_battery_active),
        );
        if fs::read_to_string(&self.state_path).is_ok_and(|old| old == content) {
            return;
        }

        let Some(parent) = self.state_path.parent() else {
            return;
        };
        if fs::create_dir_all(parent).is_err() {
            return;
        }

        let tmp = self
            .state_path
            .with_file_name(format!(".power_policy.{}.tmp", std::process::id()));
        if fs::write(&tmp, content.as_bytes()).is_err() {
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        }
        if fs::rename(&tmp, &self.state_path).is_err() {
            let _ = fs::remove_file(&tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PowerPolicyController;
    use tempfile::tempdir;

    fn controller() -> PowerPolicyController {
        let dir = tempdir().unwrap();
        // Use a deterministic path that remains valid for the controller's lifetime.
        let path = dir.keep().join("power_policy.state");
        PowerPolicyController::load_from(path)
    }

    #[test]
    fn low_battery_uses_strict_less_than_fifteen_and_holds_at_fifteen() {
        let mut state = controller();
        assert!(!state.update_battery_level(Some(16)));
        assert!(state.update_battery_level(Some(14)));
        assert!(state.update_battery_level(Some(15)));
        assert!(!state.update_battery_level(Some(16)));
        assert!(!state.update_battery_level(None));
    }

    #[test]
    fn low_battery_enables_android_saver_and_recovery_disables_only_automatic_saver() {
        let mut state = controller();
        state.update_battery_level(Some(14));
        assert_eq!(state.reconcile_android_saver(false, false), Some(true));
        state.mark_android_saver_command(true);
        assert_eq!(state.reconcile_android_saver(false, true), None);
        state.update_battery_level(Some(16));
        assert_eq!(state.reconcile_android_saver(false, true), Some(false));
    }

    #[test]
    fn first_boot_below_threshold_treats_existing_saver_as_automatic() {
        let mut state = controller();
        state.update_battery_level(Some(12));
        assert_eq!(state.reconcile_android_saver(false, true), None);
        state.update_battery_level(Some(20));
        assert_eq!(state.reconcile_android_saver(false, true), Some(false));
    }

    #[test]
    fn game_suspends_manual_saver_then_restores_it_on_exit() {
        let mut state = controller();
        assert_eq!(state.reconcile_android_saver(false, true), None);
        assert_eq!(state.reconcile_android_saver(true, true), Some(false));
        state.mark_android_saver_command(false);
        assert_eq!(state.reconcile_android_saver(true, false), None);
        assert_eq!(state.reconcile_android_saver(false, false), Some(true));
    }

    #[test]
    fn selecting_performance_releases_manual_android_saver() {
        use crate::core::profile::ProfileMode;
        let mut state = controller();
        assert_eq!(state.reconcile_android_saver(false, true), None);
        assert!(state.powersave_requested(true, true));
        assert!(!state.desired_android_saver_for_profile(ProfileMode::Performance, false));
        state.on_profile_selected(ProfileMode::Performance, false);
        assert!(!state.powersave_requested(false, false));
    }

    #[test]
    fn android_battery_saver_respects_setting() {
        let state = controller();
        assert!(!state.powersave_requested(true, false));
        assert!(state.powersave_requested(true, true));
    }

    #[test]
    fn low_battery_still_owns_powersave_after_manual_profile_selection() {
        use crate::core::profile::ProfileMode;
        let mut state = controller();
        state.update_battery_level(Some(14));
        assert!(state.desired_android_saver_for_profile(ProfileMode::Performance, false));
        state.on_profile_selected(ProfileMode::Performance, false);
        assert!(state.powersave_requested(false, false));
    }

    #[test]
    fn game_suspends_android_saver_even_when_low_battery_is_active() {
        use crate::core::profile::ProfileMode;
        let mut state = controller();
        state.update_battery_level(Some(10));
        assert!(!state.desired_android_saver_for_profile(ProfileMode::Performance, true));
    }

    #[test]
    fn game_has_priority_when_low_battery_is_active() {
        let mut state = controller();
        state.update_battery_level(Some(10));
        assert_eq!(state.reconcile_android_saver(true, false), None);
        assert!(state.powersave_requested(false, false));
        assert_eq!(state.reconcile_android_saver(false, false), Some(true));
    }
}
