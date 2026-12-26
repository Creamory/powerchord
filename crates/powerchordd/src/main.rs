use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use powerchord_core::{HardwareBackend, MockNitro16Backend, PowerChordConfig};
use powerchord_ipc::{default_socket_path, IpcRequest, IpcResponse};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Mutex;
use tracing::{error, info, warn};

#[derive(Debug, Parser)]
#[command(name = "powerchordd", about = "PowerChord background control daemon")]
struct Args {
    /// Run with the virtual Acer Nitro 16 AN16-41 simulator (Phase 1 default).
    #[arg(long, default_value_t = true)]
    mock: bool,

    /// Override Unix Domain Socket path.
    #[arg(long)]
    socket: Option<PathBuf>,

    /// Override TOML configuration file path.
    #[arg(long)]
    config: Option<PathBuf>,
}

type SharedBackend = Arc<Mutex<Box<dyn HardwareBackend>>>;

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

async fn handle_client(stream: UnixStream, backend: SharedBackend) {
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
                        let mut guard = backend.lock().await;
                        apply_request(guard.as_mut(), req)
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
    let socket_path = args.socket.unwrap_or_else(default_socket_path);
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

    let _use_mock = args.mock;
    let backend: SharedBackend = Arc::new(Mutex::new(Box::new(MockNitro16Backend::new(Some(
        config_path.clone(),
    )))));

    let listener = UnixListener::bind(&socket_path)?;
    info!(
        socket = %socket_path.display(),
        config = %config_path.display(),
        "powerchordd started in mock simulation mode"
    );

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
                        tokio::spawn(handle_client(stream, client_backend));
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
