# Running PowerChord

[English](../README.md) · [Türkçe](../README.tr.md) · [Architecture](ARCHITECTURE.md)

Build the workspace first. Run the examples from the repository root as your desktop user. Each example uses a private directory so the daemon cannot replace an existing PowerChord socket.

## Choose a connection

| Goal | Run | What changes |
| --- | --- | --- |
| Explore the GUI | `POWERCHORD_SOCKET=/dev/null ./target/debug/powerchord-gui` | Embedded simulator. Preferences may persist. |
| Connect the GUI and CLI to one simulator | Start the mock daemon below | Both clients share its state and temporary TOML file. |
| Inspect physical sensors | Use the read-only CLI example below | The daemon reads Linux telemetry with hardware writes disabled. |

### Try a local model workload

In a fresh Bash shell, run the following block. The simulator runs in the background. If startup fails, inspect the log before continuing.

```bash
demo=$(mktemp -d)
export POWERCHORD_SOCKET="$demo/demo.sock"
./target/debug/powerchordd --mock --no-dbus --config "$demo/demo.toml" >"$demo/log" 2>&1 &
demo_pid=$!
sleep 1
./target/debug/powerchord status || cat "$demo/log"
```

In the same shell, launch the app and switch profiles. **Verimli Yüksek** should become active. Watch the fan gauges in **Performans & Fan** as the simulated load changes.

```bash
./target/debug/powerchord-gui &
./target/debug/powerchord mode max-llm
./target/debug/powerchord sim workload llm
./target/debug/powerchord status --json
```

Use `sim workload idle` to cool down, `sim hdmi on` to simulate an external monitor, or `sim ac off` to simulate unplugging. The CLI accepts `fan auto`, `fan max` and `fan custom`. The GUI implements **Manuel** by adjusting the lower bound of a custom curve.

Quit the GUI from the tray with **Çıkış**. Stop the test daemon in the original shell.

```bash
kill -INT "$demo_pid"
wait "$demo_pid"
unset POWERCHORD_SOCKET
```

The temporary directory retains the test configuration and log for inspection.

### Read Linux telemetry

For a first hardware check, use only the CLI. The GUI and session agent can independently synchronize the internal display refresh rate when connected to a real backend. This example keeps them out of the session.

```bash
(
  probe=$(mktemp -d) || exit 1
  export POWERCHORD_SOCKET="$probe/probe.sock"
  ./target/debug/powerchordd --backend linux --read-only --no-dbus --config "$probe/config.toml" &
  pid=$!
  trap 'kill -INT "$pid" 2>/dev/null; wait "$pid"' EXIT
  sleep 1
  ./target/debug/powerchord status
)
```

Inspect the model and available sensors before drawing conclusions about support. A suspended NVIDIA GPU may show **Uykuda**. The daemon avoids waking it for NVML readings. A monitor wired directly to the GPU may keep it active.

## Hardware integration

- CPU settings depend on the kernel's exposed power interfaces. The NVIDIA driver, NVML and laptop firmware determine which GPU limits can be applied.
- Display detection uses the desktop session's available tool, such as `kscreen-doctor`, `hyprctl`, `swaymsg` or `xrandr`. Preview detection with `./target/debug/powerchord display status`.
- Independent fans and four-zone lighting need compatible Acer interfaces. The [driver installer](../scripts/install-acer-driver.sh) can disable `damx-daemon.service`, replace DKMS sources and install a [blacklist](../packaging/modprobe.d/powerchord-acer.conf) for `acer_wmi` and `linuwu_sense`. Review driver compatibility and plan how to restore the original modules before using it.
- The [systemd template](../packaging/systemd/powerchordd.service) expects a daemon in `/usr/bin` and conflicts with `power-profiles-daemon.service`. A privileged Linux daemon can apply the active profile at startup. Review [local access](../SECURITY.md) before deployment.

## Configuration and troubleshooting

| Symptom | Check |
| --- | --- |
| **Simülasyon** appears unexpectedly | The GUI falls back to its embedded simulator when the daemon is unreachable. Check `POWERCHORD_SOCKET` and run `./target/debug/powerchord status` from the same shell. |
| CLI and GUI disagree | The embedded simulator has no CLI socket. Start both clients with the same exported socket as above. |
| Controls are disabled | Check the daemon's read-only flag and reported device capabilities. |
| GUI shows an old build | Rebuild the frontend, then rebuild the Rust workspace. Exit via the tray before reopening. |
| Settings differ between sessions | User config defaults to `~/.config/powerchord/config.toml` under the XDG config directory. Root uses `/etc/powerchord/config.toml`. The daemon accepts `--config`. Grafit and Tutulma share a backend theme and store the finish locally. |

With no override, clients try the system socket at `/run/powerchord/powerchord.sock` if present, then the user path under `$XDG_RUNTIME_DIR` when the system socket is absent. See [socket resolution](../crates/powerchord-ipc/src/lib.rs) for the fallback path.
