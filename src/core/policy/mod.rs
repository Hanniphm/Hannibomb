//! Pure policy evaluation engine.
//!
//! Evaluates system observations (screen power, battery saver, focused app)
//! against operational rules (whitelists, FAS capability) to determine the next
//! state transition (Powersave, EnterGame, SameAppFas, etc.).
//!
//! Zero-allocation: uses borrowed slices and string references.
//! Pure: contains no I/O, tokio, Binder, or sysfs dependencies.

/// Subset of power state consumed by the policy tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerSnapshot {
    pub screen_awake: bool,
    pub battery_saver: bool,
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
        pid: i32,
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
        // 1. Screen off is an unconditional powersave transition.
        if !snapshot.power.screen_awake {
            return PolicyDecision::Powersave;
        }

        // A registered game with a live process has priority over both manual
        // Android Battery Saver and the automatic low-battery policy.
        let live_game =
            ctx.is_whitelisted && snapshot.is_pid_valid && snapshot.focused_pid.is_some();
        if snapshot.power.battery_saver && !live_game {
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
            (false, true, true) => match snapshot.focused_pid {
                Some(pid) => PolicyDecision::EnterGame {
                    pkg,
                    pid,
                    pids: snapshot.package_pids,
                },
                None => PolicyDecision::NonWhitelisted {
                    pkg,
                    pid: None,
                    pids: snapshot.package_pids,
                    reason: "PID not found",
                },
            },
            (false, false, true) => PolicyDecision::NonWhitelisted {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
                reason: "PID not found",
            },
            (true, false, false) => PolicyDecision::NonWhitelisted {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
                reason: "process dead",
            },
            (true, false, true) => PolicyDecision::NonWhitelisted {
                pkg,
                pid: snapshot.focused_pid,
                pids: snapshot.package_pids,
                reason: "PID not found",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PolicyContext, PolicyDecision, PolicyEngine, PowerSnapshot, SystemSnapshot};

    fn context(is_whitelisted: bool, last_pkg: Option<&'static str>) -> PolicyContext<'static> {
        PolicyContext {
            last_pkg,
            is_whitelisted,
            fas_enabled: true,
            fas_available: true,
        }
    }

    #[test]
    fn battery_saver_applies_even_without_a_foreground_package() {
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
            },
            foreground_pkg: None,
            focused_pid: None,
            package_pids: &[],
            is_pid_valid: false,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(false, None)),
            PolicyDecision::Powersave
        );
    }

    #[test]
    fn battery_saver_applies_to_non_game_apps() {
        static PIDS: [i32; 1] = [123];
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
            },
            foreground_pkg: Some("com.example.app"),
            focused_pid: Some(123),
            package_pids: &PIDS,
            is_pid_valid: true,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(false, None)),
            PolicyDecision::Powersave
        );
    }

    #[test]
    fn live_game_has_priority_over_battery_saver() {
        static PIDS: [i32; 1] = [123];
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
            },
            foreground_pkg: Some("com.example.game"),
            focused_pid: Some(123),
            package_pids: &PIDS,
            is_pid_valid: true,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(true, None)),
            PolicyDecision::EnterGame {
                pkg: "com.example.game",
                pid: 123,
                pids: &PIDS,
            }
        );
    }

    #[test]
    fn whitelisted_package_without_a_live_pid_does_not_override_battery_saver() {
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
            },
            foreground_pkg: Some("com.example.game"),
            focused_pid: None,
            package_pids: &[],
            is_pid_valid: false,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(true, Some("com.example.game"))),
            PolicyDecision::Powersave
        );
    }

    #[test]
    fn stale_pid_does_not_count_as_a_live_game_when_battery_saver_is_active() {
        static PIDS: [i32; 1] = [123];
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: true,
                battery_saver: true,
            },
            foreground_pkg: Some("com.example.game"),
            focused_pid: Some(123),
            package_pids: &PIDS,
            is_pid_valid: false,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(true, None)),
            PolicyDecision::Powersave
        );
    }

    #[test]
    fn screen_off_remains_powersave_even_when_game_process_is_known() {
        static PIDS: [i32; 1] = [123];
        let snapshot = SystemSnapshot {
            power: PowerSnapshot {
                screen_awake: false,
                battery_saver: false,
            },
            foreground_pkg: Some("com.example.game"),
            focused_pid: Some(123),
            package_pids: &PIDS,
            is_pid_valid: true,
            is_floating: false,
        };
        assert_eq!(
            PolicyEngine::evaluate(&snapshot, &context(true, None)),
            PolicyDecision::Powersave
        );
    }
}
