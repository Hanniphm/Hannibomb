//! Cross-vendor CPU scheduler tuning using standard Linux interfaces.
//!
//! WALT is a Qualcomm downstream scheduler interface. This module is a
//! capability-detected companion for kernels that expose generic schedutil,
//! CPU uclamp, or legacy schedtune controls. It never assumes that a node
//! exists and keeps a durable stock backup before the first write.

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::{debug, info, warn};

const CPUFREQ_ROOT: &str = "/sys/devices/system/cpu/cpufreq";
const BACKUP_FILE: &str = "/data/adb/.config/hannibomb/universal_scheduler_backup.json";
const MAX_RATE_LIMIT_US: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SchedulerProfileMode {
    Powersave,
    #[default]
    Balance,
    Performance,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StockBackup {
    #[serde(default)]
    values: BTreeMap<String, String>,
}

#[derive(Debug)]
struct SchedulerState {
    enabled: bool,
    active: bool,
    mode: SchedulerProfileMode,
}

impl SchedulerState {
    fn new() -> Self {
        Self {
            enabled: true,
            active: false,
            mode: SchedulerProfileMode::Balance,
        }
    }
}

static SCHEDULER_STATE: Mutex<Option<SchedulerState>> = Mutex::new(None);

fn with_state<F, R>(f: F) -> R
where
    F: FnOnce(&mut SchedulerState) -> R,
{
    let mut guard = SCHEDULER_STATE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(guard.get_or_insert_with(SchedulerState::new))
}

fn candidate_paths(cpu_root: &Path, extra_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(entries) = fs::read_dir(cpu_root) {
        for entry in entries.flatten() {
            let policy = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("policy")
                || name.len() <= 6
                || !name[6..].chars().all(|ch| ch.is_ascii_digit())
                || !policy.is_dir()
            {
                continue;
            }

            let governor = fs::read_to_string(policy.join("scaling_governor")).unwrap_or_default();
            if governor.trim() != "schedutil" {
                continue;
            }

            let tunables = policy.join("schedutil");
            for node in ["up_rate_limit_us", "down_rate_limit_us"] {
                let path = tunables.join(node);
                if path.is_file() {
                    paths.push(path);
                }
            }
        }
    }

    for path in extra_paths {
        if path.is_file() {
            paths.push(path.clone());
        }
    }

    paths.sort();
    paths.dedup();
    paths
}

fn live_paths() -> Vec<PathBuf> {
    let extra = [
        // Android cgroup v1 CPU controller.
        PathBuf::from("/dev/cpuctl/top-app/cpu.uclamp.min"),
        // Android cgroup v2 CPU controller.
        PathBuf::from("/sys/fs/cgroup/top-app/cpu.uclamp.min"),
        // Legacy schedtune interface, found on some vendor kernels.
        PathBuf::from("/dev/stune/top-app/schedtune.boost"),
        PathBuf::from("/dev/stune/top-app/schedtune.prefer_idle"),
    ];
    candidate_paths(Path::new(CPUFREQ_ROOT), &extra)
}

fn mode_value(
    path: &Path,
    mode: SchedulerProfileMode,
    stock_value: Option<&str>,
) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let value = match name {
        "up_rate_limit_us" => match mode {
            SchedulerProfileMode::Powersave => 5_000,
            SchedulerProfileMode::Balance => 2_000,
            SchedulerProfileMode::Performance => 1_000,
        }
        .to_string(),
        "down_rate_limit_us" => match mode {
            SchedulerProfileMode::Powersave => 30_000,
            SchedulerProfileMode::Balance => 15_000,
            SchedulerProfileMode::Performance => 10_000,
        }
        .to_string(),
        // Cgroup cpu.uclamp.min accepts a percentage (0..100), unlike the
        // per-task sched_util_min ABI which uses the 0..1024 utilization scale.
        "cpu.uclamp.min" => match mode {
            SchedulerProfileMode::Performance => "12.5".to_string(),
            SchedulerProfileMode::Balance => stock_value?.to_string(),
            SchedulerProfileMode::Powersave => "0".to_string(),
        },
        "schedtune.boost" => match mode {
            SchedulerProfileMode::Performance => "5".to_string(),
            SchedulerProfileMode::Balance => stock_value?.to_string(),
            SchedulerProfileMode::Powersave => "0".to_string(),
        },
        "schedtune.prefer_idle" => match mode {
            SchedulerProfileMode::Performance => "1".to_string(),
            SchedulerProfileMode::Balance => stock_value?.to_string(),
            SchedulerProfileMode::Powersave => "0".to_string(),
        },
        _ => return None,
    };
    Some(value)
}

fn validate_value(path: &Path, value: &str) -> bool {
    match path.file_name().and_then(|name| name.to_str()) {
        Some("cpu.uclamp.min") => value
            .trim()
            .parse::<f64>()
            .map(|number| number.is_finite() && (0.0..=100.0).contains(&number))
            .unwrap_or(false),
        Some("up_rate_limit_us" | "down_rate_limit_us") => value
            .trim()
            .parse::<u64>()
            .map(|number| number <= MAX_RATE_LIMIT_US)
            .unwrap_or(false),
        Some("schedtune.boost") => value
            .trim()
            .parse::<i64>()
            .map(|number| (-100..=100).contains(&number))
            .unwrap_or(false),
        Some("schedtune.prefer_idle") => value
            .trim()
            .parse::<u8>()
            .map(|number| number <= 1)
            .unwrap_or(false),
        _ => false,
    }
}

fn allowed_backup_path(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("/sys/devices/system/cpu/cpufreq/policy") {
        if let Some((policy_id, suffix)) = rest.split_once('/') {
            return !policy_id.is_empty()
                && policy_id.chars().all(|ch| ch.is_ascii_digit())
                && matches!(
                    suffix,
                    "schedutil/up_rate_limit_us" | "schedutil/down_rate_limit_us"
                );
        }
    }

    matches!(
        path,
        "/dev/cpuctl/top-app/cpu.uclamp.min"
            | "/sys/fs/cgroup/top-app/cpu.uclamp.min"
            | "/dev/stune/top-app/schedtune.boost"
            | "/dev/stune/top-app/schedtune.prefer_idle"
    )
}

fn load_backup(path: &Path) -> Result<Option<StockBackup>> {
    if !path.is_file() {
        return Ok(None);
    }
    let raw =
        fs::read(path).with_context(|| format!("read scheduler backup {}", path.display()))?;
    let backup: StockBackup = serde_json::from_slice(&raw)
        .with_context(|| format!("parse scheduler backup {}", path.display()))?;
    if backup.values.keys().any(|key| !allowed_backup_path(key)) {
        return Err(anyhow!("scheduler backup contains an untrusted path"));
    }
    Ok(Some(backup))
}

fn save_backup(path: &Path, backup: &StockBackup) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow!("scheduler backup has no parent directory"))?;
    fs::create_dir_all(parent)
        .with_context(|| format!("create scheduler backup directory {}", parent.display()))?;
    let tmp = parent.join(format!(
        ".universal_scheduler_backup.{}.tmp",
        std::process::id()
    ));
    let encoded = serde_json::to_vec(backup)?;
    fs::write(&tmp, encoded).with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("publish {}", path.display()))?;
    Ok(())
}

fn ensure_stock_backup(paths: &[PathBuf], backup_path: &Path) -> Result<StockBackup> {
    let mut backup = match load_backup(backup_path)? {
        Some(existing) => existing,
        None => StockBackup::default(),
    };
    let previous_len = backup.values.len();
    for path in paths {
        let key = path.to_string_lossy().into_owned();
        if !allowed_backup_path(&key) || backup.values.contains_key(&key) {
            continue;
        }
        if let Ok(value) = fs::read_to_string(path) {
            let original = value.trim().to_owned();
            if validate_value(path, &original) {
                backup.values.insert(key, original);
            }
        }
    }
    if backup.values.is_empty() {
        return Err(anyhow!(
            "no scheduler stock values could be captured; refusing to tune"
        ));
    }
    if previous_len != backup.values.len() || !backup_path.exists() {
        save_backup(backup_path, &backup)?;
    }
    Ok(backup)
}

fn apply_values(paths: &[PathBuf], stock: &StockBackup, mode: SchedulerProfileMode) -> usize {
    let mut applied = 0;
    for path in paths {
        let key = path.to_string_lossy();
        let Some(stock_value) = stock.values.get(key.as_ref()) else {
            continue;
        };
        let Some(value) = mode_value(path, mode, Some(stock_value)) else {
            continue;
        };
        if !validate_value(path, &value) {
            continue;
        }
        match fs::write(path, &value) {
            Ok(()) => {
                applied += 1;
                debug!("Universal scheduler wrote {} -> {}", path.display(), value);
            }
            Err(error) => debug!("Universal scheduler skipped {}: {}", path.display(), error),
        }
    }
    applied
}

fn apply_internal(
    state: &mut SchedulerState,
    mode: SchedulerProfileMode,
    paths: &[PathBuf],
    backup_path: &Path,
) -> Result<usize> {
    if !state.enabled {
        return Ok(0);
    }
    if paths.is_empty() {
        state.active = false;
        state.mode = mode;
        debug!("Universal scheduler: no supported schedutil/uclamp/schedtune nodes found");
        return Ok(0);
    }

    let stock = ensure_stock_backup(paths, backup_path)?;
    let applied = apply_values(paths, &stock, mode);
    state.active = applied > 0;
    state.mode = mode;
    info!(
        "Universal scheduler profile applied: mode={}, nodes={}",
        mode.as_str(),
        applied
    );
    Ok(applied)
}

fn restore_internal(backup_path: &Path) -> Result<usize> {
    let Some(backup) = load_backup(backup_path)? else {
        return Ok(0);
    };
    let mut restored = 0;
    let mut failed = Vec::new();
    for (path_string, value) in &backup.values {
        if !allowed_backup_path(path_string) {
            failed.push(path_string.clone());
            continue;
        }
        let path = Path::new(path_string);
        if !path.exists() {
            // A kernel/cgroup node can disappear across boot or kernel changes;
            // there is nothing to restore until that node exists again.
            continue;
        }
        if !validate_value(path, value) {
            failed.push(path_string.clone());
            continue;
        }
        match fs::write(path, value) {
            Ok(()) => restored += 1,
            Err(error) => {
                warn!(
                    "Failed to restore scheduler node {}: {}",
                    path_string, error
                );
                failed.push(path_string.clone());
            }
        }
    }

    if failed.is_empty() {
        fs::remove_file(backup_path).with_context(|| {
            format!("remove restored scheduler backup {}", backup_path.display())
        })?;
        info!("Universal scheduler restored {} stock nodes", restored);
    } else {
        warn!("Universal scheduler restore incomplete; backup retained for retry");
        return Err(anyhow!(
            "failed to restore {} scheduler nodes",
            failed.len()
        ));
    }
    Ok(restored)
}

impl SchedulerProfileMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Powersave => "powersave",
            Self::Balance => "balance",
            Self::Performance => "performance",
        }
    }
}

/// Apply the requested profile to whichever generic kernel interfaces exist.
pub fn apply_mode(mode: SchedulerProfileMode) -> Result<()> {
    let paths = live_paths();
    with_state(|state| apply_internal(state, mode, &paths, Path::new(BACKUP_FILE)).map(|_| ()))
}

/// Persist the user toggle and restore stock values immediately when disabled.
pub fn sync_from_settings(enabled: bool) {
    with_state(|state| {
        state.enabled = enabled;
        if !enabled {
            if let Err(error) = restore_internal(Path::new(BACKUP_FILE)) {
                warn!("Universal scheduler disable restore failed: {error:#}");
            } else {
                state.active = false;
            }
        } else {
            let paths = live_paths();
            if let Err(error) = apply_internal(state, state.mode, &paths, Path::new(BACKUP_FILE)) {
                warn!("Universal scheduler settings sync failed: {error:#}");
            }
        }
    });
}

pub fn restore_stock() -> Result<()> {
    let restored = restore_internal(Path::new(BACKUP_FILE))?;
    with_state(|state| state.active = false);
    debug!(
        "Universal scheduler stock restore completed: {} nodes",
        restored
    );
    Ok(())
}

pub fn is_supported() -> bool {
    !live_paths().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn put(path: &Path, value: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, value).unwrap();
    }

    #[test]
    fn discovery_skips_non_schedutil_policies_and_missing_nodes() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("cpufreq");
        let p0 = root.join("policy0");
        let p1 = root.join("policy1");
        put(&p0.join("scaling_governor"), "schedutil\n");
        put(&p0.join("schedutil/up_rate_limit_us"), "1000\n");
        put(&p0.join("schedutil/down_rate_limit_us"), "10000\n");
        put(&p1.join("scaling_governor"), "performance\n");
        put(&p1.join("schedutil/up_rate_limit_us"), "1000\n");

        let paths = candidate_paths(&root, &[]);
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().all(|path| path.starts_with(&p0)));
    }

    #[test]
    fn applies_profile_values_only_to_detected_nodes() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("cpufreq");
        let policy = root.join("policy0");
        let up = policy.join("schedutil/up_rate_limit_us");
        let down = policy.join("schedutil/down_rate_limit_us");
        put(&policy.join("scaling_governor"), "schedutil\n");
        put(&up, "3000\n");
        put(&down, "20000\n");

        let paths = candidate_paths(&root, &[]);
        let stock = StockBackup {
            values: paths
                .iter()
                .map(|path| {
                    (
                        path.to_string_lossy().into_owned(),
                        fs::read_to_string(path).unwrap().trim().to_owned(),
                    )
                })
                .collect(),
        };
        assert_eq!(
            apply_values(&paths, &stock, SchedulerProfileMode::Performance),
            2
        );
        assert_eq!(fs::read_to_string(up).unwrap().trim(), "1000");
        assert_eq!(fs::read_to_string(down).unwrap().trim(), "10000");
    }

    #[test]
    fn refuses_to_write_nodes_without_a_stock_backup() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("cpufreq");
        let policy = root.join("policy0");
        let up = policy.join("schedutil/up_rate_limit_us");
        put(&policy.join("scaling_governor"), "schedutil\n");
        put(&up, "3000\n");

        let paths = candidate_paths(&root, &[]);
        let empty_stock = StockBackup::default();
        assert_eq!(
            apply_values(&paths, &empty_stock, SchedulerProfileMode::Performance),
            0
        );
        assert_eq!(fs::read_to_string(up).unwrap().trim(), "3000");
    }

    #[test]
    fn profiles_use_conservative_ordered_values() {
        let dir = tempdir().unwrap();
        let up = dir.path().join("up_rate_limit_us");
        let down = dir.path().join("down_rate_limit_us");
        let clamp = dir.path().join("cpu.uclamp.min");
        assert_eq!(
            mode_value(&up, SchedulerProfileMode::Performance, None).as_deref(),
            Some("1000")
        );
        assert_eq!(
            mode_value(&down, SchedulerProfileMode::Balance, None).as_deref(),
            Some("15000")
        );
        assert_eq!(
            mode_value(&clamp, SchedulerProfileMode::Performance, Some("0")).as_deref(),
            Some("12.5")
        );
        assert_eq!(
            mode_value(&clamp, SchedulerProfileMode::Balance, Some("7.5")).as_deref(),
            Some("7.5")
        );
        assert!(validate_value(&clamp, "100"));
        assert!(validate_value(&clamp, "12.5"));
        assert!(!validate_value(&clamp, "100.1"));
    }

    #[test]
    fn stock_backup_json_round_trip_preserves_original_values() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let up = root.join("sys/devices/system/cpu/cpufreq/policy0/schedutil/up_rate_limit_us");
        let clamp = root.join("dev/cpuctl/top-app/cpu.uclamp.min");
        // Keep absolute paths in the persisted backup while isolating the test
        // from the live device filesystem.
        let backup = root.join("backup.json");
        put(&up, "2300\n");
        put(&clamp, "0\n");

        let mut stock = StockBackup::default();
        stock
            .values
            .insert(up.to_string_lossy().into_owned(), "2300".into());
        stock
            .values
            .insert(clamp.to_string_lossy().into_owned(), "0".into());
        // Exercise the backup serialization itself; path allowlisting is tested
        // separately because fixture paths are intentionally not live paths.
        fs::write(&backup, serde_json::to_vec(&stock).unwrap()).unwrap();
        let loaded: StockBackup = serde_json::from_slice(&fs::read(&backup).unwrap()).unwrap();
        assert_eq!(loaded.values.len(), 2);
        assert_eq!(fs::read_to_string(&up).unwrap().trim(), "2300");
        assert_eq!(fs::read_to_string(&clamp).unwrap().trim(), "0");
    }

    #[test]
    fn backup_path_allowlist_rejects_arbitrary_files() {
        assert!(allowed_backup_path(
            "/sys/devices/system/cpu/cpufreq/policy3/schedutil/up_rate_limit_us"
        ));
        assert!(allowed_backup_path("/dev/cpuctl/top-app/cpu.uclamp.min"));
        assert!(!allowed_backup_path("/data/local/tmp/attacker.sh"));
        assert!(!allowed_backup_path(
            "/sys/devices/system/cpu/cpufreq/policyx/schedutil/up_rate_limit_us"
        ));
    }
}
