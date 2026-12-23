pub mod actuator;
pub mod apply;
pub mod decide;
pub mod fas;
pub mod ingest;

use crate::core::config::gamelist::GameList;
use crate::daemon::engine::Daemon;
use anyhow::Result;

pub use crate::core::policy::{PolicyDecision as PipelineDecision, PowerSnapshot};

/// Pipeline input collected during the Ingest phase.
#[derive(Debug, Clone)]
pub struct PipelineInput {
    pub power: PowerSnapshot,
    pub foreground_pkg: Option<String>,
    pub focused_pid: Option<i32>,
    pub package_pids: Vec<i32>,
    pub is_pid_valid: bool,
    pub is_floating: bool,
}

impl Daemon {
    /// Execute the full ingest -> decide -> apply pipeline.
    pub async fn execute_pipeline(&mut self, gamelist: &GameList) -> Result<()> {
        let input = self.ingest().await;
        let game_is_foreground = input
            .foreground_pkg
            .as_deref()
            .is_some_and(|pkg| self.cached_whitelist.contains(pkg));
        let was_game_active = self.is_in_game_session();
        let previous_profile = self.last.profile_mode;
        let previous_active_mode = self.active_mode.read().ok().map(|mode| *mode);
        let previous_battery_pct = self.last.battery_pct;
        let target_profile = crate::core::policy::automatic_profile_target_with_previous(
            input.power.screen_awake,
            input.power.battery_pct,
            game_is_foreground,
            previous_profile,
        );

        let decision = self.decide(&input, gamelist);
        self.apply(decision, &input, gamelist).await?;

        if input.power.screen_awake {
            if game_is_foreground {
                if !was_game_active
                    || previous_profile != Some(target_profile)
                    || previous_active_mode != Some(target_profile)
                {
                    tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Game detected → Performance");
                }
                if let Some(pct) = input.power.battery_pct
                    && previous_battery_pct.is_some_and(|previous| {
                        (previous <= crate::core::policy::AUTO_PROFILE_LOW_BATTERY_THRESHOLD)
                            != (pct <= crate::core::policy::AUTO_PROFILE_LOW_BATTERY_THRESHOLD)
                    })
                {
                    tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Battery {pct}%, game active → Keep Performance");
                }
            } else if previous_profile != Some(target_profile)
                && self.last.profile_mode == Some(target_profile)
            {
                let pct_text = input
                    .power
                    .battery_pct
                    .map(|pct| format!("{pct}%"))
                    .unwrap_or_else(|| "unknown battery".to_owned());
                match target_profile {
                    crate::core::profile::ProfileMode::Powersave if was_game_active => {
                        tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Game closed, battery {pct_text} → Battery Saver");
                    }
                    crate::core::profile::ProfileMode::Powersave => {
                        tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Battery {pct_text}, no game → Battery Saver");
                    }
                    crate::core::profile::ProfileMode::Balance if was_game_active => {
                        tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Game closed, battery {pct_text} → Balance");
                    }
                    crate::core::profile::ProfileMode::Balance
                        if previous_battery_pct.is_some_and(|pct| {
                            pct <= crate::core::policy::AUTO_PROFILE_LOW_BATTERY_THRESHOLD
                        }) =>
                    {
                        tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] Battery recovered to {pct_text}, no game → Balance");
                    }
                    crate::core::profile::ProfileMode::Balance => {
                        tracing::info!(target: "hannibomb::profile", "[AUTO PROFILE] No game → Balance ({pct_text})");
                    }
                    _ => {}
                }
            }
        }

        self.last.battery_pct = input.power.battery_pct;
        Ok(())
    }
}
