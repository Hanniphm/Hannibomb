//! Pure policy evaluation engine.
//!
//! Evaluates system observations (screen power, battery percentage, focused app)
//! against operational rules (game whitelist and FAS capability) to determine
//! the next state transition. Game foreground has priority over battery policy.
//!
//! Zero-allocation: uses borrowed slices and string references.
//! Pure: contains no I/O, tokio, Binder, or sysfs dependencies.

/// Battery percentage at or below which the automatic no-game profile is Powersave.
pub const AUTO_PROFILE_LOW_BATTERY_THRESHOLD: u8 = 15;
/// Battery level at which Powersave is released after a low-battery transition.
pub const AUTO_PROFILE_RECOVERY_THRESHOLD: u8 = 17;

/// Stateless resolver used when no previous automatic profile is available.
#[inline]
pub fn automatic_profile_target(
    screen_awake: bool,
    battery_pct: Option<u8>,
    game_is_foreground: bool,
) -> crate::core::profile::ProfileMode {
    automatic_profile_target_with_previous(screen_awake, battery_pct, game_is_foreground, None)
}

/// Resolve the automatic target with battery hysteresis.
///
/// A no-game session enters Powersave at 15% or below. Once in Powersave,
/// it stays there at 16% and recovers to Balance at 17% or above. Game
/// foreground always wins over battery policy; screen-off remains Powersave.
#[inline]
pub fn automatic_profile_target_with_previous(
    screen_awake: bool,
    battery_pct: Option<u8>,
    game_is_foreground: bool,
    previous_profile: Option<crate::core::profile::ProfileMode>,
) -> crate::core::profile::ProfileMode {
    use crate::core::profile::ProfileMode;

    if !screen_awake {
        ProfileMode::Powersave
    } else if game_is_foreground {
        ProfileMode::Performance
    } else {
        match battery_pct {
            Some(pct) if pct <= AUTO_PROFILE_LOW_BATTERY_THRESHOLD => ProfileMode::Powersave,
            Some(pct) if pct >= AUTO_PROFILE_RECOVERY_THRESHOLD => ProfileMode::Balance,
            Some(_) if previous_profile == Some(ProfileMode::Powersave) => ProfileMode::Powersave,
            Some(_) | None => ProfileMode::Balance,
        }
    }
}

/// Subset of power state consumed by the policy tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerSnapshot {
    pub screen_awake: bool,
    /// Android's system Battery Saver state is retained for telemetry only.
    /// Automatic profile selection uses `battery_pct` instead.
    pub battery_saver: bool,
    /// Physical battery capacity, 0–100. `None` means unavailable; that safely
    /// falls back to Balance rather than guessing that the battery is low.
    pub battery_pct: Option<u8>,
}

/// System observation snapshot at a discrete tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemSnapshot<'a> {
    pub power: PowerSnapshot,
    pub foreground_pkg: Option<&'a str>,
    pub focused_pid: Option<i32>,
    pub package_pids: &'a [i32],
    pub is_pid_valid: bool,
    pub is_floating: bool,
}

/// Operational parameters and historical context supplied by the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyContext<'p> {
    pub last_pkg: Option<&'p str>,
    pub is_whitelisted: bool,
    pub fas_enabled: bool,
    pub fas_available: bool,
    /// Last successfully applied profile, used for the 15%/17% battery hysteresis.
    pub previous_profile: Option<crate::core::profile::ProfileMode>,
}

/// Operational action determined by the policy engine.
#[derive(Debug, PartialEq, Eq)]
pub enum PolicyDecision<'a> {
    Powersave,
    NoForeground,
    NonWhitelisted {
        pkg: &'a str,
        pid: Option<i32>,
        pids: &'a [i32],
        reason: &'static str,
    },
    SameAppFas {
        pkg: &'a str,
        pids: &'a [i32],
    },
    SameAppMonitor {
        pkg: &'a str,
    },
    EnterGame {
        pkg: &'a str,
        /// Optional because the foreground package can be reliably identified
        /// before procfs has exposed its PID. A recognized game must still win
        /// over low-battery policy while it is foreground.
        pid: Option<i32>,
        pids: &'a [i32],
    },
}

pub struct PolicyEngine;

impl PolicyEngine {
    #[inline]
    pub fn evaluate<'a>(
        snapshot: &SystemSnapshot<'a>,
        ctx: &PolicyContext<'_>,
    ) -> PolicyDecision<'a> {
        let game_is_foreground = snapshot.foreground_pkg.is_some() && ctx.is_whitelisted;
        // GAME PRIORITY > BATTERY PRIORITY. This is the single profile target
        // resolver used by both decision logic and transition logging.
        if automatic_profile_target_with_previous(
            snapshot.power.screen_awake,
            snapshot.power.battery_pct,
            game_is_foreground,
            ctx.previous_profile,
        ) == crate::core::profile::ProfileMode::Powersave
        {
            return PolicyDecision::Powersave;
        }

        let Some(pkg) = snapshot.foreground_pkg else {
            return PolicyDecision::NoForeground;
        };

        let is_same_pkg = ctx.last_pkg == Some(pkg);

        match (is_same_pkg, snapshot.is_pid_valid, ctx.is_whitelisted) {
            (true, true, true) => match ctx.fas_enabled && ctx.fas_available {
                true => PolicyDecision::SameAppFas {
                    pkg,
                    pids: snapshot.package_pids,
                },
                false => PolicyDecision::SameAppMonitor { pkg },
            },
            (true, true, false) => PolicyDecision::SameAppMonitor { pkg },
            (false, _, false) => PolicyDecision::NonWhitelisted {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
                reason: "not whitelisted",
            },
            // A foreground package already recognized as a game remains a
            // game even while procfs is resolving its PID.
            (false, _, true) | (true, false, true) => PolicyDecision::EnterGame {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
            },
            (true, false, false) => PolicyDecision::NonWhitelisted {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
                reason: "process dead",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AUTO_PROFILE_LOW_BATTERY_THRESHOLD, PolicyContext, PolicyDecision, PolicyEngine,
        PowerSnapshot, SystemSnapshot,
    };

    static PIDS: [i32; 1] = [123];

    fn evaluate(
        battery_pct: Option<u8>,
        foreground_pkg: Option<&'static str>,
        is_whitelisted: bool,
        last_pkg: Option<&'static str>,
        pid: Option<i32>,
        pid_valid: bool,
        fas_enabled: bool,
        fas_available: bool,
    ) -> PolicyDecision<'static> {
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: false,
                battery_pct,
            },
            foreground_pkg,
            focused_pid: pid,
            package_pids: if pid.is_some() { &PIDS } else { &[] },
            is_pid_valid: pid_valid,
            is_floating: false,
        };
        let context = PolicyContext {
            last_pkg,
            is_whitelisted,
            fas_enabled,
            fas_available,
            previous_profile: None,
        };
        PolicyEngine::evaluate(&snapshot, &context)
    }

    #[test]
    fn automatic_profile_target_matches_required_priority_matrix() {
        use super::automatic_profile_target;
        use crate::core::profile::ProfileMode;

        let scenarios = [
            (true, Some(80), false, ProfileMode::Balance),
            (true, Some(16), false, ProfileMode::Balance),
            (true, Some(15), false, ProfileMode::Powersave),
            (true, Some(10), false, ProfileMode::Powersave),
            (true, Some(10), true, ProfileMode::Performance),
            (true, Some(5), true, ProfileMode::Performance),
            (true, Some(50), true, ProfileMode::Performance),
            (true, None, false, ProfileMode::Balance),
            (false, Some(80), true, ProfileMode::Powersave),
        ];

        for (screen_awake, battery_pct, game_active, expected) in scenarios {
            assert_eq!(
                automatic_profile_target(screen_awake, battery_pct, game_active),
                expected,
                "battery={battery_pct:?}, game_active={game_active}, screen_awake={screen_awake}"
            );
        }
    }

    #[test]
    fn battery_hysteresis_holds_powersave_until_seventeen_percent() {
        use super::automatic_profile_target_with_previous;
        use crate::core::profile::ProfileMode;

        assert_eq!(
            automatic_profile_target_with_previous(
                true,
                Some(15),
                false,
                Some(ProfileMode::Balance),
            ),
            ProfileMode::Powersave
        );
        assert_eq!(
            automatic_profile_target_with_previous(
                true,
                Some(16),
                false,
                Some(ProfileMode::Powersave),
            ),
            ProfileMode::Powersave
        );
        assert_eq!(
            automatic_profile_target_with_previous(
                true,
                Some(17),
                false,
                Some(ProfileMode::Powersave),
            ),
            ProfileMode::Balance
        );
        assert_eq!(
            automatic_profile_target_with_previous(
                true,
                Some(16),
                false,
                Some(ProfileMode::Balance),
            ),
            ProfileMode::Balance
        );
        assert_eq!(
            automatic_profile_target_with_previous(
                true,
                Some(5),
                true,
                Some(ProfileMode::Powersave),
            ),
            ProfileMode::Performance
        );
    }

    #[test]
    fn battery_threshold_is_inclusive_at_fifteen_percent() {
        assert_eq!(AUTO_PROFILE_LOW_BATTERY_THRESHOLD, 15);
        assert_eq!(
            evaluate(Some(15), None, false, None, None, false, true, true),
            PolicyDecision::Powersave
        );
        assert_eq!(
            evaluate(Some(16), None, false, None, None, false, true, true),
            PolicyDecision::NoForeground
        );
    }

    #[test]
    fn low_battery_without_game_selects_powersave() {
        for pct in [Some(15), Some(10), Some(5), Some(0)] {
            assert_eq!(
                evaluate(pct, None, false, None, None, false, true, true),
                PolicyDecision::Powersave
            );
            assert!(matches!(
                evaluate(pct, Some("com.android.launcher"), false, None, Some(123), true, true, true),
                PolicyDecision::Powersave
            ));
        }
    }

    #[test]
    fn game_has_priority_at_low_battery_on_entry_and_during_session() {
        let pkg = "com.example.game";
        assert_eq!(
            evaluate(Some(10), Some(pkg), true, None, Some(123), true, true, true),
            PolicyDecision::EnterGame {
                pkg,
                pid: Some(123),
                pids: &PIDS,
            }
        );
        assert_eq!(
            evaluate(Some(5), Some(pkg), true, Some(pkg), Some(123), true, true, true),
            PolicyDecision::SameAppFas { pkg, pids: &PIDS }
        );
    }

    #[test]
    fn game_keeps_priority_when_battery_crosses_threshold_in_both_directions() {
        let pkg = "com.example.game";
        for pct in [Some(80), Some(16), Some(15), Some(10), Some(5)] {
            assert!(matches!(
                evaluate(pct, Some(pkg), true, Some(pkg), Some(123), true, true, true),
                PolicyDecision::SameAppFas { .. }
            ));
        }
    }

    #[test]
    fn game_is_not_downgraded_when_fas_is_disabled_or_unavailable() {
        let pkg = "com.example.game";
        for (fas_enabled, fas_available) in [(false, true), (true, false), (false, false)] {
            assert_eq!(
                evaluate(Some(10), Some(pkg), true, Some(pkg), Some(123), true, fas_enabled, fas_available),
                PolicyDecision::SameAppMonitor { pkg }
            );
        }
    }

    #[test]
    fn recognized_game_wins_before_pid_resolution_finishes() {
        let pkg = "com.example.game";
        assert_eq!(
            evaluate(Some(10), Some(pkg), true, None, None, false, true, false),
            PolicyDecision::EnterGame {
                pkg,
                pid: None,
                pids: &[],
            }
        );
    }

    #[test]
    fn android_battery_saver_flag_does_not_replace_battery_percentage() {
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
                battery_pct: Some(80),
            },
            foreground_pkg: None,
            focused_pid: None,
            package_pids: &[],
            is_pid_valid: false,
            is_floating: false,
        };
        let context = PolicyContext {
            last_pkg: None,
            is_whitelisted: false,
            fas_enabled: true,
            fas_available: true,
            previous_profile: None,
        };
        assert_eq!(PolicyEngine::evaluate(&snapshot, &context), PolicyDecision::NoForeground);
    }

    #[test]
    fn unknown_battery_level_falls_back_to_balance_path() {
        assert_eq!(
            evaluate(None, None, false, None, None, false, true, true),
            PolicyDecision::NoForeground
        );
    }
}
