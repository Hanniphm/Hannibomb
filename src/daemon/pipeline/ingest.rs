use super::{PipelineInput, PowerSnapshot};
use crate::daemon::engine::Daemon;

impl Daemon {
    /// Ingest phase: gather current system power, focused app, and PID validity.
    pub fn ingest(&mut self) -> PipelineInput {
        let (screen_awake, android_battery_saver) = self.status_cache.power_state();
        let battery_pct = crate::core::telemetry::battery::capacity_pct();
        let respect_battery_saver = self._shared_settings
            .read()
            .map(|s| s.daemon.respect_battery_saver)
            .unwrap_or(false);
        let battery_saver = {
            let mut policy = self
                .power_policy
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            policy.update_battery_level(battery_pct);
            policy.powersave_requested(android_battery_saver, respect_battery_saver)
        };
        let power = PowerSnapshot {
            screen_awake,
            battery_saver,
        };

        let override_pkg = self
            .override_foreground
            .read()
            .ok()
            .and_then(|o| o.as_deref().map(String::from));

        let (initial_pkg, initial_source) = match override_pkg {
            Some(pkg) => (Some(pkg), "override"),
            None => match self.status_cache.focused_package() {
                Some(pkg) => (Some(pkg), "status_cache"),
                None => (None, "none"),
            },
        };

        let (pkg_opt, source, focused_pid, package_pids, is_floating) = match initial_pkg {
            None => {
                #[cfg(target_os = "android")]
                match crate::platform::common::procfs::query_current_foreground_task() {
                    Some(task) => {
                        let pids = crate::platform::common::procfs::find_all_pids_by_package(
                            &task.package,
                        );
                        let pid = pids.first().copied().or(task.pid);
                        let floating = task.is_floating;
                        let pkg_name = task.package;
                        self.status_cache.store(crate::core::status::SystemStatus {
                            focused_app: Some(pkg_name.as_str().into()),
                            focused_pid: task.pid,
                            focused_uid: None,
                            screen_awake: Some(true),
                            battery_saver: None,
                            zen_mode: None,
                            is_floating: Some(floating),
                        });
                        (Some(pkg_name), "foreground_query", pid, pids, floating)
                    }
                    None => (None, initial_source, None, Vec::new(), false),
                }
                #[cfg(not(target_os = "android"))]
                {
                    (None, initial_source, None, Vec::new(), false)
                }
            }
            Some(pkg) => {
                let floating = self.status_cache.is_floating();
                let is_whitelisted_game = self.cached_whitelist.contains(pkg.as_str());

                #[cfg(target_os = "android")]
                let (mut pids, mut pid) = {
                    let steady_pid = if !is_whitelisted_game
                        && self.last.pkg.as_deref() == Some(pkg.as_str())
                    {
                        self.status_cache
                            .focused_pid()
                            .or(self.last.pid)
                            .filter(|&p| {
                                crate::platform::common::procfs::is_pid_valid(p)
                                    && crate::platform::common::procfs::verify_pid_package(p, &pkg)
                            })
                    } else {
                        None
                    };
                    match (steady_pid, is_whitelisted_game) {
                        (Some(p), _) => (vec![p], Some(p)),
                        (None, true) => {
                            let pids =
                                crate::platform::common::procfs::find_all_pids_by_package_deep(
                                    &pkg,
                                );
                            let pid = pids.first().copied();
                            (pids, pid)
                        }
                        (None, false) => {
                            let pids =
                                crate::platform::common::procfs::find_all_pids_by_package(&pkg);
                            let pid = pids.first().copied();
                            (pids, pid)
                        }
                    }
                };
                #[cfg(not(target_os = "android"))]
                let (mut pids, mut pid): (Vec<i32>, Option<i32>) = {
                    let _ = is_whitelisted_game;
                    (Vec::new(), None)
                };

                // Fall back to cached PID if still valid and alive, or merge if not yet present.
                match (pid, self.status_cache.focused_pid()) {
                    (None, Some(cached))
                        if crate::platform::common::procfs::is_pid_valid(cached)
                            && crate::platform::common::procfs::verify_pid_package(
                                cached, &pkg,
                            ) =>
                    {
                        pid = Some(cached);
                        pids.push(cached);
                    }
                    (Some(_), Some(cached))
                        if !pids.contains(&cached)
                            && crate::platform::common::procfs::is_pid_valid(cached)
                            && crate::platform::common::procfs::verify_pid_package(
                                cached, &pkg,
                            ) =>
                    {
                        pids.push(cached);
                    }
                    _ => {}
                }

                (Some(pkg), initial_source, pid, pids, floating)
            }
        };

        // Re-validate the candidate against the current foreground package.
        // If the companion's PID is stale, fall back to a package-verified PID
        // from the cgroup/procfs scan. Never use the prior app's PID tracker to
        // claim that a newly focused game is alive.
        let focused_pid = focused_pid
            .filter(|pid| {
                pkg_opt.as_deref().is_some_and(|pkg| {
                    crate::platform::common::procfs::verify_pid_package(*pid, pkg)
                })
            })
            .or_else(|| package_pids.first().copied());
        let is_pid_valid = focused_pid.is_some();

        tracing::debug!(
            target: "hannibomb::pipeline",
            "Ingest: source={} pkg={:?} focused_pid={:?} pids={:?} pid_valid={} floating={} screen={} saver={}",
            source,
            pkg_opt,
            focused_pid,
            package_pids,
            is_pid_valid,
            is_floating,
            power.screen_awake,
            power.battery_saver,
        );

        PipelineInput {
            power,
            android_battery_saver,
            foreground_pkg: pkg_opt,
            focused_pid,
            package_pids,
            is_pid_valid,
            is_floating,
        }
    }
}
