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

## Phase 2 — Standard Linux Power & dGPU Control
- [ ] `amd-pstate-epp` and CPU boost sysfs writer
- [ ] `platform_profile` integration
- [ ] NVIDIA NVML TGP Watt cap control (`45W..140W`)
- [ ] RTX 4060 RTD3 runtime PM watcher and process blocker inspection
- [ ] `org.freedesktop.UPower.PowerProfiles` D-Bus bridge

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
