<div align="center">
  <img src="apps/powerchord-gui/src-tauri/icons/128x128.png" width="72" alt="">
  <h1>PowerChord</h1>
  <p>Power profiles, fan curves and hybrid graphics for the Acer Nitro 16 on Linux.</p>
  <p><a href="README.tr.md">Türkçe</a> · <a href="#quick-start">Quick start</a> · <a href="docs/GUIDE.md">CLI & hardware</a> · <a href="docs/ROADMAP.md">Roadmap</a></p>
</div>

![PowerChord switches profiles, shows CPU and GPU fan speeds, then opens the battery, keyboard and overview tabs](docs/media/powerchord.gif)

<p align="center"><em>Turkish interface · Simulated telemetry · Tutulma theme</em></p>

PowerChord remembers how you want your laptop to run on battery and at your desk. A profile groups CPU power preferences, cooling, GPU power limits, display refresh rate and optional brightness. Use the desktop app or control the same daemon from the terminal.

**Hardware status** · Development targets the Acer Nitro 16 AN16-41 with Ryzen 7 7840HS and RTX 4060 Laptop GPU. Available controls depend on the kernel, firmware and drivers. Other laptops are unverified. The simulator works without Acer hardware.

## Quick start

On a Linux desktop, install Git, stable Rust with Cargo, a current Node.js LTS with npm and the [Tauri 2 Linux prerequisites](https://v2.tauri.app/start/prerequisites/#linux). Run as your regular user.

```sh
git clone https://github.com/rhymesofrivia/powerchord.git
cd powerchord
npm --prefix apps/powerchord-gui ci
npm --prefix apps/powerchord-gui run build
cargo build --locked --workspace
POWERCHORD_SOCKET=/dev/null ./target/debug/powerchord-gui
```

Look for **Simülasyon** at the top right. The socket override forces the embedded simulator even if a system daemon is running. The app can still save preferences. No kernel module or service installation is required. To exit completely, use the tray menu.

## Inside the app

| [Özet · Overview](docs/media/overview.png) | [Performans & Fan · Cooling](docs/media/cooling.png) |
| --- | --- |
| ![CPU and GPU usage and temperature history](docs/media/overview.png) | ![Paired fan dials and GPU power slider](docs/media/cooling.png) |
| Track temperatures over the last minute and compare fan speeds. | Choose automatic, full speed, a minimum fan speed or separate temperature curves. |
| **[Pil & GPU · Battery](docs/media/battery.png)** | **[Klavye & Cihaz · Keyboard](docs/media/keyboard.png)** |
| ![Battery protection and GPU activity](docs/media/battery.png) | ![Four independent keyboard lighting zones](docs/media/keyboard.png) |
| Check what keeps the discrete GPU awake and set an 80% charge limit on supported devices. | Adjust four lighting zones, backlight timeout and the desktop theme. |

## Profile defaults

| Desktop | CLI mode | GPU power limit | Panel |
| --- | --- | ---: | ---: |
| Düşük | `low` | 45 W | 60 Hz |
| Orta | `medium` | 70 W | 165 Hz |
| Verimli Yüksek | `max-llm` | 90 W | 165 Hz |
| Unleashed | `max` | 140 W | 165 Hz |

These are configurable targets for the reference laptop. Actual power draw and available refresh rates vary. For example, use **Verimli Yüksek** for a local model with a 90 W GPU budget. In **Manuel**, the slider sets a floor so the fan can still accelerate as temperatures rise.

## Going further

- [Run a simulated workload, inspect real telemetry or troubleshoot the connection](docs/GUIDE.md)
- [Explore the Rust daemon, Unix socket and Tauri/Svelte frontend](docs/ARCHITECTURE.md)
- [Run tests and contribute hardware reports](CONTRIBUTING.md) · [Report a security concern](SECURITY.md)

The [Rust workspace](Cargo.toml) declares `MIT OR Apache-2.0`. The [Acer WMI driver](drivers/powerchord-acer-wmi/powerchord_acer_wmi.c) carries its own `GPL-2.0-or-later` notice and upstream credits.
