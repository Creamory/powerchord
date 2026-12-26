use std::time::{Duration, Instant};

use crate::display::DisplayBackendKind::*;
use crate::display::{
    CommandRunner, CommandSpec, DesktopSession, DisplayBackendKind, SystemRunner,
};

fn detect(env: &[(&str, &str)]) -> DesktopSession {
    DesktopSession::detect(|key| {
        env.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    })
}

#[test]
fn exactly_the_running_desktop_is_chosen() {
    let cases: &[(&[(&str, &str)], DisplayBackendKind)] = &[
        (&[("XDG_CURRENT_DESKTOP", "KDE")], KdeKscreen),
        (&[("XDG_CURRENT_DESKTOP", "KDE"), ("XDG_SESSION_TYPE", "x11")], KdeKscreen),
        // Leaked from a nested or previous session.
        (&[("XDG_CURRENT_DESKTOP", "KDE"), ("HYPRLAND_INSTANCE_SIGNATURE", "x")], KdeKscreen),
        (&[("XDG_CURRENT_DESKTOP", "Hyprland"), ("XDG_SESSION_TYPE", "wayland")], Hyprland),
        (&[("XDG_CURRENT_DESKTOP", "sway:wlroots")], Sway),
        (&[("SWAYSOCK", "/run/x"), ("WAYLAND_DISPLAY", "wayland-1"), ("DISPLAY", ":0")], Sway),
        (&[("HYPRLAND_INSTANCE_SIGNATURE", "x"), ("WAYLAND_DISPLAY", "wayland-1")], Hyprland),
        (&[("XDG_CURRENT_DESKTOP", "XFCE"), ("XDG_SESSION_TYPE", "x11")], X11Xrandr),
        (&[("XDG_CURRENT_DESKTOP", "GNOME"), ("XDG_SESSION_TYPE", "x11")], X11Xrandr),
        (&[("DISPLAY", ":0")], X11Xrandr),
    ];
    for (env, kind) in cases {
        assert_eq!(detect(env), DesktopSession::Supported(*kind), "{env:?}");
    }
}

#[test]
fn unsupported_desktops_say_so_by_name() {
    let session = detect(&[
        ("XDG_CURRENT_DESKTOP", "GNOME"),
        ("XDG_SESSION_TYPE", "wayland"),
        ("DISPLAY", ":0"),
    ]);
    assert_eq!(session, DesktopSession::Unsupported("GNOME".to_string()));
    assert!(session.unsupported_reason().contains("GNOME"));
    for env in [&[][..], &[("XDG_SESSION_TYPE", "tty")][..]] {
        assert_eq!(detect(env), DesktopSession::Unsupported(String::new()));
    }
}

#[test]
fn system_runner_reports_output_missing_tools_and_timeouts() {
    let runner = SystemRunner::default();
    let output = runner
        .run(&CommandSpec::new("sh", ["-c", "echo out; echo err >&2; exit 3"]))
        .unwrap();
    assert_eq!((output.success, output.stdout.trim(), output.stderr.trim()), (false, "out", "err"));

    let err = runner
        .run(&CommandSpec::new("powerchord-no-such-tool", ["-j"]))
        .unwrap_err();
    assert!(err.contains("bulunamadı"), "{err}");

    // The background child keeps the pipes open after the shell is killed.
    let started = Instant::now();
    let err = SystemRunner::with_timeout(Duration::from_millis(50))
        .run(&CommandSpec::new("sh", ["-c", "tail -f /dev/null & wait"]))
        .unwrap_err();
    assert!(err.contains("zaman aşımı"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(4));
}
