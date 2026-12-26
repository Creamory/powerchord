mod dbus_bridge;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use powerchord_core::{
    HardwareBackend, LinuxStandardBackend, MockNitro16Backend, PowerChordConfig,
};
use powerchord_ipc::{default_daemon_socket_path, IpcRequest, IpcResponse};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Mutex;
use tracing::{error, info, warn};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum BackendArg {
    Auto,
    Linux,
    Mock,
}

#[derive(Debug, Parser)]
#[command(name = "powerchordd", about = "PowerChord background control daemon")]
struct Args {
    /// Hardware backend selection (`auto`, `linux`, or `mock`).
    #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
    backend: BackendArg,

    /// Shortcut for `--backend mock`.
    #[arg(long, default_value_t = false)]
    mock: bool,

    /// Run Linux backend in read-only mode (no sysfs/NVML writes).
    #[arg(long, default_value_t = false)]
    read_only: bool,

    /// Disable the UPower.PowerProfiles D-Bus bridge.
    #[arg(long, default_value_t = false)]
    no_dbus: bool,

    /// Bind D-Bus bridge to the Session Bus instead of System Bus (useful for testing).
    #[arg(long, default_value_t = false)]
    dbus_session: bool,

    /// Override Unix Domain Socket path.
    #[arg(long)]
    socket: Option<PathBuf>,

    /// Override TOML configuration file path.
    #[arg(long)]
    config: Option<PathBuf>,
}

type SharedBackend = Arc<Mutex<Box<dyn HardwareBackend>>>;

fn current_uid() -> u32 {
    fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(1000)
}

fn apply_request(backend: &mut dyn HardwareBackend, request: IpcRequest) -> IpcResponse {
    let result = match request {
        IpcRequest::GetSnapshot => Ok(()),
        IpcRequest::SetChord { chord } => backend.set_chord(chord),
        IpcRequest::SetFanMode { mode } => backend.set_fan_mode(mode),
        IpcRequest::SetDgpuTgpLimit { watts } => backend.set_dgpu_tgp_limit(watts),
        IpcRequest::UpdateChordProfile { profile } => backend.update_chord_profile(profile),
        IpcRequest::SetFanCurves {
            chord,
            cpu_curve,
            gpu_curve,
        } => backend.set_fan_curves(chord, cpu_curve, gpu_curve),
        IpcRequest::SetBatteryChargeLimit80 { enabled } => {
            backend.set_battery_charge_limit_80(enabled)
        }
        IpcRequest::SetAutomation { automation } => backend.set_automation(automation),
        IpcRequest::SetKeyboard { keyboard } => backend.set_keyboard(keyboard),
        IpcRequest::SetUsbOffCharging { mode } => backend.set_usb_off_charging(mode),
        IpcRequest::SetLcdOverdrive { enabled } => backend.set_lcd_overdrive(enabled),
        IpcRequest::SetBootSound { enabled } => backend.set_boot_sound(enabled),
        IpcRequest::SetTheme { theme } => backend.set_theme(theme),
        IpcRequest::ReleaseDgpuProcess { pid } => backend.release_dgpu_process(pid),
        IpcRequest::SetSimHdmi { connected } => backend.set_sim_hdmi(connected),
        IpcRequest::SetSimDiscordHog { enabled } => backend.set_sim_discord_hog(enabled),
        IpcRequest::SetSimAcPower { on_ac } => backend.set_sim_ac_power(on_ac),
        IpcRequest::SetSimWorkload { workload } => backend.set_sim_workload(workload),
        IpcRequest::ReportDisplay { report } => backend.report_display(report),
    };

    match result {
        Ok(()) => IpcResponse::Ok {
            snapshot: Box::new(backend.snapshot()),
        },
        Err(err) => IpcResponse::Error {
            message: err.to_string(),
        },
    }
}

fn is_authorized_peer(peer_uid: Option<u32>, daemon_uid: u32) -> bool {
    match peer_uid {
        Some(uid) => uid == 0 || uid == daemon_uid || (uid >= 1000 && uid != 65534),
        None => false,
    }
}

async fn handle_client(stream: UnixStream, backend: SharedBackend, daemon_uid: u32) {
    let peer_uid = stream.peer_cred().ok().map(|c| c.uid());
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let response = match serde_json::from_str::<IpcRequest>(trimmed) {
                    Ok(req) => {
                        if !matches!(req, IpcRequest::GetSnapshot)
                            && !is_authorized_peer(peer_uid, daemon_uid)
                        {
                            IpcResponse::Error {
                                message: format!(
                                    "yetkisiz IPC istemcisi (uid={peer_uid:?}): durum değiştirme reddedildi"
                                ),
                            }
                        } else {
                            let mut guard = backend.lock().await;
                            apply_request(guard.as_mut(), req)
                        }
                    }
                    Err(err) => IpcResponse::Error {
                        message: format!("invalid JSON request: {err}"),
                    },
                };
                match serde_json::to_string(&response) {
                    Ok(mut json) => {
                        json.push('\n');
                        if let Err(err) = write_half.write_all(json.as_bytes()).await {
                            warn!("failed to write response: {err}");
                            break;
                        }
                        if let Err(err) = write_half.flush().await {
                            warn!("failed to flush response: {err}");
                            break;
                        }
                    }
                    Err(err) => {
                        error!("failed to serialize response: {err}");
                        break;
                    }
                }
            }
            Err(err) => {
                warn!("client read error: {err}");
                break;
            }
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let socket_path = args.socket.unwrap_or_else(default_daemon_socket_path);
    let config_path = args
        .config
        .unwrap_or_else(PowerChordConfig::default_config_path);

    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    if socket_path.exists() {
        fs::remove_file(&socket_path)?;
    }

    let uid = current_uid();
    let selected_backend = if args.mock {
        BackendArg::Mock
    } else {
        args.backend
    };

    let (backend_box, mode_label): (Box<dyn HardwareBackend>, &'static str) = match selected_backend
    {
        BackendArg::Mock => (
            Box::new(MockNitro16Backend::new(Some(config_path.clone()))),
            "mock",
        ),
        BackendArg::Linux => {
            if uid != 0 && !args.read_only {
                warn!("root yetkisi yok; LinuxStandardBackend otomatik salt-okunur modda başlatılıyor");
            }
            (
                Box::new(LinuxStandardBackend::new(
                    Some(config_path.clone()),
                    args.read_only,
                )),
                "linux",
            )
        }
        BackendArg::Auto => {
            if PathBuf::from("/sys/class/power_supply").exists() {
                if uid != 0 && !args.read_only {
                    warn!("root yetkisi yok; LinuxStandardBackend otomatik salt-okunur modda başlatılıyor");
                }
                (
                    Box::new(LinuxStandardBackend::new(
                        Some(config_path.clone()),
                        args.read_only,
                    )),
                    "linux",
                )
            } else {
                (
                    Box::new(MockNitro16Backend::new(Some(config_path.clone()))),
                    "mock",
                )
            }
        }
    };

    let backend: SharedBackend = Arc::new(Mutex::new(backend_box));
    let listener = UnixListener::bind(&socket_path)?;
    if uid == 0 {
        // Allow desktop user clients to reach the root daemon socket.
        let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o666));
    }

    info!(
        backend = mode_label,
        read_only = args.read_only || (mode_label == "linux" && uid != 0),
        socket = %socket_path.display(),
        config = %config_path.display(),
        "powerchordd started"
    );

    // Keep the D-Bus connection alive for the lifetime of the daemon if enabled.
    let _dbus_conn = if !args.no_dbus && (uid == 0 || args.dbus_session) {
        dbus_bridge::start_dbus_bridge(Arc::clone(&backend), args.dbus_session).await
    } else {
        if !args.no_dbus {
            info!("root olmadığı için System D-Bus köprüsü atlandı (--dbus-session ile test edilebilir)");
        }
        None
    };

    let ticker_backend = Arc::clone(&backend);
    let ticker = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            let mut guard = ticker_backend.lock().await;
            guard.tick();
        }
    });

    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("shutdown signal received, stopping powerchordd");
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let client_backend = Arc::clone(&backend);
                        tokio::spawn(handle_client(stream, client_backend, uid));
                    }
                    Err(err) => {
                        error!("accept error: {err}");
                    }
                }
            }
        }
    }

    ticker.abort();
    let _ = fs::remove_file(&socket_path);
    info!("powerchordd exited cleanly");
    Ok(())
}
