mod display;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use powerchord_core::{
    normalize_hex6, ChordId, DgpuPowerState, FanMode, KeyboardConfig, MockWorkload,
    RgbEffect, SystemSnapshot,
};
use powerchord_ipc::{default_socket_path, send_request, IpcRequest, IpcResponse};

#[derive(Debug, Parser)]
#[command(name = "powerchord", about = "PowerChord CLI client")]
struct Cli {
    /// Override daemon Unix Domain Socket path.
    #[arg(long, global = true)]
    socket: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show current system telemetry, mode, and dGPU guard status.
    Status {
        /// Output raw JSON snapshot.
        #[arg(long)]
        json: bool,
    },
    /// Switch active chord mode.
    Mode { mode: ModeArg },
    /// Switch fan control mode.
    Fan { mode: FanArg },
    /// Set RTX 4060 TGP Watt limit (45..140).
    Tgp { watts: u16 },
    /// Enable or disable 80% battery charge limit.
    #[command(name = "battery-limit")]
    BatteryLimit { state: OnOff },
    /// Control 4-zone keyboard RGB lighting.
    Rgb {
        effect: RgbEffectArg,
        /// Hex RGB color (e.g. `38bdf8` or `#38bdf8`).
        #[arg(long, default_value = "38bdf8")]
        color: String,
        /// Backlight brightness percentage (0..100).
        #[arg(long, default_value_t = 65)]
        brightness: u8,
    },
    /// Enable or disable LCD Overdrive.
    Overdrive { state: OnOff },
    /// Inspect the displays of the running desktop session (read-only).
    Display {
        #[command(subcommand)]
        action: DisplayAction,
    },
    /// Lightweight user-session agent syncing internal display Hz with `powerchordd`.
    #[command(name = "session-agent")]
    SessionAgent,
    /// Toggle mock Nitro 16 simulation scenarios.
    Sim {
        #[command(subcommand)]
        action: SimAction,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    Low,
    Medium,
    Max,
    #[value(name = "max-llm")]
    MaxLlm,
}

impl From<ModeArg> for ChordId {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::Low => ChordId::Low,
            ModeArg::Medium => ChordId::Medium,
            ModeArg::Max => ChordId::Max,
            ModeArg::MaxLlm => ChordId::MaxLlm,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FanArg {
    Auto,
    Max,
    Custom,
}

impl From<FanArg> for FanMode {
    fn from(value: FanArg) -> Self {
        match value {
            FanArg::Auto => FanMode::Auto,
            FanArg::Max => FanMode::Max,
            FanArg::Custom => FanMode::Custom,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum RgbEffectArg {
    Static,
    Breathing,
    Wave,
    Off,
}

impl From<RgbEffectArg> for RgbEffect {
    fn from(value: RgbEffectArg) -> Self {
        match value {
            RgbEffectArg::Static => RgbEffect::Static,
            RgbEffectArg::Breathing => RgbEffect::Breathing,
            RgbEffectArg::Wave => RgbEffect::Wave,
            RgbEffectArg::Off => RgbEffect::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OnOff {
    On,
    Off,
}

impl OnOff {
    fn as_bool(self) -> bool {
        matches!(self, OnOff::On)
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum WorkloadArg {
    Idle,
    Moderate,
    Gaming,
    Llm,
}

impl From<WorkloadArg> for MockWorkload {
    fn from(value: WorkloadArg) -> Self {
        match value {
            WorkloadArg::Idle => MockWorkload::Idle,
            WorkloadArg::Moderate => MockWorkload::Moderate,
            WorkloadArg::Gaming => MockWorkload::Gaming,
            WorkloadArg::Llm => MockWorkload::LocalLlm,
        }
    }
}

#[derive(Debug, Subcommand)]
enum DisplayAction {
    /// List outputs with their advertised rates and what the active profile would change.
    Status,
}

#[derive(Debug, Subcommand)]
enum SimAction {
    /// Simulate HDMI-A-2 cable connected/disconnected.
    Hdmi { state: OnOff },
    /// Simulate discord-phoenix keeping the dGPU awake.
    Discord { state: OnOff },
    /// Simulate AC adapter plugged/unplugged.
    Ac { state: OnOff },
    /// Simulate active system workload.
    Workload { workload: WorkloadArg },
}

fn print_snapshot(snap: &SystemSnapshot) {
    let t = &snap.telemetry;
    let profile = snap.config.active_profile();
    let dgpu_label = match t.dgpu_power_state {
        DgpuPowerState::D3Cold => "D3cold (0.0W Uykuda)".to_string(),
        DgpuPowerState::D0Active => format!("D0 Active ({:.1}W)", t.dgpu_power_w),
    };
    let eta = t
        .estimated_hours_remaining
        .map(|h| format!("{h:.1} sa"))
        .unwrap_or_else(|| "Şarjda".to_string());

    println!("PowerChord — {} {}", snap.device.vendor, snap.device.model);
    println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
    println!(
        "  Mod           : {} ({})",
        snap.active_chord.display_name_tr(),
        snap.active_chord
    );
    println!(
        "  Backend       : {}{}{}",
        snap.backend_name,
        if snap.is_mock { " [sim]" } else { "" },
        if snap.read_only { " [salt-okunur]" } else { "" }
    );
    println!(
        "  CPU           : {:.1} °C  |  Yük {:.0}%  |  EPP {}  |  Boost {}",
        t.cpu_temp_c,
        t.cpu_usage_pct,
        profile.cpu_epp,
        if profile.cpu_boost { "açık" } else { "kapalı" }
    );
    if t.dgpu_power_state == DgpuPowerState::D3Cold {
        println!(
            "  dGPU ({})  : {}  |  TGP {}W",
            snap.device.dgpu_model, dgpu_label, profile.dgpu_tgp_limit_w
        );
    } else {
        println!(
            "  dGPU ({})  : {:.1} °C  |  Yük {:.0}%  |  {}  |  TGP {}W",
            snap.device.dgpu_model,
            t.gpu_temp_c,
            t.gpu_usage_pct,
            dgpu_label,
            profile.dgpu_tgp_limit_w
        );
    }
    println!(
        "  Fanlar        : Mod {}  |  CPU {} RPM ({}%)  |  GPU {} RPM ({}%)",
        profile.fan_mode, t.cpu_fan_rpm, t.cpu_fan_pct, t.gpu_fan_rpm, t.gpu_fan_pct
    );
    println!(
        "  Pil           : {:.0}%  |  {}  |  {:.1} W  |  Kalan: {}",
        t.battery_pct,
        if t.on_ac_power { "AC Şarjda" } else { "Pilde" },
        t.battery_power_w,
        eta
    );
    println!("  Ekran Yenileme: {}", display::refresh_summary(snap));
    if snap.is_mock {
        println!(
            "  Simülasyon    : HDMI={}  Discord={}  AC={}  Yük={}",
            if snap.sim.hdmi_connected { "on" } else { "off" },
            if snap.sim.discord_gpu_hog { "on" } else { "off" },
            if snap.sim.on_ac_power { "on" } else { "off" },
            snap.sim.workload
        );
    } else if !snap.capabilities.dgpu_wired_outputs.is_empty() {
        println!(
            "  dGPU Çıkışları: {} (bağlı: {})",
            snap.capabilities.dgpu_wired_outputs.join(", "),
            if snap.sim.hdmi_connected { "evet" } else { "hayır" }
        );
    }
    if !t.dgpu_processes.is_empty() {
        println!("  dGPU Süreçleri:");
        for proc_info in &t.dgpu_processes {
            println!(
                "    - {} (PID {}, {} MB VRAM)",
                proc_info.name, proc_info.pid, proc_info.vram_mb
            );
        }
    }
    if !t.warnings.is_empty() {
        println!("  Uyarılar:");
        for warning in &t.warnings {
            println!("    ! {warning}");
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let socket = cli.socket.unwrap_or_else(default_socket_path);

    let (request, json_mode) = match cli.command {
        Command::Display {
            action: DisplayAction::Status,
        } => return display::status(&socket),
        Command::SessionAgent => display::session_agent(socket),
        Command::Status { json } => (IpcRequest::GetSnapshot, json),
        Command::Mode { mode } => (
            IpcRequest::SetChord {
                chord: mode.into(),
            },
            false,
        ),
        Command::Fan { mode } => (IpcRequest::SetFanMode { mode: mode.into() }, false),
        Command::Tgp { watts } => (IpcRequest::SetDgpuTgpLimit { watts }, false),
        Command::BatteryLimit { state } => (
            IpcRequest::SetBatteryChargeLimit80 {
                enabled: state.as_bool(),
            },
            false,
        ),
        Command::Rgb {
            effect,
            color,
            brightness,
        } => {
            let hex = format!("#{}", normalize_hex6(&color));
            let keyboard = KeyboardConfig {
                zones: [hex.clone(), hex.clone(), hex.clone(), hex],
                brightness: brightness.min(100),
                effect: effect.into(),
                timeout_30s: true,
            };
            (IpcRequest::SetKeyboard { keyboard }, false)
        }
        Command::Overdrive { state } => (
            IpcRequest::SetLcdOverdrive {
                enabled: state.as_bool(),
            },
            false,
        ),
        Command::Sim { action } => match action {
            SimAction::Hdmi { state } => (
                IpcRequest::SetSimHdmi {
                    connected: state.as_bool(),
                },
                false,
            ),
            SimAction::Discord { state } => (
                IpcRequest::SetSimDiscordHog {
                    enabled: state.as_bool(),
                },
                false,
            ),
            SimAction::Ac { state } => (
                IpcRequest::SetSimAcPower {
                    on_ac: state.as_bool(),
                },
                false,
            ),
            SimAction::Workload { workload } => (
                IpcRequest::SetSimWorkload {
                    workload: workload.into(),
                },
                false,
            ),
        },
    };

    match send_request(&socket, &request) {
        Ok(IpcResponse::Ok { snapshot }) => {
            if json_mode {
                match serde_json::to_string_pretty(&snapshot) {
                    Ok(s) => println!("{s}"),
                    Err(err) => {
                        eprintln!("JSON serileştirme hatası: {err}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                print_snapshot(&snapshot);
            }
            ExitCode::SUCCESS
        }
        Ok(IpcResponse::Error { message }) => {
            eprintln!("Hata: {message}");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!(
                "powerchordd servisine bağlanılamadı ({}): {err}",
                socket.display()
            );
            ExitCode::FAILURE
        }
    }
}
