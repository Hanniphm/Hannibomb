// Lightweight /proc utilities for process validation.
//
// The companion service supplies focused PID via the status file; this
// module provides cheap liveness and package verification via /proc/<pid>/cmdline.

use memchr::memchr;
use std::collections::HashMap;
use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// True when `/proc/<pid>` exists. Used by the tick loop to drop
/// a stale PID reference cheaply.
#[inline]
pub fn is_pid_valid(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Parse normalized Android package name from raw `/proc/<pid>/cmdline` bytes.
/// Stops at the first NUL byte, strips any `:process_suffix` (e.g. `:UnityKillsMe`),
/// and filters out empty or Zygote placeholder names such as `<pre-initialized>`.
pub fn parse_package_from_cmdline(cmdline: &[u8]) -> Option<String> {
    let nul_end = memchr(b'\0', cmdline).unwrap_or(cmdline.len());
    let first_arg = &cmdline[..nul_end];
    let pkg_end = memchr(b':', first_arg).unwrap_or(first_arg.len());
    let pkg = std::str::from_utf8(&first_arg[..pkg_end]).ok()?.trim();
    if pkg.is_empty() || pkg.starts_with('<') {
        None
    } else {
        Some(pkg.to_string())
    }
}

/// Best-effort: confirm that the running process at `pid` corresponds
/// to `package`. Reads `/proc/<pid>/cmdline` directly.
pub fn verify_pid_package(pid: i32, package: &str) -> bool {
    if pid <= 0 {
        return false;
    }
    let cmdline_path = format!("/proc/{pid}/cmdline");
    let Ok(cmdline) = fs::read(&cmdline_path) else {
        return false;
    };
    if let Some(parsed) = parse_package_from_cmdline(&cmdline)
        && parsed == package
    {
        return true;
    }
    String::from_utf8_lossy(&cmdline[..]).contains(package)
}

/// Extract normalized package name from `/proc/<pid>/cmdline`.
pub fn get_process_package(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    parse_package_from_cmdline(&cmdline)
}

/// Parse package name from dumpsys window displays output.
pub fn parse_focused_package_from_dumpsys(dumpsys_output: &str) -> Option<String> {
    for line in dumpsys_output.lines() {
        if let Some(idx) = line.find("mCurrentFocus=") {
            let focus_part = &line[idx + "mCurrentFocus=".len()..];
            if focus_part.starts_with("null") {
                return None;
            }
            if let Some(slash_idx) = focus_part.find('/') {
                let before_slash = &focus_part[..slash_idx];
                let pkg = before_slash.rsplit([' ', '{']).next()?.trim();
                if !pkg.is_empty() {
                    return Some(pkg.to_string());
                }
            }
        }
    }
    None
}

/// Read cumulative CPU ticks (utime + stime) and process start time from `/proc/<pid>/stat`.
/// The start time prevents PID reuse from being mistaken for a large activity delta.
fn read_pid_cpu_counters(pid: i32) -> Option<(u64, u64)> {
    if pid <= 0 {
        return None;
    }
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_pid_stat_counters(&stat)
}

fn parse_pid_stat_counters(stat: &str) -> Option<(u64, u64)> {
    // comm is parenthesized and may itself contain spaces or ')' characters.
    let idx = stat.rfind(')')?;
    let mut parts = stat.get(idx + 1..)?.split_whitespace();
    let utime = parts.nth(11)?.parse::<u64>().ok()?; // field 14
    let stime = parts.next()?.parse::<u64>().ok()?; // field 15
    let start_time = parts.nth(6)?.parse::<u64>().ok()?; // field 22
    Some((utime.saturating_add(stime), start_time))
}

/// Extract cumulative CPU ticks (utime + stime) from `/proc/<pid>/stat`.
/// This is a counter, not a current-activity measurement; ranking uses sampled deltas below.
pub fn get_pid_cpu_ticks(pid: i32) -> u64 {
    read_pid_cpu_counters(pid).map(|(ticks, _)| ticks).unwrap_or(0)
}

#[derive(Debug, Clone)]
struct CpuTickSample {
    total_ticks: u64,
    start_time: u64,
    sampled_at: Instant,
    activity_rate: u64,
}

#[derive(Default)]
struct CpuActivityTracker {
    previous: HashMap<i32, CpuTickSample>,
}

impl CpuActivityTracker {
    fn update(&mut self, samples: &[(i32, u64, u64)], now: Instant) -> HashMap<i32, u64> {
        const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(200);
        let mut next = HashMap::with_capacity(samples.len());
        let mut deltas = HashMap::with_capacity(samples.len());

        for &(pid, total_ticks, start_time) in samples {
            let previous = self.previous.get(&pid);
            let sample = match previous {
                Some(previous) if previous.start_time == start_time => {
                    let elapsed = now.saturating_duration_since(previous.sampled_at);
                    if elapsed < MIN_SAMPLE_INTERVAL {
                        previous.clone()
                    } else if elapsed <= Duration::from_secs(3) {
                        let delta_ticks = total_ticks.saturating_sub(previous.total_ticks);
                        let elapsed_nanos = elapsed.as_nanos().max(1);
                        let ticks_per_second = (u128::from(delta_ticks)
                            .saturating_mul(1_000_000_000)
                            / elapsed_nanos)
                            .min(u128::from(u64::MAX)) as u64;
                        CpuTickSample {
                            total_ticks,
                            start_time,
                            sampled_at: now,
                            activity_rate: ticks_per_second,
                        }
                    } else {
                        // A long gap is not a reliable measure of current activity.
                        CpuTickSample {
                            total_ticks,
                            start_time,
                            sampled_at: now,
                            activity_rate: 0,
                        }
                    }
                }
                _ => CpuTickSample {
                    total_ticks,
                    start_time,
                    sampled_at: now,
                    activity_rate: 0,
                },
            };
            deltas.insert(pid, sample.activity_rate);
            next.insert(pid, sample);
        }

        // Retain samples across different callers' PID subsets, but expire stale entries.
        self.previous.extend(next);
        self.previous.retain(|_, sample| {
            now.saturating_duration_since(sample.sampled_at) <= Duration::from_secs(10)
        });
        deltas
    }
}

static CPU_ACTIVITY_TRACKER: OnceLock<Mutex<CpuActivityTracker>> = OnceLock::new();

/// Rank candidate PIDs by CPU tick rate sampled between scans, not lifetime totals.
/// During the first scan (or after PID reuse), stable input order is preserved.
fn sort_pids_by_recent_cpu_activity(pids: &mut [i32]) {
    let samples: Vec<(i32, u64, u64)> = pids
        .iter()
        .filter_map(|&pid| {
            let (ticks, start_time) = read_pid_cpu_counters(pid)?;
            Some((pid, ticks, start_time))
        })
        .collect();
    let tracker = CPU_ACTIVITY_TRACKER.get_or_init(|| Mutex::new(CpuActivityTracker::default()));
    let deltas = tracker
        .lock()
        .ok()
        .map(|mut tracker| tracker.update(&samples, Instant::now()))
        .unwrap_or_default();
    pids.sort_by_key(|pid| std::cmp::Reverse(deltas.get(pid).copied().unwrap_or(0)));
}

/// Find candidate PIDs for a package from Android cpusets, falling back to `/proc`
/// only when cpusets yield nothing (or when `scan_subprocesses` is true for multi-process games).
/// Returns PIDs sorted by sampled recent CPU activity (delta ticks descending).
pub fn find_all_pids_by_package(pkg: &str) -> Vec<i32> {
    find_pids_by_package_impl(pkg, false)
}

/// Deep variant that also walks `/proc` when fewer than 2 PIDs are found in cpusets,
/// used for configured game sessions that may spawn helper render processes (e.g. `:UnityKillsMe`).
pub fn find_all_pids_by_package_deep(pkg: &str) -> Vec<i32> {
    find_pids_by_package_impl(pkg, true)
}

fn find_pids_by_package_impl(pkg: &str, scan_subprocesses: bool) -> Vec<i32> {
    if pkg.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::with_capacity(4);

    // 1. Inspect Android top-app first; skip foreground cgroups once top-app matches.
    for cpuset_path in [
        "/dev/cpuset/top-app/cgroup.procs",
        "/sys/fs/cgroup/top-app/cgroup.procs",
    ] {
        if collect_matching_pids_from_cgroup(cpuset_path, pkg, &mut candidates)
            && !candidates.is_empty()
        {
            break;
        }
    }

    if candidates.is_empty() {
        for cpuset_path in [
            "/dev/cpuset/foreground/cgroup.procs",
            "/sys/fs/cgroup/foreground/cgroup.procs",
        ] {
            if collect_matching_pids_from_cgroup(cpuset_path, pkg, &mut candidates)
                && !candidates.is_empty()
            {
                break;
            }
        }
    }

    // 2. Walk /proc only when cpusets returned no PID, or when explicitly discovering game subprocesses.
    let should_scan_proc = candidates.is_empty() || (scan_subprocesses && candidates.len() < 2);
    if should_scan_proc && let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            if let Ok(file_name) = entry.file_name().into_string()
                && let Ok(pid) = file_name.parse::<i32>()
                && !candidates.contains(&pid)
                && verify_pid_package(pid, pkg)
            {
                candidates.push(pid);
            }
        }
    }

    // Use recent CPU deltas so long-lived idle processes do not win by lifetime totals.
    if candidates.len() > 1 {
        sort_pids_by_recent_cpu_activity(&mut candidates);
    }
    candidates
}

fn collect_matching_pids_from_cgroup(
    cpuset_path: &str,
    pkg: &str,
    candidates: &mut Vec<i32>,
) -> bool {
    let Ok(content) = fs::read_to_string(cpuset_path) else {
        return false;
    };
    for line in content.lines() {
        if let Ok(pid) = line.trim().parse::<i32>()
            && verify_pid_package(pid, pkg)
            && !candidates.contains(&pid)
        {
            candidates.push(pid);
        }
    }
    true
}

/// Find PID in Android's top-app cpuset cgroup matching `pkg`.
/// When multiple sub-processes match (e.g. wrapper stub vs `:UnityKillsMe`),
/// selects the process with highest CPU usage.
pub fn find_top_app_pid_pub(pkg: &str) -> Option<i32> {
    find_all_pids_by_package(pkg).into_iter().next()
}

/// Find PID for package without spawning subshells or executing pidof.
/// First inspects top-app cpuset, then scans in-memory `/proc` directly,
/// selecting the most active candidate to avoid idle launcher stubs.
pub fn find_pid_by_package(pkg: &str) -> Option<i32> {
    find_all_pids_by_package(pkg).into_iter().next()
}

/// Query the currently focused foreground package and its PID directly on Android.
/// Prioritizes zero-overhead Native Binder IPC without dumpsys.
pub fn query_current_foreground() -> Option<(String, Option<i32>)> {
    query_current_foreground_task().map(|t| (t.package, t.pid))
}

const CPUSET_TOP_APP_PATHS: &[&str] = &[
    "/dev/cpuset/top-app/cgroup.procs",
    "/dev/cpuset/top-app/tasks",
    "/sys/fs/cgroup/top-app/cgroup.procs",
    "/sys/fs/cgroup/top-app/tasks",
];

/// Query the currently focused foreground task including floating/freeform state.
/// Uses Native Binder (`activity_task`) first and falls back to kernel `cpuset` top-app,
/// without spawning `dumpsys` subshells.
pub fn query_current_foreground_task() -> Option<crate::platform::binder::ForegroundTask> {
    #[cfg(target_os = "android")]
    {
        if let Some(task) = crate::platform::binder::BinderClient::new()
            .get_foreground_task()
            .ok()
            .flatten()
        {
            return Some(task);
        }

        if let Some(task) = detect_foreground_task_from_cpuset() {
            tracing::debug!(
                target: "hannibomb::procfs",
                "cpuset fallback detected foreground: pkg={} pid={:?}",
                task.package,
                task.pid
            );
            return Some(task);
        }

        None
    }

    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

pub fn is_ignorable_system_proc(pkg: &str) -> bool {
    pkg == "system_server"
        || pkg == "surfaceflinger"
        || pkg == "zygote"
        || pkg == "zygote64"
        || pkg == "hannibomb"
        || pkg == "hannibombctl"
        || pkg == "sh"
        || pkg == "su"
        || pkg == "ksud"
        || pkg == "magisk"
        || pkg == "adbd"
        || pkg == "logd"
        || pkg.starts_with("android.hardware.")
        || pkg.starts_with("vendor.")
        || !pkg.contains('.')
}

/// Fallback foreground task detector using Android kernel cgroups (`top-app`).
///
/// On Android, ActivityManager Service (AMS) automatically assigns the focused foreground
/// application's threads and processes into the `top-app` cpuset.
/// This provides a robust, zero-IPC kernel-level fallback when Binder AIDL parcel layouts
/// shift between Android versions or OEM frameworks.
pub fn detect_foreground_task_from_cpuset() -> Option<crate::platform::binder::ForegroundTask> {
    detect_foreground_task_from_cpuset_paths(CPUSET_TOP_APP_PATHS)
}

/// Scan the specified cgroup/cpuset files for the highest-CPU active application process.
pub fn detect_foreground_task_from_cpuset_paths(
    paths: &[&str],
) -> Option<crate::platform::binder::ForegroundTask> {
    for cpuset_path in paths {
        let Ok(content) = fs::read_to_string(cpuset_path) else {
            continue;
        };

        let mut candidates: Vec<(i32, String)> = Vec::new();
        for line in content.lines() {
            let Ok(pid) = line.trim().parse::<i32>() else {
                continue;
            };
            if pid <= 0 {
                continue;
            }
            let Some(pkg) = get_process_package(pid) else {
                continue;
            };

            if is_ignorable_system_proc(&pkg) {
                continue;
            }

            candidates.push((pid, pkg));
        }

        if !candidates.is_empty() {
            let mut pids: Vec<i32> = candidates.iter().map(|(pid, _)| *pid).collect();
            sort_pids_by_recent_cpu_activity(&mut pids);
            let selected_pid = pids[0];
            let Some((pid, pkg)) = candidates
                .into_iter()
                .find(|(pid, _)| *pid == selected_pid)
            else {
                continue;
            };
            return Some(crate::platform::binder::ForegroundTask {
                package: pkg,
                pid: Some(pid),
                is_floating: false,
            });
        }
    }

    None
}

#[cfg(test)]
mod cpu_activity_tests {
    use super::{CpuActivityTracker, parse_pid_stat_counters};
    use std::time::{Duration, Instant};

    #[test]
    fn parses_stat_with_parentheses_in_process_name() {
        // The suffix fields follow Linux procfs /proc/<pid>/stat field ordering.
        let mut fields = vec!["S".to_string()];
        fields.extend((4..=13).map(|value| value.to_string()));
        fields.push("100".to_string()); // utime (field 14)
        fields.push("25".to_string()); // stime (field 15)
        fields.extend((16..=21).map(|value| value.to_string()));
        fields.push("9876".to_string()); // starttime (field 22)
        let stat = format!("123 (game(process)) {}", fields.join(" "));
        assert_eq!(parse_pid_stat_counters(&stat), Some((125, 9876)));
    }

    #[test]
    fn tracker_ranks_by_delta_and_resets_on_pid_reuse() {
        let mut tracker = CpuActivityTracker::default();
        let t0 = Instant::now();
        let first = tracker.update(&[(10, 100, 1), (20, 900, 2)], t0);
        assert_eq!(first.get(&10), Some(&0));
        assert_eq!(first.get(&20), Some(&0));

        let second = tracker.update(
            &[(10, 130, 1), (20, 910, 2)],
            t0 + Duration::from_millis(250),
        );
        assert_eq!(second.get(&10), Some(&120));
        assert_eq!(second.get(&20), Some(&40));

        let reused = tracker.update(
            &[(10, 5, 99), (20, 920, 2)],
            t0 + Duration::from_millis(500),
        );
        assert_eq!(reused.get(&10), Some(&0));
        assert_eq!(reused.get(&20), Some(&40));
    }
}
