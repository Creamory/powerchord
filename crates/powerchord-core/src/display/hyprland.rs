//! Hyprland via `hyprctl`.
//!
//! `keyword monitor` replaces the whole monitor rule: everything not repeated falls back to its
//! default. The current state is therefore restated in full, and the switch is refused when a
//! property is active that the rule syntax cannot restate from what `hyprctl` reports.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{
    hz_to_mhz, CommandOutput, CommandSpec, DisplayMode, DisplayOutput, VariableRefresh,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Monitor {
    #[serde(default)]
    id: i64,
    name: String,
    width: u32,
    height: u32,
    refresh_rate: f64,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default = "one")]
    scale: f64,
    #[serde(default)]
    transform: i64,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    vrr: Option<bool>,
    #[serde(default)]
    current_format: Option<String>,
    #[serde(default)]
    mirror_of: Option<String>,
    #[serde(default)]
    available_modes: Vec<String>,
    #[serde(default)]
    color_management_preset: Option<String>,
    #[serde(default)]
    sdr_brightness: Option<f64>,
    #[serde(default)]
    sdr_saturation: Option<f64>,
    #[serde(default)]
    sdr_min_luminance: Option<f64>,
    #[serde(default)]
    sdr_max_luminance: Option<f64>,
}

fn one() -> f64 {
    1.0
}

pub(super) fn query_command() -> CommandSpec {
    CommandSpec::new("hyprctl", ["-j", "monitors", "all"])
}

/// `1920x1200@60.03Hz`; the original string stays the mode id.
fn parse_mode(raw: &str) -> Option<DisplayMode> {
    let (size, rate) = raw.trim().split_once('@')?;
    let (width, height) = size.split_once('x')?;
    let rate = rate.trim_end_matches("Hz").parse().ok()?;
    Some(DisplayMode {
        id: raw.trim().to_string(),
        width: width.parse().ok()?,
        height: height.parse().ok()?,
        refresh_mhz: hz_to_mhz(rate)?,
        preferred: false,
        interlaced: false,
    })
}

pub(super) fn parse(raw: &str) -> Result<Vec<DisplayOutput>, String> {
    let monitors: Vec<Monitor> = serde_json::from_str(raw).map_err(|err| err.to_string())?;
    let mirror_sources: Vec<String> = monitors
        .iter()
        .filter_map(|m| m.mirror_of.clone())
        .filter(|source| source != "none")
        .collect();
    Ok(monitors
        .into_iter()
        .map(|m| {
            let mut modes: Vec<DisplayMode> = Vec::new();
            for mode in m.available_modes.iter().filter_map(|raw| parse_mode(raw)) {
                if !modes.contains(&mode) {
                    modes.push(mode);
                }
            }
            let observed = hz_to_mhz(m.refresh_rate)
                .filter(|_| m.width > 0 && m.height > 0)
                .map(|refresh_mhz| DisplayMode {
                    id: format!("{}x{}@{:.2}Hz", m.width, m.height, m.refresh_rate),
                    width: m.width,
                    height: m.height,
                    refresh_mhz,
                    preferred: false,
                    interlaced: false,
                });
            let listed_as = observed.as_ref().and_then(|current| {
                modes
                    .iter()
                    .filter(|mode| mode.same_timing(current))
                    .min_by_key(|mode| mode.refresh_mhz.abs_diff(current.refresh_mhz))
            });
            let current_advertised = listed_as.is_some();
            // Keep the exact rate, but name the mode the way hyprctl lists it.
            let current = observed.clone().map(|mut current| {
                if let Some(mode) = listed_as {
                    current.id = mode.id.clone();
                }
                current
            });

            let mut settings = BTreeMap::new();
            let mut keep = |key: &str, value: Option<String>| {
                if let Some(value) = value {
                    settings.insert(key.to_string(), value);
                }
            };
            keep("currentFormat", m.current_format);
            keep("colorManagementPreset", m.color_management_preset);
            keep("sdrBrightness", m.sdr_brightness.map(|v| v.to_string()));
            keep("sdrSaturation", m.sdr_saturation.map(|v| v.to_string()));
            keep("sdrMinLuminance", m.sdr_min_luminance.map(|v| v.to_string()));
            keep("sdrMaxLuminance", m.sdr_max_luminance.map(|v| v.to_string()));

            DisplayOutput {
                mirrored: m.mirror_of.as_deref().is_some_and(|s| s != "none")
                    || mirror_sources.contains(&m.id.to_string())
                    || mirror_sources.contains(&m.name),
                name: m.name,
                connected: true,
                enabled: !m.disabled,
                current_advertised,
                current,
                modes,
                x: m.x,
                y: m.y,
                scale: m.scale,
                transform: m.transform.to_string(),
                variable_refresh: m.vrr.map(|on| {
                    if on {
                        VariableRefresh::On
                    } else {
                        VariableRefresh::Off
                    }
                }),
                settings,
            }
        })
        .collect())
}

pub(super) fn vrr_option_command() -> CommandSpec {
    CommandSpec::new("hyprctl", ["-j", "getoption", "misc:vrr"])
}

pub(super) fn parse_vrr_option(raw: &str) -> Option<i64> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    value.get("int")?.as_i64()
}

/// `hyprctl` rounds the scale to two decimals, but Hyprland works in 1/120 steps that divide the
/// resolution evenly. Recovers that step so that a restated 1.33 does not become a new scale.
fn exact_scale(scale: f64, mode: &DisplayMode) -> Option<String> {
    let nearest = (scale * 120.0).round() as i64;
    let mut candidates = (nearest - 1..=nearest + 1).filter(|&step| {
        step > 0
            && (step as f64 / 120.0 - scale).abs() <= 0.0051
            && [mode.width, mode.height]
                .iter()
                .all(|&size| i64::from(size) * 120 % step == 0)
    });
    let step = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    let text = format!("{:.6}", step as f64 / 120.0);
    Some(text.trim_end_matches('0').trim_end_matches('.').to_string())
}

/// Builds the full monitor rule, or explains which property cannot be carried over.
pub(super) fn switch_command(
    output: &DisplayOutput,
    mode: &DisplayMode,
    global_vrr: Option<i64>,
) -> Result<CommandSpec, String> {
    let refuse = |what: &str| Err(format!("Hyprland: {what} korunamayacağı için mod değiştirilmedi"));
    let setting = |key: &str| output.settings.get(key).map(String::as_str);
    let number = |key: &str| setting(key).and_then(|v| v.parse::<f64>().ok());

    if output.mirrored {
        return refuse("ekran yansıtma");
    }
    let Some(scale) = exact_scale(output.scale, mode) else {
        return refuse("kesirli ölçek");
    };
    let mut rule = format!(
        "{},{},{}x{},{scale}",
        output.name, mode.id, output.x, output.y
    );
    if output.transform != "0" {
        rule.push_str(&format!(",transform,{}", output.transform));
    }
    match setting("currentFormat") {
        Some("XRGB8888" | "XBGR8888") => {}
        Some("XRGB2101010" | "XBGR2101010") => rule.push_str(",bitdepth,10"),
        _ => return refuse("renk derinliği"),
    }
    match setting("colorManagementPreset") {
        None | Some("srgb") => {}
        // The luminance overrides behind HDR are not reported by hyprctl.
        Some(preset) if preset.starts_with("hdr") => return refuse("HDR ayarı"),
        Some(preset) if preset.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            rule.push_str(&format!(",cm,{preset}"));
        }
        Some(_) => return refuse("renk yönetimi"),
    }
    if number("sdrMinLuminance").is_some_and(|v| (v - 0.2).abs() > 0.001)
        || number("sdrMaxLuminance").is_some_and(|v| v != 80.0)
    {
        return refuse("SDR parlaklık aralığı");
    }
    for (key, keyword) in [
        ("sdrBrightness", "sdrbrightness"),
        ("sdrSaturation", "sdrsaturation"),
    ] {
        if let Some(value) = number(key).filter(|v| *v != 1.0) {
            rule.push_str(&format!(",{keyword},{value}"));
        }
    }
    // A rule without `vrr` follows misc:vrr. hyprctl reports whether VRR is on right now, not
    // the per-monitor policy, so an override is only restated when it is unambiguous.
    match (output.variable_refresh, global_vrr) {
        (None, _) => {}
        (Some(VariableRefresh::Off), Some(0)) | (Some(VariableRefresh::On), Some(1)) => {}
        (Some(VariableRefresh::Off), Some(1)) => rule.push_str(",vrr,0"),
        (Some(_), Some(2 | 3)) => {}
        _ => return refuse("değişken yenileme (VRR) kuralı"),
    }
    Ok(CommandSpec::new("hyprctl", ["keyword", "monitor", &rule]))
}

/// `hyprctl` exits with 0 even when the compositor rejects the request; only `ok` is success.
pub(super) fn check_reply(output: &CommandOutput) -> Result<(), String> {
    let reply = output.stdout.trim();
    if reply == "ok" {
        return Ok(());
    }
    if reply.contains("non-legacy") || reply.contains("unknown request") {
        return Err(
            "bu Hyprland sürümü/yapılandırması (Lua) `keyword monitor` komutunu desteklemiyor"
                .to_string(),
        );
    }
    Err(if reply.is_empty() {
        "hyprctl yanıt vermedi".to_string()
    } else {
        reply.to_string()
    })
}
