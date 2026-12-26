//! Fan safety where the outcome depends on a GPU driver or on every single write, using a fake
//! NVML driver and a fake fan interface. The rest is in `tests/cooling.rs`.

use super::*;
use crate::fan::{FanCommand, FanCurveState};
use crate::gpu::VENDOR_NVIDIA;
use crate::gpu_power::{PowerLimitError, PowerLimits};
use crate::testutil::{add_card, write_file, TempTree};
use crate::wifi::WifiPowerSave;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const GPU: &str = "0000:01:00.0";
const CPU_TEMP: &str = "class/hwmon/hwmon1/temp1_input";
const FAN_SPEED: &str = "devices/platform/acer-wmi/nitro_sense/fan_speed";

/// GPU driver that only knows a temperature.
struct Thermometer(Arc<Mutex<f32>>);

impl NvmlApi for Thermometer {
    fn query_telemetry(&self, _: &str) -> Option<NvmlTelemetry> {
        let temp_c = Some(*self.0.lock().unwrap());
        Some(NvmlTelemetry { temp_c, ..NvmlTelemetry::default() })
    }
    fn power_limits(&self, _: &str) -> Result<PowerLimits, PowerLimitError> {
        Err(PowerLimitError::NotSupported)
    }
    fn set_power_limit_mw(&self, _: &str, _: u32) -> Result<(), PowerLimitError> {
        Err(PowerLimitError::NotSupported)
    }
    fn reset_locked_clocks(&self, _: &str) -> Result<(), PowerLimitError> {
        Err(PowerLimitError::NotSupported)
    }
}

/// Time as set by the test. Nothing is ever suspended.
#[derive(Clone, Default)]
struct Seconds(Arc<Mutex<u64>>);

impl Clock for Seconds {
    fn monotonic(&self) -> Duration {
        Duration::from_secs(*self.0.lock().unwrap())
    }
    fn boottime(&self) -> Duration {
        self.monotonic()
    }
}

#[derive(Default)]
struct FanState {
    current: Option<FanCommand>,
    writes: Vec<FanCommand>,
    refuses_writes: bool,
    refuses_manual_speeds: bool,
}

/// Fan interface that records what it is told.
#[derive(Clone, Default)]
struct FakeFans(Arc<Mutex<FanState>>);

impl FakeFans {
    /// Usable after a failed assertion, because dropping the backend writes once more.
    fn state(&self) -> MutexGuard<'_, FanState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl VendorExtension for FakeFans {
    fn name(&self) -> &'static str {
        "FakeFans"
    }
    fn augment_capabilities(&self, _: &mut DeviceCapabilities) {}
    fn sync_initial_config(&self, _: &mut PowerChordConfig) {}
    fn set_battery_charge_limit_80(&mut self, _: bool, _: bool) -> Result<(), CoreError> {
        Err(unsupported())
    }
    fn has_fan_control(&self) -> bool {
        true
    }
    fn read_fan_command(&self) -> Option<FanCommand> {
        self.state().current
    }
    fn apply_fan_command(&mut self, command: FanCommand, _: bool) -> Result<(), CoreError> {
        let mut state = self.state();
        state.writes.push(command);
        let manual = command != FanCommand::FIRMWARE;
        if state.refuses_writes || (manual && state.refuses_manual_speeds) {
            return Err(CoreError::InvalidParameter("refused".into()));
        }
        state.current = Some(command);
        Ok(())
    }
}

/// CPU at 62 °C, no GPU.
fn cpu_tree(label: &str) -> TempTree {
    let t = TempTree::new(label);
    write_file(&t.sys.join("class/hwmon/hwmon1/name"), "k10temp");
    write_file(&t.sys.join(CPU_TEMP), "62000");
    write_file(&t.sys.join("class/hwmon/hwmon1/temp1_label"), "Tctl");
    t
}

/// Backend with recording fans instead of the ones it would have found.
fn with_fans(t: &TempTree) -> (LinuxStandardBackend, FakeFans) {
    let mut b = LinuxStandardBackend::with_roots(t.sys.clone(), t.proc.clone(), None, false, false);
    let fans = FakeFans::default();
    fans.state().current = Some(FanCommand::FIRMWARE);
    b.vendor = Some(Box::new(fans.clone()));
    (b, fans)
}

#[test]
fn a_driver_found_later_is_not_controlled_from_a_cached_gpu_temperature() {
    let t = cpu_tree("late-fan-cached-gpu");
    let pci = add_card(&t.sys, "card1", GPU, VENDOR_NVIDIA, &[]);
    write_file(&pci.join("power/runtime_status"), "active");
    write_file(&pci.join("power/control"), "auto");
    let mut config = PowerChordConfig::default();
    config.active_profile_mut().fan_mode = FanMode::Custom;
    config.active_profile_mut().dgpu_policy = DgpuPolicy::OnDemand;
    let curve = config.active_profile().gpu_fan_curve.clone();
    let path = t.base.join("config.toml");
    config.save_to_path(&path).unwrap();

    let gpu_temp = Arc::new(Mutex::new(41.0));
    let (clock, sensor) = (Seconds::default(), gpu_temp.clone());
    let mut b = LinuxStandardBackend::with_parts(
        t.sys.clone(),
        t.proc.clone(),
        Some(path),
        false,
        true,
        Box::new(clock.clone()),
        Box::new(move || Some(Box::new(Thermometer(sensor.clone())) as Box<dyn NvmlApi>)),
    );
    // Nobody uses the GPU, so it is not asked again for a while. That is only shown.
    *clock.0.lock().unwrap() += 1;
    b.tick();
    let shown = b.telemetry.sensors.as_ref().unwrap().gpu_temp.clone();
    assert_eq!((shown.valid_value(), shown.age_ms), (Some(41.0), Some(1000)));
    assert_eq!(b.gpu_temp_now.status, SampleStatus::Stale);
    *gpu_temp.lock().unwrap() = 88.0;
    write_file(&t.sys.join(FAN_SPEED), "0,0\n");
    *clock.0.lock().unwrap() += 1;
    b.tick();
    let fans = fs::read_to_string(t.sys.join(FAN_SPEED)).unwrap();
    let (_, gpu_duty) = fans.trim().split_once(',').unwrap();
    let hot = FanCurveState::default().evaluate(&curve, 88.0).to_string();
    assert_eq!(gpu_duty, hot, "41 °C is no longer true");
}

#[test]
fn switching_between_healthy_custom_profiles_writes_only_the_new_speed() {
    let t = cpu_tree("custom-to-custom");
    let (mut b, fans) = with_fans(&t);
    for (chord, duty) in [(ChordId::Medium, 40), (ChordId::Max, 70)] {
        let curve = FanCurve::new(vec![crate::fan::FanPoint::new(40, duty)], 3);
        b.set_fan_curves(chord, curve.clone(), curve).unwrap();
    }
    b.set_chord(ChordId::Medium).unwrap();
    b.tick();
    fans.state().writes.clear();
    b.set_chord(ChordId::Max).unwrap();
    let new = FanCommand { cpu: Some(70), gpu: None };
    assert_eq!(fans.state().writes, [new]);

    // Without a temperature the old speed must not come back, not even for a moment.
    fs::remove_file(t.sys.join(CPU_TEMP)).unwrap();
    b.tick();
    fans.state().writes.clear();
    b.set_chord(ChordId::Medium).unwrap();
    assert!(fans.state().writes.iter().all(|w| *w == FanCommand::FIRMWARE));
}

#[test]
fn an_interface_that_refuses_writes_is_not_a_capability_but_still_retried() {
    let t = cpu_tree("refusing-fans");
    let (mut b, fans) = with_fans(&t);
    b.tick();
    assert!(b.capabilities().has_custom_fan_curve && b.capabilities().has_independent_fans);
    fans.state().refuses_writes = true;
    b.set_fan_mode(FanMode::Max).unwrap_err();
    for _ in 0..3 {
        assert!(!b.capabilities().has_custom_fan_curve && !b.capabilities().has_independent_fans);
        fans.state().writes.clear();
        b.tick();
        assert_eq!(fans.state().writes.last(), Some(&FanCommand::FIRMWARE));
    }
    fans.state().refuses_writes = false;
    b.tick();
    assert!(!b.capabilities().has_custom_fan_curve, "only the firmware mode is known to work");
    b.set_fan_mode(FanMode::Max).unwrap();
    assert!(b.capabilities().has_custom_fan_curve && b.capabilities().has_independent_fans);
}

#[test]
fn fan_control_is_not_offered_after_a_refused_speed_until_one_is_accepted() {
    let t = cpu_tree("refused-capability");
    write_file(&t.sys.join("class/power_supply/AC/type"), "Mains");
    let online = t.sys.join("class/power_supply/AC/online");
    write_file(&online, "1");
    let (mut b, fans) = with_fans(&t);
    b.config.automation.auto_low_on_battery = false;
    let offered = |b: &LinuxStandardBackend| {
        let caps = b.capabilities();
        assert_eq!(caps.has_custom_fan_curve, caps.has_independent_fans);
        caps.has_custom_fan_curve
    };
    b.tick();
    assert!(offered(&b));
    fans.state().refuses_manual_speeds = true;
    b.set_fan_mode(FanMode::Custom).unwrap_err();
    for _ in 0..20 {
        assert!(!offered(&b));
        b.tick();
        assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE));
    }
    // The speed is tried again every few ticks. Once taken, the interface works.
    fans.state().refuses_manual_speeds = false;
    for _ in 0..crate::cooling::RECOVERY_TICKS {
        b.tick();
    }
    assert_ne!(fans.state().current, Some(FanCommand::FIRMWARE));
    assert!(offered(&b));

    // Nothing is tried in firmware mode, so the refusal stands until the power source changes.
    fans.state().refuses_manual_speeds = true;
    b.set_fan_mode(FanMode::Max).unwrap_err();
    b.set_fan_mode(FanMode::Auto).unwrap();
    b.tick();
    assert!(!offered(&b));
    write_file(&online, "0");
    b.tick();
    assert!(offered(&b));
}

#[test]
fn a_refused_speed_is_retried_with_the_gpu_temperature_it_needs() {
    let t = cpu_tree("refused-gpu-curve");
    let pci = add_card(&t.sys, "card1", GPU, VENDOR_NVIDIA, &[]);
    write_file(&pci.join("power/runtime_status"), "active");
    let (mut b, fans) = with_fans(&t);
    b.enable_nvml = true;
    let sensor = Arc::new(Mutex::new(70.0));
    b.nvml_loader =
        Box::new(move || Some(Box::new(Thermometer(sensor.clone())) as Box<dyn NvmlApi>));
    b.close_nvml();
    b.config.active_profile_mut().dgpu_policy = DgpuPolicy::OnDemand;
    fans.state().refuses_manual_speeds = true;
    b.set_fan_mode(FanMode::Custom).unwrap_err();
    fans.state().refuses_manual_speeds = false;
    for _ in 0..crate::cooling::RECOVERY_TICKS {
        b.tick();
    }
    let speeds = fans.state().current.unwrap();
    assert!(speeds.cpu.is_some() && speeds.gpu.is_some(), "{speeds:?}");
}

#[test]
fn a_refused_speed_is_reported_although_the_firmware_took_over() {
    let t = cpu_tree("refused-speed");
    let (mut b, fans) = with_fans(&t);
    fans.state().refuses_manual_speeds = true;
    assert!(b.set_fan_mode(FanMode::Max).unwrap_err().to_string().contains("refused"));
    assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE));
    let status = b.snapshot().telemetry.sensors.unwrap().fan_control;
    assert_eq!(status.state, crate::cooling::FanControlState::Fallback);
}

#[test]
fn full_speed_set_elsewhere_is_not_overwritten_while_it_cannot_be_read() {
    let t = cpu_tree("unreadable-turbo");
    let (mut b, fans) = with_fans(&t);
    b.tick();
    fans.state().current = Some(FanCommand::MAX);
    b.tick();
    fans.state().writes.clear();
    fans.state().current = None;
    b.tick();
    b.set_chord_hold(Some(ChordId::Low)).unwrap();
    assert!(fans.state().writes.is_empty());
}

#[test]
fn a_hanging_wifi_tool_stops_neither_cooling_nor_shutdown() {
    let t = cpu_tree("hanging-iw");
    fs::create_dir_all(t.sys.join("class/net/wlan0/wireless")).unwrap();
    let (mut b, fans) = with_fans(&t);
    let (started, calls) = channel();
    let (release, gate) = channel::<()>();
    let hanging = Mutex::new((started, gate));
    let iw = move |_: &[&str]| {
        let tool = hanging.lock().unwrap();
        tool.0.send(()).unwrap();
        let _ = tool.1.recv();
        Err("iw zaman aşımına uğradı".to_string())
    };
    b.power.wifi = Some(WifiPowerSave::new(t.sys.clone(), Arc::new(iw)));
    b.set_chord(ChordId::Low).unwrap();
    assert!(b.config.active_profile().deep_power_save);
    calls.recv_timeout(Duration::from_secs(10)).unwrap();
    b.set_fan_mode(FanMode::Max).unwrap();
    b.tick();
    assert_eq!(fans.state().current, Some(FanCommand::MAX));
    let wifi = |b: &LinuxStandardBackend| {
        b.snapshot().controls.control(control_id::WIFI_POWER_SAVE).cloned()
    };
    assert_eq!(wifi(&b), None);

    // The outcome shows up with a later tick.
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let state = loop {
        b.tick();
        if let Some(state) = wifi(&b) {
            break state;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    };
    assert!(state.reason.unwrap().contains("zaman aşımı"));

    b.set_chord(ChordId::Low).unwrap();
    calls.recv_timeout(Duration::from_secs(10)).unwrap();
    b.set_chord(ChordId::Low).unwrap();
    b.shutdown().unwrap();
    assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE));
    assert!(b.power.wifi.is_none());
    drop(release);
    assert_eq!(calls.iter().count(), 0, "the queued request is dropped");
}
