use std::time::{Duration, Instant};

use crate::chord::ChordId;
use crate::display::report::REPORT_TTL;
use crate::display::*;
use crate::telemetry::{SystemSnapshot, TelemetrySnapshot};
use crate::{HardwareBackend, LinuxStandardBackend, MockNitro16Backend, PowerChordConfig};

fn report(refresh_mhz: u32) -> DisplayReport {
    DisplayReport {
        backend: DisplayBackendKind::Sway,
        requested_hz: 60,
        status: DisplaySyncStatus::Applied,
        reason: None,
        selected_mhz: Some(refresh_mhz),
        observed: Some(ObservedMode {
            connector: "eDP-1".to_string(),
            mode_id: "1920x1200@59.940Hz".to_string(),
            width: 1920,
            height: 1200,
            refresh_mhz,
        }),
        variable_refresh: Some(VariableRefresh::Off),
        available_mhz: vec![59_940, 165_000],
    }
}

#[test]
fn reports_are_validated_and_bounded() {
    assert!(report(59_940).validate().is_ok());
    let broken: [fn(&mut DisplayReport); 10] = [
        |r| r.observed.as_mut().unwrap().connector = "eDP-1\n".into(),
        |r| r.observed.as_mut().unwrap().connector = "x".repeat(33),
        |r| r.observed.as_mut().unwrap().mode_id = "x".repeat(65),
        |r| r.observed.as_mut().unwrap().mode_id = String::new(),
        |r| r.observed.as_mut().unwrap().width = 0,
        |r| r.observed.as_mut().unwrap().refresh_mhz = u32::MAX,
        |r| r.selected_mhz = Some(0),
        |r| r.available_mhz = vec![60_000; 65],
        |r| r.reason = Some("x".repeat(241)),
        |r| r.reason = Some("\u{1b}[31m".into()),
    ];
    let mut slot = DisplayReportSlot::default();
    for (i, change) in broken.iter().enumerate() {
        let mut bad = report(59_940);
        change(&mut bad);
        assert!(slot.store(bad, Instant::now()).is_err(), "case {i}");
    }
    assert_eq!(slot.telemetry(60, Instant::now()).0.report, None);
}

#[test]
fn reports_expire() {
    let start = Instant::now();
    let mut slot = DisplayReportSlot::default();
    assert_eq!(slot.telemetry(165, start).1, 0);
    slot.store(report(59_940), start).unwrap();

    let (telemetry, active_hz) = slot.telemetry(165, start + REPORT_TTL);
    assert_eq!((telemetry.requested_hz, active_hz), (165, 60));
    assert_eq!(telemetry.report_age_s, Some(90));

    let (telemetry, active_hz) =
        slot.telemetry(165, start + REPORT_TTL + Duration::from_millis(1));
    assert_eq!((telemetry.report, active_hz), (None, 0));
}

#[test]
fn linux_backend_reports_observed_not_requested_rate() {
    let root = std::env::temp_dir().join(format!("powerchord-display-none-{}", std::process::id()));
    let mut backend =
        LinuxStandardBackend::with_roots(root.join("sys"), root.join("proc"), None, true, false);
    backend.set_chord(ChordId::Max).unwrap();
    let telemetry = backend.snapshot().telemetry;
    assert_eq!(telemetry.active_refresh_hz, 0);
    assert_eq!(telemetry.display.unwrap().requested_hz, 165);

    backend.report_display(report(59_940)).unwrap();
    backend.tick();
    let telemetry = backend.snapshot().telemetry;
    assert_eq!(telemetry.active_refresh_hz, 60);
    let display = telemetry.display.unwrap();
    assert_eq!(display.requested_hz, 165);
    assert_eq!(display.report.unwrap().observed.unwrap().refresh_mhz, 59_940);
}

#[test]
fn sync_target_comes_from_the_profile_and_simulation_is_ignored() {
    let mut mock = MockNitro16Backend::in_memory();
    mock.set_chord(ChordId::Low).unwrap();
    let mut snapshot = mock.snapshot();
    assert_eq!(snapshot.telemetry.active_refresh_hz, 60);
    assert_eq!(SyncRequest::from_snapshot(&snapshot), None);

    snapshot.is_mock = false;
    snapshot.telemetry.active_refresh_hz = 0;
    let request = SyncRequest::from_snapshot(&snapshot).unwrap();
    assert_eq!((request.target_hz, request.may_switch), (60, true));
    snapshot.read_only = true;
    assert!(!SyncRequest::from_snapshot(&snapshot).unwrap().may_switch);
}

#[test]
fn old_snapshots_and_old_configuration_stay_readable() {
    let snapshot = MockNitro16Backend::in_memory().snapshot();
    let mut json = serde_json::to_value(&snapshot).unwrap();
    json["telemetry"].as_object_mut().unwrap().remove("display");
    json["config"].as_object_mut().unwrap().remove("display");
    let old: SystemSnapshot = serde_json::from_value(json).unwrap();
    assert_eq!(old.telemetry.display, None);
    assert_eq!(old.config.display, DisplayConfig::default());

    // A phase 5 client ignores the additions but still needs every field it knows.
    let telemetry = serde_json::to_value(&snapshot.telemetry).unwrap();
    assert!(telemetry["active_refresh_hz"].is_u64());
    let _: TelemetrySnapshot = serde_json::from_value(telemetry).unwrap();

    let mut config = PowerChordConfig::default();
    config.display.external_connectors = vec!["DP-1".to_string()];
    let text = toml::to_string_pretty(&config).unwrap();
    assert_eq!(toml::from_str::<PowerChordConfig>(&text).unwrap(), config);
    let without: String = toml::to_string_pretty(&PowerChordConfig::default())
        .unwrap()
        .replace("[display]\nallow_nearest_rate = false\nexternal_connectors = []\n", "");
    assert!(!without.contains("[display]"));
    assert_eq!(
        toml::from_str::<PowerChordConfig>(&without).unwrap(),
        PowerChordConfig::default()
    );
}
