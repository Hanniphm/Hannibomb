//! Stable AIDL Thermal HAL actuator and event-driven callback (`android.hardware.thermal.IThermal`).
//!
//! Connects directly to the vendor VINTF-stable Thermal HAL so temperature and
//! throttling updates arrive via push callback instead of repeated sysfs/Java polling.

#[cfg(target_os = "android")]
use std::sync::Arc;
#[cfg(target_os = "android")]
use std::sync::{OnceLock, RwLock};
use tokio::sync::watch;

pub use crate::core::telemetry::ThermalThrottling;

/// A named Thermal HAL sensor value and its reported severity.
#[derive(Debug, Clone)]
pub struct TemperatureSample {
    pub typ: i32,
    pub name: String,
    pub value: f32,
    pub severity: i32,
}

/// A Thermal HAL cooling device's type and mitigation state.
#[derive(Debug, Clone)]
pub struct CoolingSample {
    pub typ: i32,
    pub state: u64,
}

/// Static hot thresholds indexed by severity for a named sensor.
#[derive(Debug, Clone)]
pub struct TemperatureThreshold {
    pub typ: i32,
    pub name: String,
    pub hot: Vec<f32>,
}

#[cfg(target_os = "android")]
#[derive(Default)]
struct ThermalCache {
    state: ThermalHalState,
    temperatures: Vec<TemperatureSample>,
    cooling: Option<Vec<CoolingSample>>,
    thresholds: Arc<Vec<TemperatureThreshold>>,
    refreshed_at: Option<std::time::Instant>,
}

#[cfg(target_os = "android")]
impl ThermalCache {
    fn rebuild(&mut self) {
        self.state = ThermalHalState::from_samples(
            &self.temperatures,
            self.cooling.as_deref(),
            &self.thresholds,
        );
    }

    fn update(&mut self, sample: TemperatureSample) {
        if let Some(previous) = self
            .temperatures
            .iter_mut()
            .find(|s| s.typ == sample.typ && s.name == sample.name)
        {
            *previous = sample;
        } else if self.temperatures.len() < 256 {
            self.temperatures.push(sample);
        }
        self.refreshed_at = Some(std::time::Instant::now());
        self.rebuild();
    }
}

impl ThermalHalState {
    /// Aggregate current sensor readings; static thresholds never imply active mitigation.
    pub fn from_samples(
        temperatures: &[TemperatureSample],
        cooling_devices: Option<&[CoolingSample]>,
        thresholds: &[TemperatureThreshold],
    ) -> Self {
        let mut state = ThermalHalState::default();
        let valid_temperatures: Vec<&TemperatureSample> = temperatures
            .iter()
            .filter(|sample| {
                sample.value.is_finite() && sample.value > 0.0 && sample.value < 150.0
            })
            .collect();
        for sample in &valid_temperatures {
            state.apply_sample(sample.typ, sample.value, sample.severity);
        }
        state.throttling = valid_temperatures
            .iter()
            .map(|sample| ThrottlingSeverity::from_i32(sample.severity))
            .max()
            .unwrap_or_default();

        let has_valid_severity = valid_temperatures
            .iter()
            .any(|sample| (0..=6).contains(&sample.severity));
        let has_cooling_devices = cooling_devices.is_some_and(|samples| !samples.is_empty());
        let system_throttled = if has_valid_severity || has_cooling_devices {
            Some(
                valid_temperatures.iter().any(|sample| {
                    (0..=6).contains(&sample.severity) && sample.severity > 0
                }) || cooling_devices
                    .is_some_and(|samples| samples.iter().any(|sample| sample.state > 0)),
            )
        } else {
            None
        };
        let system_headroom_c = valid_temperatures
            .iter()
            .filter_map(|sample| {
                let threshold = thresholds
                    .iter()
                    .filter(|item| item.typ == sample.typ && item.name == sample.name)
                    .flat_map(|item| item.hot.iter().skip(1).copied())
                    .filter(|value| value.is_finite() && *value > 0.0 && *value < 150.0)
                    .min_by(f32::total_cmp)?;
                Some((threshold - sample.value).max(0.0))
            })
            .min_by(f32::total_cmp);
        state.throttling_info.system_throttled = system_throttled;
        state.throttling_info.system_headroom_c = system_headroom_c;
        for (typ, throttled, severity, cooling, threshold) in [
            (
                0,
                &mut state.throttling_info.cpu_throttled,
                &mut state.throttling_info.cpu_severity,
                &mut state.throttling_info.cpu_cooling_state,
                &mut state.throttling_info.cpu_threshold_c,
            ),
            (
                1,
                &mut state.throttling_info.gpu_throttled,
                &mut state.throttling_info.gpu_severity,
                &mut state.throttling_info.gpu_cooling_state,
                &mut state.throttling_info.gpu_threshold_c,
            ),
        ] {
            *severity = valid_temperatures
                .iter()
                .filter(|s| s.typ == typ && (0..=6).contains(&s.severity))
                .map(|s| s.severity)
                .max();
            *cooling = cooling_devices.and_then(|samples| {
                samples
                    .iter()
                    .filter(|s| s.typ == typ + 2)
                    .map(|s| s.state)
                    .max()
            });
            *throttled = match (*severity, *cooling) {
                (None, None) => None,
                (s, c) => Some(s.is_some_and(|s| s > 0) || c.is_some_and(|s| s > 0)),
            };
            *threshold = thresholds
                .iter()
                .filter(|t| {
                    t.typ == typ
                        && valid_temperatures
                            .iter()
                            .any(|s| s.typ == t.typ && s.name == t.name)
                })
                .flat_map(|t| t.hot.iter().skip(1).copied())
                .filter(|t| t.is_finite() && *t > 0.0 && *t < 150.0)
                .min_by(f32::total_cmp);
        }
        state
    }
}

pub const THERMAL_HAL_SERVICE: &str = "android.hardware.thermal.IThermal/default";
pub const THERMAL_CALLBACK_DESCRIPTOR: &str = "android.hardware.thermal.IThermalChangedCallback";

/// Stable AIDL `android.hardware.thermal.TemperatureType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum TemperatureType {
    Unknown = -1,
    Cpu = 0,
    Gpu = 1,
    Battery = 2,
    Skin = 3,
    PowerAmplifier = 4,
    BclVoltage = 5,
    BclCurrent = 6,
    BclPercentage = 7,
    Npu = 8,
    Tpu = 9,
    Display = 10,
    Modem = 11,
    Soc = 12,
    Wifi = 13,
    Camera = 14,
}

/// Stable AIDL `android.hardware.thermal.ThrottlingSeverity`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum ThrottlingSeverity {
    #[default]
    None = 0,
    Light = 1,
    Moderate = 2,
    Severe = 3,
    Critical = 4,
    Emergency = 5,
    Shutdown = 6,
}

impl ThrottlingSeverity {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => Self::Light,
            2 => Self::Moderate,
            3 => Self::Severe,
            4 => Self::Critical,
            5 => Self::Emergency,
            6 => Self::Shutdown,
            _ => Self::None,
        }
    }
}

/// Latest thermal reading published by the Stable AIDL Thermal HAL.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ThermalHalState {
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub skin_temp_c: Option<f32>,
    pub throttling: ThrottlingSeverity,
    pub throttling_info: ThermalThrottling,
}

impl ThermalHalState {
    pub fn apply_sample(&mut self, temp_type: i32, value_c: f32, severity: i32) {
        if !(value_c > 0.0 && value_c < 150.0) {
            return;
        }
        match temp_type {
            0 | 12 => {
                // CPU or SoC
                self.cpu_temp_c = Some(self.cpu_temp_c.map_or(value_c, |prev| prev.max(value_c)));
            }
            1 => {
                // GPU
                self.gpu_temp_c = Some(self.gpu_temp_c.map_or(value_c, |prev| prev.max(value_c)));
            }
            3 => {
                // Skin
                self.skin_temp_c = Some(self.skin_temp_c.map_or(value_c, |prev| prev.max(value_c)));
            }
            _ => {}
        }
        let sev = ThrottlingSeverity::from_i32(severity);
        if sev > self.throttling {
            self.throttling = sev;
        } else if temp_type == 3 {
            // Skin sensor is the primary throttling driver; allow severity recovery.
            self.throttling = sev;
        }
    }
}

#[cfg(target_os = "android")]
static THERMAL_HAL_CACHE: OnceLock<RwLock<ThermalCache>> = OnceLock::new();

#[cfg(target_os = "android")]
fn cache_lock() -> &'static RwLock<ThermalCache> {
    THERMAL_HAL_CACHE.get_or_init(|| RwLock::new(ThermalCache::default()))
}

/// Reuse a recent HAL snapshot for up to 500 ms, including callback updates.
pub fn cached_thermal_hal_state() -> Option<ThermalHalState> {
    #[cfg(target_os = "android")]
    {
        let cache = cache_lock().read().ok()?;
        if cache.refreshed_at?.elapsed() > std::time::Duration::from_millis(500) {
            return None;
        }
        let state = cache.state;
        if state.cpu_temp_c.is_some()
            || state.gpu_temp_c.is_some()
            || state.skin_temp_c.is_some()
            || state.throttling_info.system_throttled.is_some()
            || state.throttling_info.system_headroom_c.is_some()
        {
            Some(state)
        } else {
            None
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// Query current CPU/GPU/Skin temperatures directly from Stable AIDL `IThermal/default`.
pub fn query_thermal_hal_temperatures() -> Option<ThermalHalState> {
    #[cfg(target_os = "android")]
    {
        if !crate::platform::binder::ensure_initialized() {
            return None;
        }
        let svc = rsbinder::hub::check_service(THERMAL_HAL_SERVICE)?;
        let proxy = svc.as_proxy()?;

        // TRANSACTION_getTemperatures = 3
        let data = proxy.prepare_transact(true).ok()?;
        let mut rep = proxy.submit_transact(3, &data, 0).ok()??;
        let ex = rep.read_i32().ok()?;
        if ex != 0 {
            return None;
        }
        let temperatures = read_temperatures(&mut rep).ok()?;
        let cooling = (|| {
            let data = proxy.prepare_transact(true).ok()?;
            let mut reply = proxy.submit_transact(1, &data, 0).ok()??;
            if reply.read_i32().ok()? != 0 {
                return None;
            }
            read_cooling_devices(&mut reply).ok()
        })();
        static THRESHOLDS: OnceLock<Arc<Vec<TemperatureThreshold>>> = OnceLock::new();
        let thresholds = match THRESHOLDS.get() {
            Some(t) => t.clone(),
            None => (|| {
                let data = proxy.prepare_transact(true).ok()?;
                let mut reply = proxy.submit_transact(5, &data, 0).ok()??;
                if reply.read_i32().ok()? != 0 {
                    return None;
                }
                let thresholds = Arc::new(read_thresholds(&mut reply).ok()?);
                let _ = THRESHOLDS.set(thresholds.clone());
                Some(thresholds)
            })()
            .unwrap_or_default(),
        };
        let mut guard = cache_lock().write().ok()?;
        guard.temperatures = temperatures;
        guard.cooling = cooling;
        guard.thresholds = thresholds;
        guard.refreshed_at = Some(std::time::Instant::now());
        guard.rebuild();
        Some(guard.state)
    }

    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// Register a VINTF-stable `IThermalChangedCallback` with `IThermal/default`.
/// Returns a Tokio `watch::Receiver` that wakes whenever the Thermal HAL pushes an update.
pub fn start_thermal_hal_watcher() -> Option<watch::Receiver<ThermalHalState>> {
    let initial = query_thermal_hal_temperatures().unwrap_or_default();
    let (tx, rx) = watch::channel(initial);

    #[cfg(target_os = "android")]
    {
        if !crate::platform::binder::ensure_thread_pool_started() {
            return None;
        }
        let svc = rsbinder::hub::check_service(THERMAL_HAL_SERVICE)?;
        let proxy = svc.as_proxy()?;

        let stub = ThermalChangedCallbackStub { tx };
        let binder = rsbinder::Binder::new_with_stability(stub, rsbinder::Stability::Vintf);
        let sibinder = rsbinder::Interface::as_binder(&binder);

        // IThermal AIDL declares six getters before callback registration.
        let mut data = proxy.prepare_transact(true).ok()?;
        data.write(&sibinder).ok()?;
        let reply = proxy.submit_transact(7, &data, 0).ok()??;
        {
            let mut rep = reply;
            let ex = rep.read_i32().ok()?;
            if ex != 0 {
                tracing::debug!(
                    target: "hannibomb::thermal",
                    "IThermal.registerThermalChangedCallback rejected (ex={ex})"
                );
                return None;
            }
        }

        // Keep the strong Binder reference alive for the lifetime of the daemon.
        let _ = REGISTERED_CALLBACK.set(sibinder);
        tracing::info!(
            target: "hannibomb::thermal",
            "Registered Stable AIDL IThermalChangedCallback (event-driven)"
        );
        Some(rx)
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (tx, rx);
        None
    }
}

#[cfg(target_os = "android")]
static REGISTERED_CALLBACK: OnceLock<rsbinder::SIBinder> = OnceLock::new();

#[cfg(target_os = "android")]
struct ThermalChangedCallbackStub {
    tx: watch::Sender<ThermalHalState>,
}

#[cfg(target_os = "android")]
impl rsbinder::Remotable for ThermalChangedCallbackStub {
    fn descriptor() -> &'static str {
        THERMAL_CALLBACK_DESCRIPTOR
    }

    fn on_transact(
        &self,
        code: rsbinder::TransactionCode,
        reader: &mut rsbinder::Parcel,
        _reply: &mut rsbinder::Parcel,
    ) -> rsbinder::Result<()> {
        // TRANSACTION_notifyThrottling = 1 (oneway void notifyThrottling(in Temperature))
        if code != 1 {
            return Err(rsbinder::StatusCode::UnknownTransaction);
        }
        let is_present = reader.read_i32()?;
        if is_present == 0 {
            return Ok(());
        }
        let sample = read_temperature(reader)?;
        let updated = {
            let Ok(mut guard) = cache_lock().write() else {
                return Ok(());
            };
            guard.update(sample);
            guard.state
        };
        self.tx.send_replace(updated);
        Ok(())
    }

    fn on_dump(&self, _writer: &mut dyn std::io::Write, _args: &[String]) -> rsbinder::Result<()> {
        Ok(())
    }
}

fn read_count(p: &mut rsbinder::Parcel, max: i32) -> rsbinder::Result<i32> {
    let count = p.read_i32()?;
    if !(0..=max).contains(&count) {
        return Err(rsbinder::StatusCode::BadValue);
    }
    Ok(count)
}

fn read_temperature(p: &mut rsbinder::Parcel) -> rsbinder::Result<TemperatureSample> {
    let mut sample = TemperatureSample {
        typ: -1,
        name: String::new(),
        value: f32::NAN,
        severity: -1,
    };
    p.sized_read(|p| {
        sample.typ = p.read_i32()?;
        sample.name = p.read()?;
        sample.value = p.read_f32()?;
        sample.severity = p.read_i32()?;
        Ok(())
    })?;
    Ok(sample)
}

/// Decode the bounded Stable AIDL Temperature array in an IThermal reply.
pub fn read_temperatures(p: &mut rsbinder::Parcel) -> rsbinder::Result<Vec<TemperatureSample>> {
    let count = read_count(p, 256)?;
    let mut samples = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if p.read_i32()? != 0 {
            samples.push(read_temperature(p)?);
        }
    }
    Ok(samples)
}

/// Decode cooling states while allowing newer Stable AIDL trailing fields.
pub fn read_cooling_devices(p: &mut rsbinder::Parcel) -> rsbinder::Result<Vec<CoolingSample>> {
    let count = read_count(p, 256)?;
    let mut samples = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if p.read_i32()? == 0 {
            continue;
        }
        let mut sample = None;
        p.sized_read(|p| {
            let typ = p.read_i32()?;
            let _: String = p.read()?;
            let value = p.read_i64()?;
            if value >= 0 {
                sample = Some(CoolingSample {
                    typ,
                    state: value as u64,
                });
            }
            Ok(())
        })?;
        if let Some(sample) = sample {
            samples.push(sample);
        }
    }
    Ok(samples)
}

/// Decode static temperature thresholds with bounded sensor and severity counts.
pub fn read_thresholds(p: &mut rsbinder::Parcel) -> rsbinder::Result<Vec<TemperatureThreshold>> {
    let count = read_count(p, 256)?;
    let mut thresholds = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if p.read_i32()? == 0 {
            continue;
        }
        let mut threshold = TemperatureThreshold {
            typ: -1,
            name: String::new(),
            hot: Vec::new(),
        };
        p.sized_read(|p| {
            threshold.typ = p.read_i32()?;
            threshold.name = p.read()?;
            for index in 0..2 {
                let count = p.read_i32()?;
                if !(-1..=32).contains(&count) {
                    return Err(rsbinder::StatusCode::BadValue);
                }
                for _ in 0..count {
                    let value = p.read_f32()?;
                    if index == 0 {
                        threshold.hot.push(value);
                    }
                }
            }
            Ok(())
        })?;
        thresholds.push(threshold);
    }
    Ok(thresholds)
}

#[cfg(test)]
mod aggregate_tests {
    use super::{CoolingSample, TemperatureSample, TemperatureThreshold, ThermalHalState};

    fn sample(typ: i32, name: &str, value: f32, severity: i32) -> TemperatureSample {
        TemperatureSample {
            typ,
            name: name.to_owned(),
            value,
            severity,
        }
    }

    #[test]
    fn generic_npu_sensor_supplies_system_status_and_headroom() {
        let temperatures = [sample(8, "npu-thermal", 70.0, 0)];
        let thresholds = [TemperatureThreshold {
            typ: 8,
            name: "npu-thermal".to_owned(),
            hot: vec![0.0, 85.0, 95.0],
        }];
        let state = ThermalHalState::from_samples(&temperatures, Some(&[]), &thresholds);

        assert_eq!(state.cpu_temp_c, None);
        assert_eq!(state.gpu_temp_c, None);
        assert_eq!(state.throttling_info.system_throttled, Some(false));
        assert_eq!(state.throttling_info.system_headroom_c, Some(15.0));
    }

    #[test]
    fn generic_sensor_severity_and_cooling_device_mark_system_throttled() {
        let throttled = [sample(11, "modem", 72.0, 3)];
        let state = ThermalHalState::from_samples(&throttled, None, &[]);
        assert_eq!(state.throttling_info.system_throttled, Some(true));

        let nominal = [sample(10, "display", 40.0, 0)];
        let cooling = [CoolingSample { typ: 9, state: 2 }];
        let state = ThermalHalState::from_samples(&nominal, Some(&cooling), &[]);
        assert_eq!(state.throttling_info.system_throttled, Some(true));
    }

    #[test]
    fn invalid_generic_sensor_values_do_not_create_thermal_availability() {
        let invalid = [sample(8, "npu-thermal", f32::NAN, 5)];
        let state = ThermalHalState::from_samples(&invalid, None, &[]);
        assert_eq!(state.throttling_info.system_throttled, None);
        assert_eq!(state.throttling_info.system_headroom_c, None);
    }
}
