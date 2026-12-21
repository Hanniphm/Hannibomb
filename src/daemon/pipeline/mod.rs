pub mod actuator;
pub mod apply;
pub mod compat;
pub mod decide;
pub mod fas;
pub mod ingest;
pub mod power;

use crate::core::config::gamelist::GameList;
use crate::daemon::engine::Daemon;
use anyhow::Result;

pub use crate::core::policy::{PolicyDecision as PipelineDecision, PowerSnapshot};

/// Pipeline input collected during the Ingest phase.
#[derive(Debug, Clone)]
pub struct PipelineInput {
    pub power: PowerSnapshot,
    /// Actual Android IPowerManager Battery Saver state, before HanniBomb sync.
    pub android_battery_saver: bool,
    pub foreground_pkg: Option<String>,
    pub focused_pid: Option<i32>,
    pub package_pids: Vec<i32>,
    pub is_pid_valid: bool,
    pub is_floating: bool,
}

impl Daemon {
    /// Execute the full ingest -> decide -> apply pipeline.
    pub async fn execute_pipeline(&mut self, gamelist: &GameList) -> Result<()> {
        let input = self.ingest();
        let decision = self.decide(&input, gamelist);
        let game_active = input.power.screen_awake
            && input.is_pid_valid
            && input
                .foreground_pkg
                .as_deref()
                .is_some_and(|pkg| self.cached_whitelist.contains(pkg));
        self.sync_android_battery_saver(game_active, input.android_battery_saver)
            .await;
        let result = self.apply(decision, &input, gamelist).await;
        if let Err(error) = self.publish_compat_state(game_active) {
            tracing::warn!(
                target: "hannibomb::compat",
                "Failed to publish Encore-compatible state: {error:#}"
            );
        }
        result
    }
}
