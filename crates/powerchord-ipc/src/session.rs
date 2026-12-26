//! Display session loop shared by the desktop app and `powerchord session-agent`: fetch the
//! request from the daemon, let [`SessionSync`] act on it, and report what it observed.

use std::path::Path;
use std::time::{Duration, Instant};

use powerchord_core::display::sync::DrmTopology;
use powerchord_core::display::{SystemRunner, WriterLock};
use powerchord_core::{DesktopSession, DisplayReport, SessionSync, SyncRequest};

use crate::{IpcError, IpcRequest, IpcResponse};

pub const POLL_INTERVAL: Duration = Duration::from_millis(1500);

type Transport = Box<dyn FnMut(&IpcRequest) -> Result<IpcResponse, IpcError> + Send>;

pub struct DisplaySessionClient {
    sync: SessionSync,
    send: Transport,
    /// Cleared when an older daemon does not know `report_display`.
    daemon_accepts_reports: bool,
    last_tick: u64,
}

impl DisplaySessionClient {
    pub fn new(
        sync: SessionSync,
        send: impl FnMut(&IpcRequest) -> Result<IpcResponse, IpcError> + Send + 'static,
    ) -> Self {
        Self {
            sync,
            send: Box::new(send),
            daemon_accepts_reports: true,
            last_tick: 0,
        }
    }

    /// Client for the desktop session this process runs in.
    pub fn for_desktop(
        send: impl FnMut(&IpcRequest) -> Result<IpcResponse, IpcError> + Send + 'static,
    ) -> Self {
        let sync = SessionSync::new(
            DesktopSession::from_env(),
            Box::new(SystemRunner::default()),
            Box::new(DrmTopology::new(Path::new("/sys"))),
            WriterLock::for_current_user(),
        );
        Self::new(sync, send)
    }

    /// One round. Returns the report if the desktop was looked at.
    pub fn step(&mut self) -> Option<DisplayReport> {
        self.step_at(Instant::now())
    }

    pub fn step_at(&mut self, now: Instant) -> Option<DisplayReport> {
        let Ok(IpcResponse::Ok { snapshot }) = (self.send)(&IpcRequest::GetSnapshot) else {
            return None;
        };
        if snapshot.tick_count < self.last_tick {
            // Restarted, possibly after an upgrade; it does not have the last report.
            self.daemon_accepts_reports = true;
            self.sync.observe_soon();
        }
        self.last_tick = snapshot.tick_count;

        let request = SyncRequest::from_snapshot(&snapshot)?;
        let report = self.sync.poll(now, &request)?;
        if self.daemon_accepts_reports {
            let message = IpcRequest::ReportDisplay {
                report: report.clone(),
            };
            if let Ok(IpcResponse::Error { message }) = (self.send)(&message) {
                if message.contains("unknown variant") {
                    self.daemon_accepts_reports = false;
                }
            }
        }
        Some(report)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use powerchord_core::display::sync::Topology;
    use powerchord_core::display::{CommandOutput, CommandRunner, CommandSpec, TopologySource};
    use powerchord_core::{
        ChordId, DisplayBackendKind, HardwareBackend, LinuxStandardBackend, SystemSnapshot,
    };

    use super::*;

    /// Sway panel that starts at 165 Hz and follows mode commands.
    struct Panel(Arc<Mutex<u32>>);

    impl CommandRunner for Panel {
        fn run(&self, command: &CommandSpec) -> Result<CommandOutput, String> {
            let mut mhz = self.0.lock().unwrap();
            if command.args.iter().any(|arg| arg == "mode") {
                *mhz = if command.args[4].contains("@60") { 60_000 } else { 165_000 };
            }
            Ok(CommandOutput {
                success: true,
                stdout: format!(
                    r#"[{{"name":"eDP-1","active":true,
                        "current_mode":{{"width":1920,"height":1200,"refresh":{mhz}}},
                        "modes":[{{"width":1920,"height":1200,"refresh":60000}},
                                 {{"width":1920,"height":1200,"refresh":165000}}]}}]"#
                ),
                stderr: String::new(),
            })
        }
        fn pause(&self, _: Duration) {}
    }

    struct Still;

    impl TopologySource for Still {
        fn read(&mut self) -> Topology {
            Topology::default()
        }
    }

    struct Daemon {
        backend: LinuxStandardBackend,
        knows_reports: bool,
        reports: u32,
    }

    impl Daemon {
        fn new(knows_reports: bool) -> Self {
            let none = std::env::temp_dir().join("powerchord-session-test-none");
            let mut backend =
                LinuxStandardBackend::with_roots(none.clone(), none, None, true, false);
            backend.set_chord(ChordId::Low).unwrap();
            Self {
                backend,
                knows_reports,
                reports: 0,
            }
        }

        fn snapshot(&self) -> SystemSnapshot {
            let mut snapshot = self.backend.snapshot();
            snapshot.read_only = false;
            if !self.knows_reports {
                snapshot.telemetry.display = None;
                snapshot.telemetry.active_refresh_hz =
                    snapshot.config.active_profile().display_refresh_hz;
            }
            snapshot
        }

        fn answer(&mut self, request: &IpcRequest) -> IpcResponse {
            if let IpcRequest::ReportDisplay { report } = request {
                self.reports += 1;
                if !self.knows_reports {
                    return IpcResponse::Error {
                        message: "invalid JSON request: unknown variant `report_display`, \
                                  expected one of `get_snapshot`"
                            .to_string(),
                    };
                }
                self.backend.report_display(report.clone()).unwrap();
            }
            IpcResponse::Ok {
                snapshot: Box::new(self.snapshot()),
            }
        }
    }

    fn client(
        name: &str,
        daemon: &Arc<Mutex<Daemon>>,
    ) -> (DisplaySessionClient, Arc<Mutex<u32>>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("powerchord-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let panel = Arc::new(Mutex::new(165_000));
        let sync = SessionSync::new(
            DesktopSession::Supported(DisplayBackendKind::Sway),
            Box::new(Panel(Arc::clone(&panel))),
            Box::new(Still),
            WriterLock::in_dir(&dir),
        );
        let daemon = Arc::clone(daemon);
        let client =
            DisplaySessionClient::new(sync, move |r| Ok(daemon.lock().unwrap().answer(r)));
        (client, panel, dir)
    }

    #[test]
    fn applies_the_profile_rate_and_reports_the_observed_one() {
        let daemon = Arc::new(Mutex::new(Daemon::new(true)));
        let (mut client, panel, dir) = client("session-new", &daemon);
        client.step().unwrap();
        assert_eq!(*panel.lock().unwrap(), 60_000);
        let telemetry = daemon.lock().unwrap().snapshot().telemetry;
        assert_eq!(telemetry.active_refresh_hz, 60);
        let report = telemetry.display.unwrap().report.unwrap();
        assert_eq!(report.available_mhz, [60_000, 165_000]);

        // A restarted daemon gets a new report without waiting for the next refresh.
        client.last_tick = 100;
        assert!(client.step().is_some());
        assert_eq!(daemon.lock().unwrap().reports, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn works_with_a_daemon_that_rejects_reports() {
        let daemon = Arc::new(Mutex::new(Daemon::new(false)));
        let (mut client, panel, dir) = client("session-old", &daemon);
        let start = Instant::now();
        assert!(client.step_at(start).is_some());
        assert_eq!(*panel.lock().unwrap(), 60_000);
        for minute in 1..10 {
            assert!(client.step_at(start + Duration::from_secs(60 * minute)).is_some());
        }
        assert_eq!(daemon.lock().unwrap().reports, 1, "kept sending a rejected request");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn report_request_wire_format() {
        let json = r#"{"cmd":"report_display","report":{"backend":"kde-kscreen",
            "requested_hz":60,"status":"already-active","future_field":1}}"#;
        let IpcRequest::ReportDisplay { report } = serde_json::from_str(json).unwrap() else {
            panic!("wrong variant");
        };
        assert_eq!(report.backend, DisplayBackendKind::KdeKscreen);
        assert_eq!(report.observed, None);
    }
}
