# PowerChord Roadmap

## Phase 1 — Foundation, Simulator & GUI (Completed)
Unprivileged user-space workspace with zero changes to `/sys`, `/etc`, or `/usr`.

- [x] Rust workspace layout (`powerchord-core`, `powerchord-ipc`, `powerchordd`, `powerchord-cli`, `apps/powerchord-gui/src-tauri`)
- [x] `DeviceInfo` & `DeviceCapabilities` models for Acer Nitro 16 AN16-41
- [x] Four chord profiles (`Low`, `Medium`, `Max`, `MaxLlm`) with TOML config persistence (`~/.config/powerchord/config.toml`)
- [x] Pure Rust `FanCurve` linear interpolation engine with 3°C hysteresis and unit tests
- [x] `HardwareBackend` trait and `MockNitro16Backend` 1-second physics simulator (thermals, RPM, battery watt draw, D3cold/D0 dGPU states)
- [x] Simulation scenario switches (`hdmi_connected`, `discord_gpu_hog`, `on_ac_power`, `workload`)
- [x] NDJSON Unix Domain Socket IPC (`powerchord-ipc`)
- [x] Async background daemon (`powerchordd --mock`) with automation loop
- [x] CLI client (`powerchord status|mode|fan|tgp|sim`)
- [x] Tauri v2 + Svelte 5 + TypeScript desktop GUI with 3 themes (`Slate Dark`, `Nitro Clean`, `Daylight`), 4 Turkish tabs, interactive SVG fan curve editor, dGPU wake-blocker table, and system tray
- [x] Automated unit tests, clippy check, frontend typecheck/build, workspace build, and end-to-end daemon smoke test

## Phase 2 — Standard Linux Power & dGPU Control (Completed)
- [x] Phase 1 hardening fixes (`custom-protocol` standalone GUI, destroy-on-close tray WebView with 0 MB background RAM, drag draft guards, `proc.releasable` & capability-gated UI, atomic config save, root/user socket paths, hysteresis reset)
- [x] `LinuxStandardBackend` with injectable `sysfs_root` / `proc_root` and safe automatic `read_only` mode when unprivileged
- [x] Dynamic DMI/CPU/GPU/DRM connector discovery (`HDMI-A-2` live status)
- [x] `amd-pstate-epp` governor-before-EPP ordering and AMD/Intel CPU boost handling
- [x] `platform_profile` and deep power save (`pcie_aspm`, `snd_hda_intel`) integration
- [x] System battery filtering (skips wireless headset/mouse batteries) and `current_now * voltage_now` Watt calculation
- [x] NVIDIA RTD3 `runtime_status` guard (never calls NVML when suspended) + runtime `libloading` NVML wrapper with locked-clock fallback for mobile VBIOS
- [x] `/proc/[pid]/fd` + NVML dGPU process watcher with safe `releasable` filtering (`SIGTERM`) and optional `allow_pcie_remove` infrastructure
- [x] `org.freedesktop.UPower.PowerProfiles` / `net.hadess.PowerProfiles` D-Bus bridge (`zbus`) with graceful fallback when `power-profiles-daemon` is active
- [x] `packaging/systemd/powerchordd.service` unit template
- [x] Fake-sysfs unit tests + live unprivileged read-only hardware smoke test on Acer Nitro AN16-41

## Phase 3 — Acer Nitro 16 Kernel 7.4+ WMI/DKMS Layer
- [ ] Safe DKMS / WMI integration verified against Kernel 7.4+
- [ ] Independent CPU & GPU fan curve hardware programming
- [ ] 80% battery charge limit control
- [ ] 4-zone keyboard RGB, USB power-off charging, LCD overdrive, and boot sound controls

## Phase 4 — Wayland Automation & Workload Detection
- [ ] Compositor-aware refresh rate / brightness switching (KDE, GNOME, Hyprland)
- [ ] AC/Battery transition hooks
- [ ] Automatic Gaming and Local LLM (`Ollama` / `llama.cpp`) workload detection
- [ ] Deep hardware power savings (Wi-Fi, PCIe ASPM, audio PM)

## Phase 5 — Multi-Vendor Detection & Packaging
- [ ] Dynamic `DeviceCapabilities` probing for ASUS, Lenovo, MSI, and generic laptops
- [ ] Arch/CachyOS `PKGBUILD`, systemd unit, polkit rules, and multi-distro packaging
