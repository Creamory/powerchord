# PowerChord Architecture

PowerChord is a modular Linux laptop power, thermal, fan, and hybrid dGPU control suite built with a **Pluggable Hardware Abstraction Layer (HAL)**. While initially tuned and validated against the **Acer Nitro 16 AN16-41** (AMD Ryzen 7 7840HS + Radeon 780M iGPU + NVIDIA GeForce RTX 4060 Laptop 140W dGPU on CachyOS Kernel 7.4 / KDE Plasma Wayland), the architecture separates hardware-specific logic from policy, IPC, and UI so it can scale across distros, compositors, and laptop vendors (ASUS, Lenovo, MSI, generic laptops).

## Layer Diagram

```text
+-----------------------------------------------------------------------+
|  Frontends                                                            |
|  - apps/powerchord-gui (Tauri v2 + Svelte 5 + System Tray)            |
|  - crates/powerchord-cli (`powerchord` CLI)                           |
+---------------------------+-------------------------------------------+
                            | NDJSON over Unix Domain Socket
                            | ($XDG_RUNTIME_DIR/powerchord.sock)
                            v
+-----------------------------------------------------------------------+
|  crates/powerchord-ipc                                                |
|  - Shared `IpcRequest` / `IpcResponse` protocol & sync client helper  |
+---------------------------+-------------------------------------------+
                            |
                            v
+-----------------------------------------------------------------------+
|  crates/powerchordd (Background Daemon)                               |
|  - 1 Hz tick loop, automation engine, config persistence              |
|  - Future (Phase 2): org.freedesktop.UPower.PowerProfiles D-Bus bridge|
+---------------------------+-------------------------------------------+
                            | `HardwareBackend` trait
                            v
+-----------------------------------------------------------------------+
|  crates/powerchord-core (Domain & HAL)                                |
|  - DeviceInfo / DeviceCapabilities                                    |
|  - Chord profiles (Low, Medium, Max, MaxLlm)                          |
|  - FanCurve interpolation + 3°C hysteresis engine                       |
|  - PowerChordConfig (TOML persistence)                                |
|  - Telemetry & SystemSnapshot models                                  |
|  - Phase 1: MockNitro16Backend (physics simulator + scenario switches)|
|  - Phase 2: StandardLinuxBackend (amd-pstate-epp, platform_profile,   |
|             NVML TGP cap, RTD3 process guard, PCIe power control)     |
|  - Phase 3: AcerNitro16Backend (Kernel 7.4+ WMI/DKMS, fans, 80% cap,  |
|             4-zone RGB, LCD overdrive, boot sound, USB off-charging)  |
+-----------------------------------------------------------------------+
```

## Key Design Decisions

### 1. Capability-Driven UI (`DeviceCapabilities`)
Every hardware backend declares a `DeviceCapabilities` structure describing which controls exist on the host machine:
- `has_dgpu`, `has_dgpu_tgp_control`, `dgpu_wired_outputs` (e.g. `HDMI-A-2` hardwired to the RTX 4060)
- `has_independent_fans`, `has_custom_fan_curve`
- `has_battery_charge_limit`, `has_four_zone_rgb`, `has_usb_off_charging`, `has_lcd_overdrive`, `has_boot_sound`, `has_display_hz_control`

Both the CLI and GUI inspect these flags rather than hardcoding laptop models.

### 2. Hysteresis Fan Curve Engine (`FanCurve`)
Pure Rust module that normalizes control points `(temp_c, speed_pct)`, performs linear interpolation between adjacent points, and applies configurable cooling hysteresis (default `3°C`). Rising temperatures respond immediately; falling temperatures only step down once they drop by at least `hysteresis_c` below the tracked effective temperature, preventing rapid fan hunting.

### 3. Chord Profiles (`Low`, `Medium`, `Max`, `MaxLlm`)
- **`low`**: `power` EPP, boost off, `low-power` platform profile, dGPU `Sleep` (`0W D3cold`), `60 Hz`, deep power saving on.
- **`medium`**: `balance_power` EPP, boost on, `balanced` platform profile, dGPU `OnDemand` (`70W`), `165 Hz`.
- **`max`**: `performance` EPP, boost on, `performance` platform profile, dGPU `Active` (`140W`), `165 Hz`, LCD overdrive on.
- **`max-llm`**: `balance_power` EPP, boost off (avoids heating the shared heatpipe during GPU-bound inference), `balanced` platform profile, dGPU `Active` (`90W` efficiency sweet spot), `165 Hz`, quiet sustainable custom fan curve.

### 4. Unix Domain Socket NDJSON IPC & Smart GUI Fallback
- Protocol: newline-delimited JSON (`NDJSON`) over Unix Domain Socket.
  - Override: `POWERCHORD_SOCKET` env var.
  - Root daemon bind path: `/run/powerchord/powerchord.sock` (with `0o666` permissions for desktop user access).
  - User daemon bind path: `$XDG_RUNTIME_DIR/powerchord.sock` (fallback `/tmp/powerchord-$UID.sock`).
  - Client resolution (`resolve_client_socket_path`): `POWERCHORD_SOCKET` -> `/run/powerchord/powerchord.sock` (if present) -> `$XDG_RUNTIME_DIR/powerchord.sock`.
- Tauri v2 GUI tries `powerchordd` first so CLI and GUI stay synchronized in real time. If the daemon is unavailable, the GUI seamlessly falls back to an embedded `MockNitro16Backend` instance running inside `src-tauri` and surfaces the connection state (*Servis Bağlı (Linux)*, *Servis Bağlı (Salt-Okunur)*, *Servis Bağlı (Simülasyon)*, or *Gömülü Simülasyon*) in the header bar.
- Standalone GUI builds enable `custom-protocol` by default so the binary loads bundled `dist/` assets with no Vite dev server required. Closing the main window destroys the WebView (0 MB background WebView RAM) while keeping the tray icon alive; clicking the tray icon recreates the window on demand.

### 5. `UPower.PowerProfiles` D-Bus Bridge (Phase 2)
`crates/powerchordd/src/dbus_bridge.rs` serves both `org.freedesktop.UPower.PowerProfiles` and legacy `net.hadess.PowerProfiles` over the System Bus (or Session Bus via `--dbus-session` for testing) using `zbus`:
- `"power-saver"` <-> `ChordId::Low`
- `"balanced"` <-> `ChordId::Medium`
- `"performance"` <-> `ChordId::Max` (`MaxLlm` reports `"performance"`)
If `power-profiles-daemon` already owns the bus name, `powerchordd` logs a warning and continues serving Unix socket IPC without crashing.

### 6. Standard Linux Backend (`LinuxStandardBackend`)
- Dependency-injected `sysfs_root` and `proc_root` for deterministic fake-sysfs unit testing.
- Strict `amd-pstate-epp` ordering: write `scaling_governor = "powersave"` before setting `power`/`balance_power`/`balance_performance`; write `performance` for `CpuEpp::Performance`.
- Supports both AMD `cpufreq/boost` and inverted Intel `intel_pstate/no_turbo`.
- Filters out wireless peripheral batteries (`scope != "System"`) and computes wattage from `current_now * voltage_now` when `power_now` is absent.
- Checks PCI `power/runtime_status` BEFORE touching NVML (`libnvidia-ml.so.1`, loaded dynamically via `libloading`) so suspended dGPUs are never woken up by polling.
- Supports direct NVML power limits with locked-clock fallback on mobile VBIOSes returning `NotSupported`.
- Drops `NvmlClient` immediately after polling/writes when `DgpuPolicy` is `Sleep` or `OnDemand`, closing `/dev/nvidiactl` so RTD3 `D3cold` is never blocked, and excludes `powerchordd`'s own PID from dGPU process listings.
- Unix socket server checks `stream.peer_cred()` before executing mutating commands.

### 7. Pluggable `VendorExtension` & `AcerNitroExtension` (Phase 3)
`crates/powerchord-core/src/acer.rs` implements the pluggable `VendorExtension` trait layered onto `LinuxStandardBackend`:
- Detects `<sysfs>/devices/platform/acer-wmi/nitro_sense` (or `predator_sense`), `four_zoned_kb`, and mainline fallbacks (`acer-wmi-battery/*/health_mode`, `BAT*/charge_behaviour`).
- Prioritizes `hwmon` device `name == "acer"` for `fan1_input` / `fan2_input` RPM readings.
- Applies exact kernel sysfs protocols:
  - `fan_speed`: `"0,0"` (Auto), `"100,100"` (Max), `"{1..=100},{1..=100}"` (Custom) with write deduplication and safe `"0,0"` reset on daemon shutdown (`Drop`).
  - `battery_limiter`, `usb_charging`, `lcd_override`, `backlight_timeout`, `boot_animation_sound`.
  - `per_zone_mode`: 6-char hex without `#` (`"{z1},{z2},{z3},{z4},{brightness}"` for Static; `"000000,000000,000000,000000,0"` for Off).
  - `four_zone_mode`: `"1,0,{brightness},0,{r},{g},{b}"` for Breathing; `"3,5,{brightness},1,0,0,0"` for Wave.
- Kernel 7.4+ DKMS driver package lives in `drivers/powerchord-acer-wmi/` (patched `strncpy` -> `memcpy` and bitwise `&` -> logical `&&`, auto-enabling `LLVM=1` on Clang-built kernels like CachyOS). Manual installer helper: `scripts/install-acer-driver.sh`.

### 8. Wayland/X11 Display Hz, Backlight & Automation Engine (Phase 4)
- `crates/powerchord-core/src/display.rs`: User-session `DisplayManager` with auto-detection for KDE Plasma (`kscreen-doctor -j`), Hyprland (`hyprctl -j monitors`), Sway (`swaymsg -t get_outputs`), and X11 (`xrandr`). Targets ONLY internal panels (`eDP*`/`LVDS*`/`DSI*`), keeps current resolution, and picks the closest refresh rate (handles fractional rates like `60.03 Hz` vs `165.00 Hz`).
- Exposed to user sessions via `powerchord-gui` (syncs automatically when `!snapshot.is_mock`) and headless CLI commands `powerchord display status` / `powerchord session-agent`.
- Optional per-chord backlight brightness (`ChordProfile::brightness_pct: Option<u8>`, default `None`) targeting `/sys/class/backlight/*` (`amdgpu_bl*` -> `intel_backlight` -> `nvidia_wmi_ec_backlight`).
- Real hardware automation engine in `LinuxStandardBackend::tick()`:
  - AC/Battery transitions remember the previous chord and restore it on re-plug.
  - VRAM-guarded LLM detection (`ollama`, `llama-server`, `vllm`, etc.) ignores idle `ollama serve` unless VRAM >= 256 MB, an inference child process is running, or CPU >= 45%.
  - Gaming detection triggers on `gamemoded`/`gamescope` or non-desktop 3D apps using >= 512 MB VRAM.
  - 2-tick enter / 8-tick exit hysteresis with manual override respect.
- `apply_active_profile()` synchronizes `fan_mode`, `lcd_overdrive`, and `platform_profile` fallback (`low-power`, `quiet`, `balanced`, `balanced-performance`, `performance`) including firmware battery restrictions (`-EOPNOTSUPP`).
- `apply_deep_power_save()` also applies `iw dev <iface> set power_save <on|off>` on discovered wireless interfaces when running live as root.

### 6. Multi-Distro & Compositor Roadmap
- Display refresh rate and brightness adapters (Phase 4) will use modular compositor backends: KDE (`kscreen-doctor`), GNOME (Mutter D-Bus), Hyprland (`hyprctl`).
- Packaging (Phase 5) targets Arch/CachyOS (`PKGBUILD`), Fedora (RPM), and Debian/Ubuntu (DEB) with unprivileged user GUI and systemd-managed `powerchordd`.
