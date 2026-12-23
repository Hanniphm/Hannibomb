use hannibomb::core::policy::{
    automatic_profile_target, automatic_profile_target_with_previous,
};
use hannibomb::core::profile::ProfileMode;

#[test]
fn automatic_profile_matches_the_complete_required_matrix() {
    let cases = [
        (true, Some(80), false, ProfileMode::Balance),
        (true, Some(50), false, ProfileMode::Balance),
        (true, Some(16), false, ProfileMode::Balance),
        (true, Some(15), false, ProfileMode::Powersave),
        (true, Some(10), false, ProfileMode::Powersave),
        (true, Some(10), true, ProfileMode::Performance),
        (true, Some(5), true, ProfileMode::Performance),
        (true, Some(50), true, ProfileMode::Performance),
        (true, Some(16), true, ProfileMode::Performance),
        (true, Some(15), true, ProfileMode::Performance),
        (true, None, false, ProfileMode::Balance),
    ];

    for (screen_awake, battery_pct, game_active, expected) in cases {
        assert_eq!(
            automatic_profile_target(screen_awake, battery_pct, game_active),
            expected,
            "screen_awake={screen_awake}, battery_pct={battery_pct:?}, game_active={game_active}"
        );
    }
}

#[test]
fn low_battery_profile_has_seventeen_percent_recovery_hysteresis() {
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
fn game_exit_re_evaluates_the_latest_battery_snapshot() {
    // Game foreground at 10% remains Performance; after focus changes away,
    // the very same battery snapshot selects Powersave.
    assert_eq!(
        automatic_profile_target(true, Some(10), true),
        ProfileMode::Performance
    );
    assert_eq!(
        automatic_profile_target(true, Some(10), false),
        ProfileMode::Powersave
    );

    // A game exit after battery recovery returns to Balance instead.
    assert_eq!(
        automatic_profile_target(true, Some(50), true),
        ProfileMode::Performance
    );
    assert_eq!(
        automatic_profile_target(true, Some(50), false),
        ProfileMode::Balance
    );
}

#[test]
fn battery_crossings_do_not_change_profile_while_game_is_foreground() {
    for (before, after) in [(50, 15), (15, 50), (16, 10), (10, 16)] {
        assert_eq!(
            automatic_profile_target(true, Some(before), true),
            ProfileMode::Performance
        );
        assert_eq!(
            automatic_profile_target(true, Some(after), true),
            ProfileMode::Performance
        );
    }
}

#[test]
fn daemon_restart_recovery_uses_current_game_and_battery_snapshot() {
    // A fresh daemon has no historical profile state; current observations
    // alone are enough to choose the correct initial mode.
    assert_eq!(
        automatic_profile_target(true, Some(10), true),
        ProfileMode::Performance
    );
    assert_eq!(
        automatic_profile_target(true, Some(10), false),
        ProfileMode::Powersave
    );
    assert_eq!(
        automatic_profile_target(true, Some(50), false),
        ProfileMode::Balance
    );
}

#[test]
fn switching_away_from_game_reapplies_low_battery_priority() {
    use hannibomb::core::policy::{
        PolicyContext, PolicyDecision, PolicyEngine, PowerSnapshot, SystemSnapshot,
    };

    let battery = PowerSnapshot {
        screen_awake: true,
        battery_saver: false,
        battery_pct: Some(10),
    };
    let pids = [1001];
    let snapshot = SystemSnapshot {
        power: battery,
        foreground_pkg: Some("com.android.launcher"),
        focused_pid: Some(1001),
        package_pids: &pids,
        is_pid_valid: true,
        is_floating: false,
    };
    let context = PolicyContext {
        last_pkg: Some("com.example.game"),
        is_whitelisted: false,
        fas_enabled: true,
        fas_available: true,
        previous_profile: None,
    };

    assert_eq!(PolicyEngine::evaluate(&snapshot, &context), PolicyDecision::Powersave);
    assert_eq!(
        automatic_profile_target(true, battery.battery_pct, false),
        ProfileMode::Powersave
    );
}

#[test]
fn policy_engine_keeps_battery_saver_at_sixteen_until_recovery_threshold() {
    use hannibomb::core::policy::{
        PolicyContext, PolicyDecision, PolicyEngine, PowerSnapshot, SystemSnapshot,
    };

    let snapshot = SystemSnapshot {
        power: PowerSnapshot {
            screen_awake: true,
            battery_saver: false,
            battery_pct: Some(16),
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
        previous_profile: Some(ProfileMode::Powersave),
    };
    assert_eq!(PolicyEngine::evaluate(&snapshot, &context), PolicyDecision::Powersave);
}

#[test]
fn switching_away_from_game_at_normal_battery_returns_balance() {
    use hannibomb::core::policy::{
        PolicyContext, PolicyDecision, PolicyEngine, PowerSnapshot, SystemSnapshot,
    };

    let battery = PowerSnapshot {
        screen_awake: true,
        battery_saver: false,
        battery_pct: Some(65),
    };
    let pids = [1001];
    let snapshot = SystemSnapshot {
        power: battery,
        foreground_pkg: Some("com.android.launcher"),
        focused_pid: Some(1001),
        package_pids: &pids,
        is_pid_valid: true,
        is_floating: false,
    };
    let context = PolicyContext {
        last_pkg: Some("com.example.game"),
        is_whitelisted: false,
        fas_enabled: true,
        fas_available: true,
        previous_profile: None,
    };

    assert!(matches!(
        PolicyEngine::evaluate(&snapshot, &context),
        PolicyDecision::NonWhitelisted { .. }
    ));
    assert_eq!(
        automatic_profile_target(true, battery.battery_pct, false),
        ProfileMode::Balance
    );
}
