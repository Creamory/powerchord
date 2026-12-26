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
- Protocol: newline-delimited JSON (`NDJSON`) over `$XDG_RUNTIME_DIR/powerchord.sock` (fallback `/tmp/powerchord-$UID.sock`).
- Tauri v2 GUI tries `powerchordd` first so CLI and GUI stay synchronized in real time. If the daemon is unavailable, the GUI seamlessly falls back to an embedded `MockNitro16Backend` instance running inside `src-tauri` and surfaces the connection state (*Servis Bağlı (Simülasyon)* vs *Gömülü Simülasyon*) in the header bar.

### 5. Phase 2 D-Bus Bridge Target
In Phase 2, `powerchordd` will expose `net.hadess.PowerProfiles` / `org.freedesktop.UPower.PowerProfiles` over the system D-Bus so KDE Plasma, GNOME, and desktop power applets stay synchronized with active PowerChord modes.

### 6. Multi-Distro & Compositor Roadmap
- Display refresh rate and brightness adapters (Phase 4) will use modular compositor backends: KDE (`kscreen-doctor`), GNOME (Mutter D-Bus), Hyprland (`hyprctl`).
- Packaging (Phase 5) targets Arch/CachyOS (`PKGBUILD`), Fedora (RPM), and Debian/Ubuntu (DEB) with unprivileged user GUI and systemd-managed `powerchordd`.
