//! Fan safety where the outcome depends on a GPU driver or on every single write, using a fake
//! NVML driver and a fake fan interface. The rest is in `tests/cooling.rs`.

use super::*;
use crate::control::fault::{self, Fault};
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

/// GPU driver with one temperature per address.
#[derive(Clone, Default)]
struct Thermometers {
    temps: Arc<Mutex<BTreeMap<String, f32>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Thermometers {
    fn set(&self, bdf: &str, temp: f32) {
        self.temps.lock().unwrap().insert(bdf.to_string(), temp);
    }
}

impl NvmlApi for Thermometers {
    fn query_telemetry(&self, bdf: &str) -> Option<NvmlTelemetry> {
        self.asked.lock().unwrap().push(bdf.to_string());
        let temp_c = self.temps.lock().unwrap().get(bdf).copied();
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

const EXTERNAL: &str = "0000:41:00.0";

/// An awake NVIDIA GPU, behind an external port or not.
fn plug_in(t: &TempTree, card: &str, bdf: &str, external: bool) -> PathBuf {
    let pci = add_card(&t.sys, card, bdf, VENDOR_NVIDIA, &[]);
    if external {
        write_file(&pci.join("removable"), "removable");
    }
    write_file(&pci.join("power/runtime_status"), "active");
    write_file(&pci.join("power/control"), "auto");
    pci
}

fn unplug(t: &TempTree, card: &str, bdf: &str) {
    fs::remove_dir_all(t.sys.join("class/drm").join(card)).unwrap();
    fs::remove_dir_all(t.sys.join("bus/pci/devices").join(bdf)).unwrap();
}

/// Backend with recording fans and a GPU driver, following its curves.
fn with_gpu_curve(t: &TempTree) -> (LinuxStandardBackend, FakeFans, Thermometers) {
    let (mut b, fans) = with_fans(t);
    let driver = Thermometers::default();
    let loaded = driver.clone();
    b.enable_nvml = true;
    b.nvml_loader = Box::new(move || Some(Box::new(loaded.clone()) as Box<dyn NvmlApi>));
    b.close_nvml();
    b.config.active_profile_mut().fan_mode = FanMode::Custom;
    b.config.active_profile_mut().dgpu_policy = DgpuPolicy::OnDemand;
    (b, fans, driver)
}

#[test]
fn the_laptop_gpu_fan_follows_the_built_in_gpu_and_no_other() {
    let t = cpu_tree("external-gpu");
    plug_in(&t, "card5", EXTERNAL, true);
    let (mut b, fans, driver) = with_gpu_curve(&t);
    driver.set(EXTERNAL, 41.0);
    driver.set(GPU, 95.0);
    let curve = b.config.active_profile().gpu_fan_curve.clone();
    let duty = |temp| Some(FanCurveState::default().evaluate(&curve, temp));
    let gpu_fan = |fans: &FakeFans| fans.state().current.unwrap().gpu;
    b.tick();
    assert_eq!(b.dgpu_bdf.as_deref(), Some(EXTERNAL));
    assert!(fans.state().current.unwrap().cpu.is_some(), "the CPU fan is not affected");
    assert_eq!(gpu_fan(&fans), None, "no GPU is known to be in the laptop");

    // The built-in one appears later. The limits stay with the external one, the fan does not.
    let pci = plug_in(&t, "card1", GPU, false);
    b.tick();
    assert_eq!(gpu_fan(&fans), None);
    b.tick();
    assert_eq!(b.dgpu_bdf.as_deref(), Some(EXTERNAL));
    assert_eq!(gpu_fan(&fans), duty(95.0));
    let shown = b.snapshot().telemetry;
    assert_eq!(shown.gpu_temp_c, 41.0, "the GPU on display stays the selected one");

    // Its own state counts, not that of the external one.
    write_file(&pci.join("power/runtime_status"), "suspended");
    driver.asked.lock().unwrap().clear();
    b.tick();
    assert_eq!(gpu_fan(&fans), None);
    assert!(!driver.asked.lock().unwrap().iter().any(|bdf| bdf == GPU));
    write_file(&pci.join("power/runtime_status"), "active");
    let external = t.sys.join("bus/pci/devices").join(EXTERNAL).join("power/runtime_status");
    write_file(&external, "suspended");
    b.tick();
    assert_eq!(gpu_fan(&fans), duty(95.0));
    driver.temps.lock().unwrap().remove(GPU);
    b.tick();
    assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE), "running without a temperature");
    driver.set(GPU, 95.0);
    for _ in 0..crate::cooling::RECOVERY_TICKS {
        b.tick();
    }
    assert_eq!(gpu_fan(&fans), duty(95.0));

    // Another one that is not marked as external: either may be the built-in one.
    plug_in(&t, "card2", "0000:02:00.0", false);
    b.tick();
    assert_eq!(gpu_fan(&fans), None);
    b.tick();
    assert_eq!(gpu_fan(&fans), None);
    assert!(fans.state().current.unwrap().cpu.is_some());
    unplug(&t, "card2", "0000:02:00.0");
    b.tick();
    b.tick();
    assert_eq!(gpu_fan(&fans), duty(95.0));

    // Without a curve to follow, nobody has to ask.
    b.config.active_profile_mut().fan_mode = FanMode::Auto;
    driver.asked.lock().unwrap().clear();
    b.tick();
    assert!(!driver.asked.lock().unwrap().iter().any(|bdf| bdf == GPU));
}

#[test]
fn a_gpu_that_leaves_takes_its_temperature_with_it() {
    let t = cpu_tree("gpu-leaves");
    plug_in(&t, "card1", GPU, false);
    let (mut b, fans, driver) = with_gpu_curve(&t);
    driver.set(GPU, 41.0);
    driver.set(EXTERNAL, 95.0);
    b.tick();
    assert!(fans.state().current.unwrap().gpu.is_some());
    // It is replaced while a tick is under way: its last reading must not reach the fan any more.
    b.refresh_telemetry();
    unplug(&t, "card1", GPU);
    plug_in(&t, "card5", EXTERNAL, true);
    b.revalidate_controls(false);
    b.run_cooling(None).unwrap();
    assert_eq!(fans.state().current.unwrap().gpu, None);
}

#[test]
fn the_embedded_gpu_sensor_belongs_to_the_built_in_gpu() {
    let t = cpu_tree("embedded-gpu-sensor");
    let ec = t.sys.join("class/hwmon/hwmon4");
    write_file(&ec.join("name"), "acer");
    write_file(&ec.join("temp2_input"), "83000");
    let external = plug_in(&t, "card5", EXTERNAL, true);
    let (mut b, fans) = with_fans(&t);
    b.config.active_profile_mut().fan_mode = FanMode::Custom;
    b.tick();
    let shown = |b: &LinuxStandardBackend| b.snapshot().telemetry.sensors.unwrap().gpu_temp;
    assert_eq!(shown(&b).value, None, "it says nothing about the external GPU");
    assert_eq!(fans.state().current.unwrap().gpu, None);

    let pci = plug_in(&t, "card1", GPU, false);
    b.tick();
    b.tick();
    assert_eq!(shown(&b).value, None);
    assert!(fans.state().current.unwrap().gpu.is_some());
    write_file(&external.join("power/runtime_status"), "suspended");
    b.tick();
    assert!(fans.state().current.unwrap().gpu.is_some());
    write_file(&pci.join("power/runtime_status"), "suspended");
    b.tick();
    assert_eq!(fans.state().current.unwrap().gpu, None);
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

/// A platform profile whose driver returns the fans to the firmware with every change, and AC.
fn add_platform_profile(t: &TempTree, fans: &FakeFans) -> PathBuf {
    write_file(&t.sys.join("firmware/acpi/platform_profile_choices"), "low-power balanced performance");
    let path = t.sys.join("firmware/acpi/platform_profile");
    write_file(&path, "custom");
    let fans = fans.clone();
    let resets = move || fans.state().current = Some(FanCommand::FIRMWARE);
    fault::inject(&path, Fault::Also(std::rc::Rc::new(resets)));
    write_file(&t.sys.join("class/power_supply/AC/type"), "Mains");
    write_file(&t.sys.join("class/power_supply/AC/online"), "1");
    path
}

#[test]
fn full_speed_set_elsewhere_survives_an_automatic_platform_profile_change() {
    type Change = fn(&TempTree, &mut LinuxStandardBackend);
    let changes: [(&str, Change); 4] = [
        ("hold", |_, b| b.set_chord_hold(Some(ChordId::Low)).unwrap()),
        ("unrelated edit", |_, b| {
            let mut profile = b.config.active_profile().clone();
            profile.platform_profile = crate::chord::PlatformProfile::LowPower;
            b.update_chord_profile(profile).unwrap();
        }),
        ("automation", |t, b| {
            write_file(&t.sys.join("class/power_supply/AC/online"), "0");
            b.tick();
        }),
        ("revalidation", |t, b| {
            // Something else changed it, so the same request is written again.
            write_file(&t.sys.join("firmware/acpi/platform_profile"), "custom");
            b.revalidate_controls(true);
        }),
    ];
    // Noticed by a tick before the change, or not yet.
    for ((what, change), noticed) in changes.iter().flat_map(|c| [(c, true), (c, false)]) {
        let case = format!("{what}, noticed: {noticed}");
        let t = cpu_tree("turbo-platform");
        let (mut b, fans) = with_fans(&t);
        let path = add_platform_profile(&t, &fans);
        b.set_chord(ChordId::Medium).unwrap();
        b.set_fan_mode(FanMode::Custom).unwrap();
        b.tick();
        let ours = fans.state().current;
        assert_ne!(ours, Some(FanCommand::FIRMWARE));
        fans.state().current = Some(FanCommand::MAX);
        if noticed {
            b.tick();
        }
        let before = fault::writes("platform_profile").len();
        change(&t, &mut b);
        assert!(fault::writes("platform_profile").len() > before, "{case}");
        assert_eq!(fans.state().current, Some(FanCommand::MAX), "{case}");
        let state = |b: &LinuxStandardBackend| {
            b.snapshot().telemetry.sensors.unwrap().fan_control.state
        };
        for _ in 0..5 {
            b.tick();
            assert_eq!(fans.state().current, Some(FanCommand::MAX), "{case}");
            assert_eq!(state(&b), crate::cooling::FanControlState::Max, "{case}");
        }

        // It still ends where it was set, or with a choice made here.
        fans.state().current = Some(FanCommand::FIRMWARE);
        b.set_chord_hold(None).unwrap();
        b.tick();
        assert_ne!(fans.state().current, Some(FanCommand::MAX), "{case}");
        fans.state().current = Some(FanCommand::MAX);
        b.tick();
        write_file(&path, "custom");
        fans.state().writes.clear();
        b.set_chord(ChordId::Medium).unwrap();
        assert_ne!(fans.state().current, Some(FanCommand::MAX), "{case}");
        assert!(!fans.state().writes.contains(&FanCommand::MAX), "{case}");
    }
}

#[test]
fn full_speed_that_could_not_be_put_back_is_retried() {
    let t = cpu_tree("turbo-put-back");
    let (mut b, fans) = with_fans(&t);
    add_platform_profile(&t, &fans);
    b.tick();
    fans.state().current = Some(FanCommand::MAX);
    fans.state().refuses_manual_speeds = true;
    b.set_chord_hold(Some(ChordId::Low)).unwrap();
    for _ in 0..5 {
        b.tick();
        assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE));
        let snapshot = b.snapshot();
        let status = snapshot.telemetry.sensors.unwrap().fan_control;
        assert_eq!(status.state, crate::cooling::FanControlState::Failed);
        assert!(!snapshot.telemetry.warnings.is_empty());
    }
    fans.state().refuses_manual_speeds = false;
    b.tick();
    assert_eq!(fans.state().current, Some(FanCommand::MAX));
    fans.state().current = Some(FanCommand::FIRMWARE);
    b.tick();
    assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE), "cleared by its owner");

    // A choice made here ends the attempts.
    fans.state().current = Some(FanCommand::MAX);
    b.tick();
    fans.state().refuses_manual_speeds = true;
    b.set_chord_hold(None).unwrap();
    b.set_fan_mode(FanMode::Auto).unwrap();
    fans.state().refuses_manual_speeds = false;
    b.tick();
    assert_eq!(fans.state().current, Some(FanCommand::FIRMWARE));
}

#[test]
fn speeds_swapped_in_by_the_driver_after_an_ac_change_do_not_end_full_speed() {
    let t = cpu_tree("turbo-ac-swap");
    let (mut b, fans) = with_fans(&t);
    add_platform_profile(&t, &fans);
    b.config.automation.auto_low_on_battery = false;
    b.set_fan_mode(FanMode::Custom).unwrap();
    b.tick();
    let saved = fans.state().current;
    // The driver may be faster or slower than our own look at the power source.
    for delay in 0..crate::cooling::REASSERT_TICKS {
        write_file(&t.sys.join("class/power_supply/AC/online"), "1");
        for _ in 0..5 {
            b.tick();
        }
        fans.state().current = Some(FanCommand::MAX);
        b.tick();
        write_file(&t.sys.join("class/power_supply/AC/online"), "0");
        for _ in 0..delay {
            b.tick();
        }
        fans.state().current = saved;
        b.tick();
        assert_eq!(fans.state().current, Some(FanCommand::MAX), "after {delay} ticks");
        for _ in 0..5 {
            b.tick();
        }
        assert_eq!(fans.state().current, Some(FanCommand::MAX), "after {delay} ticks");
        fans.state().current = Some(FanCommand::FIRMWARE);
        b.tick();
        assert_eq!(fans.state().current, saved, "the key works again after {delay} ticks");
    }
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
