use std::fmt;
use std::process::Command;

use serde::{Deserialize, Serialize};

/// Detected Wayland/X11 compositor display control backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayBackendKind {
    KdeKscreen,
    Hyprland,
    Sway,
    X11Xrandr,
    Unknown,
}

impl fmt::Display for DisplayBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            DisplayBackendKind::KdeKscreen => "KDE / kscreen-doctor",
            DisplayBackendKind::Hyprland => "Hyprland / hyprctl",
            DisplayBackendKind::Sway => "Sway / swaymsg",
            DisplayBackendKind::X11Xrandr => "X11 / xrandr",
            DisplayBackendKind::Unknown => "Algılanamadı",
        };
        f.write_str(label)
    }
}

/// Single display mode option for the internal laptop panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayModeInfo {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: f64,
}

/// Detected internal laptop panel (`eDP-*`, `LVDS-*`, `DSI-*`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InternalPanelInfo {
    pub backend: DisplayBackendKind,
    pub name: String,
    pub current_mode_id: String,
    pub width: u32,
    pub height: u32,
    pub current_hz: f64,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub modes: Vec<DisplayModeInfo>,
}

/// Concrete command plan to switch the internal panel's refresh rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayCommandPlan {
    pub backend: DisplayBackendKind,
    pub panel_name: String,
    pub target_hz: u16,
    pub selected_mode_id: String,
    pub selected_hz: f64,
    pub already_active: bool,
    pub program: String,
    pub args: Vec<String>,
}

impl DisplayCommandPlan {
    pub fn command_line(&self) -> String {
        let mut parts = vec![self.program.clone()];
        parts.extend(self.args.iter().cloned());
        parts.join(" ")
    }
}

/// Returns `true` only for internal laptop panels — NEVER external `HDMI-*` / `DP-*` outputs.
pub fn is_internal_panel_name(name: &str) -> bool {
    name.starts_with("eDP") || name.starts_with("LVDS") || name.starts_with("DSI")
}

// ---------------------------------------------------------------------------
// KDE Plasma (`kscreen-doctor -j`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct KscreenRoot {
    #[serde(default)]
    outputs: Vec<KscreenOutput>,
}

#[derive(Debug, Deserialize)]
struct KscreenOutput {
    name: String,
    #[serde(default)]
    connected: bool,
    #[serde(default)]
    enabled: bool,
    #[serde(default, rename = "currentModeId")]
    current_mode_id: String,
    #[serde(default)]
    modes: Vec<KscreenMode>,
}

#[derive(Debug, Deserialize)]
struct KscreenMode {
    id: String,
    size: KscreenSize,
    #[serde(rename = "refreshRate")]
    refresh_rate: f64,
}

#[derive(Debug, Deserialize)]
struct KscreenSize {
    width: u32,
    height: u32,
}

/// Parses `kscreen-doctor -j` JSON output and extracts the active internal panel.
pub fn parse_kscreen_json(raw: &str) -> Option<InternalPanelInfo> {
    let parsed: KscreenRoot = serde_json::from_str(raw).ok()?;
    let output = parsed
        .outputs
        .into_iter()
        .find(|o| o.connected && o.enabled && is_internal_panel_name(&o.name))?;

    let modes: Vec<DisplayModeInfo> = output
        .modes
        .into_iter()
        .map(|m| DisplayModeInfo {
            id: m.id,
            width: m.size.width,
            height: m.size.height,
            refresh_rate: m.refresh_rate,
        })
        .collect();

    let current = modes
        .iter()
        .find(|m| m.id == output.current_mode_id)
        .or_else(|| modes.first())?;

    Some(InternalPanelInfo {
        backend: DisplayBackendKind::KdeKscreen,
        name: output.name,
        current_mode_id: output.current_mode_id,
        width: current.width,
        height: current.height,
        current_hz: current.refresh_rate,
        x: 0,
        y: 0,
        scale: 1.0,
        modes,
    })
}

/// Selects the closest refresh rate at the panel's current `(width, height)` for `kscreen-doctor`.
pub fn plan_kscreen_hz(panel: &InternalPanelInfo, target_hz: u16) -> Option<DisplayCommandPlan> {
    let selected = select_closest_mode(panel, target_hz)?;
    let already_active = panel.current_mode_id == selected.id;
    let arg = format!("output.{}.mode.{}", panel.name, selected.id);
    Some(DisplayCommandPlan {
        backend: DisplayBackendKind::KdeKscreen,
        panel_name: panel.name.clone(),
        target_hz,
        selected_mode_id: selected.id.clone(),
        selected_hz: selected.refresh_rate,
        already_active,
        program: "kscreen-doctor".to_string(),
        args: vec![arg],
    })
}

// ---------------------------------------------------------------------------
// Hyprland (`hyprctl -j monitors`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct HyprMonitor {
    name: String,
    width: u32,
    height: u32,
    #[serde(default, rename = "refreshRate")]
    refresh_rate: f64,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default = "default_scale")]
    scale: f64,
    #[serde(default, rename = "availableModes")]
    available_modes: Vec<String>,
}

const fn default_scale() -> f64 {
    1.0
}

fn parse_mode_string(mode: &str) -> Option<(u32, u32, f64)> {
    // Handles strings like "1920x1200@165.00Hz" or "1920x1200@60.03"
    let cleaned = mode.trim().trim_end_matches("Hz").trim_end_matches("hz");
    let (res, hz_str) = cleaned.split_once('@')?;
    let (w_str, h_str) = res.split_once('x')?;
    let width = w_str.trim().parse::<u32>().ok()?;
    let height = h_str.trim().parse::<u32>().ok()?;
    let hz = hz_str.trim().parse::<f64>().ok()?;
    Some((width, height, hz))
}

/// Parses `hyprctl -j monitors` JSON output and extracts the internal laptop panel.
pub fn parse_hyprland_monitors_json(raw: &str) -> Option<InternalPanelInfo> {
    let monitors: Vec<HyprMonitor> = serde_json::from_str(raw).ok()?;
    let mon = monitors
        .into_iter()
        .find(|m| is_internal_panel_name(&m.name))?;

    let modes: Vec<DisplayModeInfo> = mon
        .available_modes
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (w, h, hz) = parse_mode_string(s)?;
            Some(DisplayModeInfo {
                id: format!("{w}x{h}@{hz:.2}"),
                width: w,
                height: h,
                refresh_rate: hz,
            })
            .or_else(|| {
                let _ = i;
                None
            })
        })
        .collect();

    Some(InternalPanelInfo {
        backend: DisplayBackendKind::Hyprland,
        name: mon.name,
        current_mode_id: format!("{}x{}@{:.2}", mon.width, mon.height, mon.refresh_rate),
        width: mon.width,
        height: mon.height,
        current_hz: mon.refresh_rate,
        x: mon.x,
        y: mon.y,
        scale: mon.scale,
        modes,
    })
}

/// Builds a `hyprctl keyword monitor ...` refresh-rate plan.
pub fn plan_hyprland_hz(panel: &InternalPanelInfo, target_hz: u16) -> Option<DisplayCommandPlan> {
    let selected = select_closest_mode(panel, target_hz)?;
    let already_active = (panel.current_hz - selected.refresh_rate).abs() < 0.5;
    let spec = format!(
        "{},{}x{}@{:.2},{}x{},{}",
        panel.name, selected.width, selected.height, selected.refresh_rate, panel.x, panel.y, panel.scale
    );
    Some(DisplayCommandPlan {
        backend: DisplayBackendKind::Hyprland,
        panel_name: panel.name.clone(),
        target_hz,
        selected_mode_id: selected.id.clone(),
        selected_hz: selected.refresh_rate,
        already_active,
        program: "hyprctl".to_string(),
        args: vec!["keyword".to_string(), "monitor".to_string(), spec],
    })
}

// ---------------------------------------------------------------------------
// Sway / wlroots (`swaymsg -t get_outputs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct SwayOutput {
    name: String,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    current_mode: Option<SwayMode>,
    #[serde(default)]
    modes: Vec<SwayMode>,
}

#[derive(Debug, Deserialize)]
struct SwayMode {
    width: u32,
    height: u32,
    refresh: u32, // millihertz
}

pub fn parse_sway_outputs_json(raw: &str) -> Option<InternalPanelInfo> {
    let outputs: Vec<SwayOutput> = serde_json::from_str(raw).ok()?;
    let out = outputs
        .into_iter()
        .find(|o| o.active && is_internal_panel_name(&o.name))?;
    let current = out.current_mode?;
    let modes: Vec<DisplayModeInfo> = out
        .modes
        .into_iter()
        .map(|m| {
            let hz = m.refresh as f64 / 1000.0;
            DisplayModeInfo {
                id: format!("{}x{}@{:.3}Hz", m.width, m.height, hz),
                width: m.width,
                height: m.height,
                refresh_rate: hz,
            }
        })
        .collect();
    let curr_hz = current.refresh as f64 / 1000.0;
    Some(InternalPanelInfo {
        backend: DisplayBackendKind::Sway,
        name: out.name,
        current_mode_id: format!("{}x{}@{:.3}Hz", current.width, current.height, curr_hz),
        width: current.width,
        height: current.height,
        current_hz: curr_hz,
        x: 0,
        y: 0,
        scale: 1.0,
        modes,
    })
}

pub fn plan_sway_hz(panel: &InternalPanelInfo, target_hz: u16) -> Option<DisplayCommandPlan> {
    let selected = select_closest_mode(panel, target_hz)?;
    let already_active = (panel.current_hz - selected.refresh_rate).abs() < 0.5;
    Some(DisplayCommandPlan {
        backend: DisplayBackendKind::Sway,
        panel_name: panel.name.clone(),
        target_hz,
        selected_mode_id: selected.id.clone(),
        selected_hz: selected.refresh_rate,
        already_active,
        program: "swaymsg".to_string(),
        args: vec![
            "output".to_string(),
            panel.name.clone(),
            "mode".to_string(),
            selected.id.clone(),
        ],
    })
}

// ---------------------------------------------------------------------------
// X11 Fallback (`xrandr`)
// ---------------------------------------------------------------------------

pub fn parse_xrandr_output(raw: &str) -> Option<InternalPanelInfo> {
    let mut current_name: Option<String> = None;
    let mut width = 0_u32;
    let mut height = 0_u32;
    let mut current_hz = 0.0_f64;
    let mut modes = Vec::new();

    for line in raw.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            if let Some(name) = current_name.take() {
                if !modes.is_empty() && width > 0 {
                    return Some(InternalPanelInfo {
                        backend: DisplayBackendKind::X11Xrandr,
                        name,
                        current_mode_id: format!("{width}x{height}@{current_hz:.2}"),
                        width,
                        height,
                        current_hz,
                        x: 0,
                        y: 0,
                        scale: 1.0,
                        modes,
                    });
                }
                modes.clear();
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 && parts[1] == "connected" && is_internal_panel_name(parts[0]) {
                current_name = Some(parts[0].to_string());
                width = 0;
                height = 0;
                current_hz = 0.0;
            }
            continue;
        }

        if current_name.is_none() {
            continue;
        }

        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let Some((w_str, h_str)) = tokens[0].split_once('x') else {
            continue;
        };
        let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) else {
            continue;
        };
        for rate_tok in &tokens[1..] {
            let is_current = rate_tok.contains('*');
            let cleaned = rate_tok.trim_matches(|c| c == '*' || c == '+');
            if let Ok(hz) = cleaned.parse::<f64>() {
                modes.push(DisplayModeInfo {
                    id: format!("{w}x{h}@{hz:.2}"),
                    width: w,
                    height: h,
                    refresh_rate: hz,
                });
                if is_current {
                    width = w;
                    height = h;
                    current_hz = hz;
                }
            }
        }
    }

    current_name.filter(|_| !modes.is_empty() && width > 0).map(|name| {
        InternalPanelInfo {
            backend: DisplayBackendKind::X11Xrandr,
            name,
            current_mode_id: format!("{width}x{height}@{current_hz:.2}"),
            width,
            height,
            current_hz,
            x: 0,
            y: 0,
            scale: 1.0,
            modes,
        }
    })
}

pub fn plan_xrandr_hz(panel: &InternalPanelInfo, target_hz: u16) -> Option<DisplayCommandPlan> {
    let selected = select_closest_mode(panel, target_hz)?;
    let already_active = (panel.current_hz - selected.refresh_rate).abs() < 0.5;
    Some(DisplayCommandPlan {
        backend: DisplayBackendKind::X11Xrandr,
        panel_name: panel.name.clone(),
        target_hz,
        selected_mode_id: selected.id.clone(),
        selected_hz: selected.refresh_rate,
        already_active,
        program: "xrandr".to_string(),
        args: vec![
            "--output".to_string(),
            panel.name.clone(),
            "--mode".to_string(),
            format!("{}x{}", selected.width, selected.height),
            "--rate".to_string(),
            format!("{:.2}", selected.refresh_rate),
        ],
    })
}

fn select_closest_mode(panel: &InternalPanelInfo, target_hz: u16) -> Option<&DisplayModeInfo> {
    let target = target_hz as f64;
    panel
        .modes
        .iter()
        .filter(|m| m.width == panel.width && m.height == panel.height)
        .min_by(|a, b| {
            let da = (a.refresh_rate - target).abs();
            let db = (b.refresh_rate - target).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
}

/// High-level user-session display manager supporting KDE, Hyprland, Sway, and X11.
pub struct DisplayManager;

impl DisplayManager {
    /// Detects the active desktop compositor and internal laptop panel (read-only).
    pub fn detect_panel() -> Option<InternalPanelInfo> {
        if let Ok(output) = Command::new("kscreen-doctor").arg("-j").output() {
            if output.status.success() {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    if let Some(panel) = parse_kscreen_json(&text) {
                        return Some(panel);
                    }
                }
            }
        }

        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            if let Ok(output) = Command::new("hyprctl").args(["-j", "monitors"]).output() {
                if output.status.success() {
                    if let Ok(text) = String::from_utf8(output.stdout) {
                        if let Some(panel) = parse_hyprland_monitors_json(&text) {
                            return Some(panel);
                        }
                    }
                }
            }
        }

        if std::env::var_os("SWAYSOCK").is_some() {
            if let Ok(output) = Command::new("swaymsg").args(["-t", "get_outputs"]).output() {
                if output.status.success() {
                    if let Ok(text) = String::from_utf8(output.stdout) {
                        if let Some(panel) = parse_sway_outputs_json(&text) {
                            return Some(panel);
                        }
                    }
                }
            }
        }

        if std::env::var("XDG_SESSION_TYPE")
            .ok()
            .is_some_and(|s| s.eq_ignore_ascii_case("x11"))
        {
            if let Ok(output) = Command::new("xrandr").arg("--query").output() {
                if output.status.success() {
                    if let Ok(text) = String::from_utf8(output.stdout) {
                        if let Some(panel) = parse_xrandr_output(&text) {
                            return Some(panel);
                        }
                    }
                }
            }
        }

        None
    }

    /// Computes the exact refresh-rate command plan for the given internal panel.
    pub fn plan_refresh_rate(panel: &InternalPanelInfo, target_hz: u16) -> Option<DisplayCommandPlan> {
        match panel.backend {
            DisplayBackendKind::KdeKscreen => plan_kscreen_hz(panel, target_hz),
            DisplayBackendKind::Hyprland => plan_hyprland_hz(panel, target_hz),
            DisplayBackendKind::Sway => plan_sway_hz(panel, target_hz),
            DisplayBackendKind::X11Xrandr => plan_xrandr_hz(panel, target_hz),
            DisplayBackendKind::Unknown => None,
        }
    }

    /// Plans and optionally executes a refresh-rate change on the internal panel only.
    pub fn apply_refresh_rate(
        target_hz: u16,
        dry_run: bool,
    ) -> Result<Option<DisplayCommandPlan>, String> {
        let Some(panel) = Self::detect_panel() else {
            return Ok(None);
        };
        let Some(plan) = Self::plan_refresh_rate(&panel, target_hz) else {
            return Ok(None);
        };
        if dry_run || plan.already_active {
            return Ok(Some(plan));
        }
        let status = Command::new(&plan.program)
            .args(&plan.args)
            .status()
            .map_err(|e| format!("failed to run {}: {e}", plan.program))?;
        if !status.success() {
            return Err(format!(
                "{} exited with status {status}",
                plan.command_line()
            ));
        }
        Ok(Some(plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kscreen_selects_edp1_closest_hz_and_ignores_hdmi() {
        let raw = r#"{
            "outputs": [
                {
                    "name": "HDMI-A-2",
                    "connected": true,
                    "enabled": true,
                    "currentModeId": "4",
                    "modes": [
                        { "id": "4", "size": { "width": 2560, "height": 1440 }, "refreshRate": 144.0 }
                    ]
                },
                {
                    "name": "eDP-1",
                    "connected": true,
                    "enabled": true,
                    "currentModeId": "35",
                    "modes": [
                        { "id": "35", "size": { "width": 1920, "height": 1200 }, "refreshRate": 165.002 },
                        { "id": "36", "size": { "width": 1920, "height": 1200 }, "refreshRate": 60.025 },
                        { "id": "37", "size": { "width": 1920, "height": 1080 }, "refreshRate": 60.0 }
                    ]
                }
            ]
        }"#;

        let panel = parse_kscreen_json(raw).expect("should find eDP-1");
        assert_eq!(panel.name, "eDP-1");
        assert_eq!(panel.width, 1920);
        assert_eq!(panel.height, 1200);
        assert_eq!(panel.current_mode_id, "35");

        let plan_60 = plan_kscreen_hz(&panel, 60).unwrap();
        assert_eq!(plan_60.selected_mode_id, "36");
        assert!(!plan_60.already_active);
        assert_eq!(plan_60.command_line(), "kscreen-doctor output.eDP-1.mode.36");

        let plan_165 = plan_kscreen_hz(&panel, 165).unwrap();
        assert_eq!(plan_165.selected_mode_id, "35");
        assert!(plan_165.already_active);
    }

    #[test]
    fn hyprland_parser_plans_exact_monitor_keyword() {
        let raw = r#"[
            {
                "name": "HDMI-A-2",
                "width": 1920,
                "height": 1080,
                "refreshRate": 60.0,
                "x": 1920,
                "y": 0,
                "scale": 1.0,
                "availableModes": ["1920x1080@60.00Hz"]
            },
            {
                "name": "eDP-1",
                "width": 1920,
                "height": 1200,
                "refreshRate": 165.0,
                "x": 0,
                "y": 0,
                "scale": 1.25,
                "availableModes": ["1920x1200@165.00Hz", "1920x1200@60.03Hz", "1920x1080@60.00Hz"]
            }
        ]"#;

        let panel = parse_hyprland_monitors_json(raw).expect("should find eDP-1");
        assert_eq!(panel.name, "eDP-1");
        let plan_60 = plan_hyprland_hz(&panel, 60).unwrap();
        assert_eq!(plan_60.program, "hyprctl");
        assert_eq!(
            plan_60.command_line(),
            "hyprctl keyword monitor eDP-1,1920x1200@60.03,0x0,1.25"
        );
        assert!(!plan_60.already_active);
    }
}
