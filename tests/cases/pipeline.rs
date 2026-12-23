use hannibomb::core::policy::{
    PolicyContext, PolicyDecision, PolicyEngine, PowerSnapshot, SystemSnapshot,
};

static PIDS: [i32; 1] = [1234];

fn evaluate(
    battery_pct: Option<u8>,
    battery_saver: bool,
    foreground_pkg: Option<&'static str>,
    is_whitelisted: bool,
    last_pkg: Option<&'static str>,
    pid: Option<i32>,
    pid_valid: bool,
    fas_enabled: bool,
    fas_available: bool,
    screen_awake: bool,
) -> PolicyDecision<'static> {
    let snapshot = SystemSnapshot {
        power: PowerSnapshot {
            screen_awake,
            battery_saver,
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
fn test_decide_powersave_when_screen_off() {
    assert_eq!(
        evaluate(Some(80), false, Some("com.mobile.legends"), true, None, Some(1234), true, true, true, false),
        PolicyDecision::Powersave
    );
}

#[test]
fn test_decide_powersave_when_battery_is_at_or_below_fifteen_without_game() {
    for pct in [Some(15), Some(10), Some(5), Some(0)] {
        assert_eq!(
            evaluate(pct, false, None, false, None, None, false, true, true, true),
            PolicyDecision::Powersave
        );
        assert_eq!(
            evaluate(pct, false, Some("com.android.chrome"), false, None, Some(1234), true, true, true, true),
            PolicyDecision::Powersave
        );
    }
}

#[test]
fn test_decide_battery_saver_android_flag_is_not_the_profile_trigger() {
    assert_eq!(
        evaluate(Some(80), true, None, false, None, None, false, true, true, true),
        PolicyDecision::NoForeground
    );
}

#[test]
fn test_decide_low_battery_game_entry_wins_over_battery_policy() {
    let pkg = "com.miHoYo.GenshinImpact";
    assert_eq!(
        evaluate(Some(10), false, Some(pkg), true, None, Some(5678), true, true, true, true),
        PolicyDecision::EnterGame {
            pkg,
            pid: Some(5678),
            pids: &PIDS,
        }
    );
}

#[test]
fn test_decide_game_stays_foreground_at_both_sides_of_battery_threshold() {
    let pkg = "com.miHoYo.GenshinImpact";
    for pct in [Some(80), Some(50), Some(16), Some(15), Some(10), Some(5)] {
        assert_eq!(
            evaluate(pct, false, Some(pkg), true, Some(pkg), Some(1234), true, true, true, true),
            PolicyDecision::SameAppFas { pkg, pids: &PIDS }
        );
    }
}

#[test]
fn test_decide_game_monitor_remains_game_when_fas_is_disabled_or_unavailable() {
    let pkg = "com.miHoYo.GenshinImpact";
    for (fas_enabled, fas_available) in [(false, true), (true, false)] {
        assert_eq!(
            evaluate(Some(5), false, Some(pkg), true, Some(pkg), Some(1234), true, fas_enabled, fas_available, true),
            PolicyDecision::SameAppMonitor { pkg }
        );
    }
}

#[test]
fn test_decide_game_while_pid_is_being_resolved_still_wins() {
    let pkg = "com.miHoYo.GenshinImpact";
    assert_eq!(
        evaluate(Some(5), false, Some(pkg), true, None, None, false, true, false, true),
        PolicyDecision::EnterGame {
            pkg,
            pid: None,
            pids: &[],
        }
    );
}

#[test]
fn test_decide_no_foreground_at_normal_battery() {
    assert_eq!(
        evaluate(Some(80), false, None, false, None, None, false, true, true, true),
        PolicyDecision::NoForeground
    );
}

#[test]
fn test_decide_non_whitelisted_at_normal_battery() {
    let pkg = "com.android.chrome";
    assert_eq!(
        evaluate(Some(80), false, Some(pkg), false, None, Some(999), true, true, true, true),
        PolicyDecision::NonWhitelisted {
            pkg,
            pid: Some(999),
            pids: &PIDS,
            reason: "not whitelisted",
        }
    );
}

#[test]
fn test_decide_enter_game_at_normal_battery() {
    let pkg = "com.miHoYo.GenshinImpact";
    assert_eq!(
        evaluate(Some(50), false, Some(pkg), true, None, Some(5678), true, true, true, true),
        PolicyDecision::EnterGame {
            pkg,
            pid: Some(5678),
            pids: &PIDS,
        }
    );
}

#[test]
fn test_decide_same_app_unwhitelisted_monitored() {
    let pkg = "com.android.chrome";
    assert_eq!(
        evaluate(Some(80), false, Some(pkg), false, Some(pkg), Some(999), true, true, true, true),
        PolicyDecision::SameAppMonitor { pkg }
    );
}

#[test]
fn test_decide_same_app_whitelisted_fas() {
    let pkg = "com.miHoYo.GenshinImpact";
    assert_eq!(
        evaluate(Some(80), false, Some(pkg), true, Some(pkg), Some(5678), true, true, true, true),
        PolicyDecision::SameAppFas { pkg, pids: &PIDS }
    );
}

#[test]
fn test_decide_same_app_dead_non_game_pid() {
    let pkg = "com.android.chrome";
    assert_eq!(
        evaluate(Some(80), false, Some(pkg), false, Some(pkg), Some(999), false, true, true, true),
        PolicyDecision::NonWhitelisted {
            pkg,
            pid: Some(999),
            pids: &PIDS,
            reason: "process dead",
        }
    );
}

#[test]
fn test_apply_powersave_governor_selection() {
    if let Ok(guard) = crate::common::verify_kernel_subsystem_write_access() {
        let res = hannibomb::core::profile::apply_powersave();
        assert!(res.is_ok());

        let available = hannibomb::platform::cpu::governor::available_governors();
        let expected_gov = available
            .iter()
            .find(|&g| g == "schedutil" || g == "walt")
            .map(|s| s.as_str())
            .or_else(|| available.first().map(|s| s.as_str()))
            .unwrap_or("schedutil");

        let paths = crate::common::find_cpu_governor_paths().unwrap();
        let current_gov = std::fs::read_to_string(&paths[0]).unwrap();
        assert_eq!(current_gov.trim(), expected_gov);

        drop(guard);
    }
}
