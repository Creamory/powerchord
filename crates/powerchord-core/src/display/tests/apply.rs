use super::fake::*;
use crate::display::*;

const UHD: (u32, u32, u32) = (3840, 2160, 59_997);

/// Scaled, rotated panel next to a mixed-DPI external monitor that could also do 165 Hz.
fn dual() -> Vec<FakeOutput> {
    let mut panel = output(
        "eDP-1",
        &[
            (1280, 800, 165_000),
            (1920, 1200, 165_000),
            (1920, 1200, 59_940),
        ],
        2,
    );
    panel.scale = 1.25;
    panel.rotated = true;
    let mut external = output("HDMI-A-1", &[UHD, (3840, 2160, 165_000)], 0);
    external.x = 1536;
    external.scale = 2.0;
    vec![external, panel]
}

fn apply(desktop: &FakeDesktop, target_hz: u16) -> ApplyOutcome {
    apply_refresh(desktop.kind, desktop, target_hz, &DisplayConfig::default()).unwrap()
}

#[test]
fn a_switch_changes_the_panel_rate_and_nothing_else() {
    for kind in ALL_BACKENDS {
        for reaction in [Reaction::Obey, Reaction::Delay(3)] {
            let desktop = FakeDesktop::new(kind, dual()).reacting(reaction);
            let mut expected = dual();
            expected[1].current = 1;
            let outcome = apply(&desktop, 165);
            assert_eq!(outcome.status, DisplaySyncStatus::Applied, "{outcome:?}");
            assert_eq!(desktop.outputs(), expected, "{kind:?}");
            assert_eq!(desktop.switches(), 1);
            let panel = internal_panel(&outcome.outputs).unwrap();
            assert_eq!(panel.current.as_ref().unwrap().refresh_mhz, 165_000);
        }
    }
}

#[test]
fn a_rejected_or_ignored_switch_fails_without_an_undo() {
    for kind in ALL_BACKENDS {
        for reaction in [Reaction::Reject, Reaction::Ignore] {
            let desktop = FakeDesktop::new(kind, dual()).reacting(reaction);
            let outcome = apply(&desktop, 165);
            assert_eq!(outcome.status, DisplaySyncStatus::Failed, "{kind:?}");
            assert!(outcome.reason.is_some());
            assert_eq!(outcome.selected.unwrap().refresh_mhz, 165_000);
            assert_eq!(desktop.outputs(), dual());
            assert_eq!(desktop.switches(), 1, "{kind:?} {reaction:?}");
        }
    }
}

#[test]
fn side_effects_are_undone() {
    for kind in ALL_BACKENDS {
        for reaction in [Reaction::MoveOther, Reaction::ChangeResolution] {
            let desktop = FakeDesktop::new(kind, dual()).reacting(reaction);
            let outcome = apply(&desktop, 165);
            assert_eq!(
                outcome.status,
                DisplaySyncStatus::Reverted,
                "{kind:?} {reaction:?} {:?}",
                outcome.reason
            );
            assert_eq!(desktop.outputs(), dual());
            assert_eq!(desktop.switches(), 2);
        }
    }
}

#[test]
fn a_twin_of_the_requested_mode_is_not_accepted() {
    // Only these two tools tell modes of equal size and rate apart.
    for kind in [DisplayBackendKind::KdeKscreen, DisplayBackendKind::X11Xrandr] {
        let modes = [(1920, 1200, 165_000), (1920, 1200, 165_000), (1920, 1200, 59_940)];
        let outputs = vec![output("eDP-1", &modes, 2)];
        let desktop = FakeDesktop::new(kind, outputs.clone()).reacting(Reaction::WrongDuplicate);
        assert_eq!(apply(&desktop, 165).status, DisplaySyncStatus::Reverted, "{kind:?}");
        assert_eq!(desktop.outputs(), outputs);
    }
}

#[test]
fn changed_variable_refresh_is_noticed() {
    for kind in ALL_BACKENDS {
        if kind == DisplayBackendKind::X11Xrandr {
            continue; // not reported
        }
        let desktop = FakeDesktop::new(kind, dual()).reacting(Reaction::EnableVrr);
        let outcome = apply(&desktop, 165);
        assert_eq!(outcome.status, DisplaySyncStatus::Failed, "{kind:?}");
        assert!(outcome.reason.unwrap().contains("VRR"));
        assert_eq!(desktop.switches(), 2, "one switch and one undo");
    }
}

#[test]
fn rounding_is_tolerated_only_where_the_tool_rounds() {
    let outputs = vec![output("eDP-1", &[(1920, 1200, 59_940), (1920, 1200, 59_945)], 0)];
    for kind in ALL_BACKENDS {
        let desktop = FakeDesktop::new(kind, outputs.clone());
        let modes = query_outputs(kind, &desktop).unwrap().remove(0).modes;
        let rounds = kind == DisplayBackendKind::Hyprland;
        assert_eq!(modes[0].same_timing(&modes[modes.len() - 1]), rounds, "{kind:?}");
    }
}

#[test]
fn a_previous_mode_that_is_gone_is_not_forced_back() {
    /// Drops the previous mode from the list as soon as the switch was made.
    struct Forgetful(FakeDesktop);
    impl CommandRunner for Forgetful {
        fn run(&self, command: &CommandSpec) -> Result<CommandOutput, String> {
            let result = self.0.run(command);
            self.0.edit(|s| {
                if s.switches > 0 && s.outputs[1].modes.len() == 3 {
                    s.outputs[1].modes.truncate(2);
                }
            });
            result
        }
        fn pause(&self, _: std::time::Duration) {}
    }
    let kind = DisplayBackendKind::Sway;
    let runner = Forgetful(FakeDesktop::new(kind, dual()).reacting(Reaction::MoveOther));
    let outcome = apply_refresh(kind, &runner, 165, &DisplayConfig::default()).unwrap();
    assert_eq!(outcome.status, DisplaySyncStatus::Failed);
    assert!(outcome.reason.unwrap().contains("geri alınamadı"));
    assert_eq!(runner.0.switches(), 1);
}

#[test]
fn hotplug_during_a_switch_is_not_fought() {
    for kind in ALL_BACKENDS {
        let desktop = FakeDesktop::new(kind, dual()).reacting(Reaction::Unplug);
        let outcome = apply(&desktop, 165);
        assert_eq!(outcome.status, DisplaySyncStatus::Failed);
        assert!(outcome.reason.unwrap().contains("bağlantıları değişti"));
        assert_eq!(desktop.switches(), 1);
    }
}

#[test]
fn an_unreadable_desktop_is_never_switched() {
    for kind in ALL_BACKENDS {
        let desktop = FakeDesktop::new(kind, dual());
        desktop.edit(|s| s.broken = true);
        assert!(apply_refresh(kind, &desktop, 165, &DisplayConfig::default()).is_err());
        assert_eq!(desktop.switches(), 0);
    }
}

#[test]
fn external_only_and_fixed_rate_sessions_stay_untouched() {
    let external = || vec![output("DP-1", &[UHD, (3840, 2160, 165_000)], 0)];
    let fixed = || vec![output("eDP-1", &[(1366, 768, 60_000)], 0)];
    for kind in ALL_BACKENDS {
        for outputs in [external(), fixed()] {
            let desktop = FakeDesktop::new(kind, outputs);
            let outcome = apply(&desktop, 165);
            assert_eq!(outcome.status, DisplaySyncStatus::Kept);
            assert!(outcome.reason.is_some());
            assert_eq!(desktop.switches(), 0);
        }
    }
}

#[test]
fn external_connectors_change_only_when_named() {
    for kind in ALL_BACKENDS {
        let desktop = FakeDesktop::new(kind, dual());
        let config = DisplayConfig {
            external_connectors: vec!["HDMI-A-1".into(), "DP-9".into(), "eDP-1".into()],
            ..Default::default()
        };
        let outcome = apply_refresh(kind, &desktop, 165, &config).unwrap();
        assert_eq!(outcome.status, DisplaySyncStatus::Applied);
        assert_eq!(
            outcome.external,
            [("HDMI-A-1".to_string(), DisplaySyncStatus::Applied, None)]
        );
        assert_eq!((desktop.mhz("eDP-1"), desktop.mhz("HDMI-A-1")), (165_000, 165_000));
        assert_eq!(desktop.switches(), 2);
    }
}
