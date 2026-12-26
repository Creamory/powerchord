# Linux compatibility and release evidence

Record each feature separately. A model can report temperatures while leaving
fan control to firmware. A passing build alone says nothing about that control.

| Area | Evidence at the Phase 5 handoff | Next check |
| --- | --- | --- |
| Acer Nitro 16 AN16-41 | Reference model, earlier read-only observations and fake sysfs tests | Validate automatic fan recovery, suspend and AC transitions on hardware |
| Standard BAT thresholds | Temporary sysfs tests for 80/100 and read-only mode | ASUS, ThinkPad, MSI and dual-battery laptops exposing the attribute |
| IdeaPad / Legion | Temporary sysfs conservation switch tests | Record firmware behavior and actual charge ceiling |
| Sensor discovery | Limited hwmon names and channel assumptions | Intel, AMD, ARM, fanless, multiple hwmon chips and thermal zones |
| CPU and GPU power | Reference limits and partial NVML discovery | Compare supported ranges, requests and readback on AC and battery |
| Display modes | Internal panel mode planning | Fractional rates, mixed monitors, docking and session readback |
| Hybrid graphics | NVIDIA-oriented implementation | AMD/Intel graphics, no dGPU, external monitor, runtime suspend |
| Desktop | Tray-only launch observed without a WebKit child | Open, close, reopen, quit, login and display refresh after resume |
| Packaging | Staged Arch package files and shell syntax checked | Fresh install, upgrade, interrupted install and removal |

## Test sequence

1. Run [local checks](../CONTRIBUTING.md#local-checks) on clean builds. Keep synthetic
   sysfs fixtures reproducible. Include unavailable sensors and denied writes.
2. Test packaging in disposable VMs. Start with Arch/CachyOS, Debian/Ubuntu,
   Fedora and openSUSE. Record versions, architecture, package source and init
   system. Track non-systemd support separately. Verify both D-Bus names and
   pre-existing service state before and after removal.
3. On physical machines start with the [read-only guide](GUIDE.md). Compare
   each measurement against the kernel source with units and timestamp.
   Check idle, AC changes and resume. Confirm that polling preserves GPU sleep.
4. In an authorized hardware session, record original settings. Check a
   single supported control at a time, read back the applied value and confirm
   restoration. Stop on missing telemetry or failed recovery. Skip unsupported
   controls. Do not load an Acer driver on unrelated systems.
5. Cover KDE and GNOME power menus, Hyprland and Sway session agents and an
   X11 session. Record the tray host and check for duplicate startup processes.

## Evidence record

Copy one row per feature into a [hardware report](../.github/ISSUE_TEMPLATE/hardware.md).
Use one of **untested**, **simulated**, **fixture**, **observed**, **write verified**,
**unsupported** or **failed**. Include a redacted reproduction for failures.

| Commit | Model / CPU / GPU | Distro / kernel / driver | Desktop | Feature / source | Result and units | Restored? |
| --- | --- | --- | --- | --- | --- | --- |
| | | | | | | |

Omit serial numbers, machine IDs, usernames, absolute personal paths, process
lists and raw configuration dumps. Review attachments before sharing.

## Release decision

- [ ] For each advertised platform, publish tested versions and remaining gaps.
- [ ] Missing readings cannot silently command a lower fan speed. Read-only tests pass.
- [ ] Privileged operations have authorization tests and a documented policy.
- [ ] Each advertised package passes install, upgrade, removal and recovery checks.
- [ ] Release notes describe unsupported features, rollback and known issues.
- [ ] A second tester can reproduce the release build from the tagged source.
