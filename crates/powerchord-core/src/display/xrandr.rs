//! X11 via `xrandr`.
//!
//! `--current` avoids a hardware re-probe (EDID reads, waking a sleeping GPU). `--verbose` adds
//! mode XIDs, so that a switch names exactly one timing even with duplicated modelines, and the
//! pixel clock from which the exact rate follows. Only `--output X --mode ID` is ever set, which
//! keeps the position, rotation, transform and every other CRTC.

use std::collections::BTreeMap;

use super::{hz_to_mhz, CommandSpec, DisplayMode, DisplayOutput};

pub(super) fn query_command() -> CommandSpec {
    CommandSpec::new("xrandr", ["--current", "--verbose"])
}

fn number_after(tokens: &[&str], key: &str) -> Option<u32> {
    let at = tokens.iter().position(|t| *t == key)?;
    tokens.get(at + 1)?.parse().ok()
}

/// `1920x1200+0+0` -> `(0, 0)`
fn parse_geometry(token: &str) -> Option<(i32, i32)> {
    let (size, rest) = token.split_at(token.find(['+', '-'])?);
    let (width, height) = size.split_once('x')?;
    width.parse::<u32>().ok()?;
    height.parse::<u32>().ok()?;
    // xrandr prints "%dx%d+%d+%d", so a negative offset looks like `+-10`.
    let mut offsets = rest.strip_prefix('+')?.splitn(2, '+');
    Some((offsets.next()?.parse().ok()?, offsets.next()?.parse().ok()?))
}

struct PendingMode {
    mode: DisplayMode,
    current: bool,
    clock_hz: f64,
    h_total: u32,
    double_scan: bool,
}

/// `  1920x1200 (0x4a) 316.800MHz +HSync -VSync *current +preferred`
fn parse_mode_header(line: &str) -> Option<PendingMode> {
    let (_, rest) = line.split_once(" (0x")?;
    let (xid, rest) = rest.split_once(')')?;
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let clock_mhz: f64 = tokens.first()?.strip_suffix("MHz")?.parse().ok()?;
    Some(PendingMode {
        mode: DisplayMode {
            id: format!("0x{xid}"),
            width: 0,
            height: 0,
            refresh_mhz: 0,
            preferred: tokens.contains(&"+preferred"),
            interlaced: tokens.contains(&"Interlace"),
            rounding_mhz: 0,
        },
        current: tokens.contains(&"*current"),
        clock_hz: clock_mhz * 1_000_000.0,
        h_total: 0,
        double_scan: tokens.contains(&"DoubleScan"),
    })
}

fn parse_output_header(line: &str) -> Option<DisplayOutput> {
    let mut words = line.split_whitespace();
    let name = words.next()?.to_string();
    let connected = match words.next()? {
        "connected" => true,
        "disconnected" | "unknown" => false,
        _ => return None,
    };
    // Everything up to the parenthesised list of supported rotations.
    let active_part = line.split(" (normal").next().unwrap_or(line);
    let tokens: Vec<&str> = active_part.split_whitespace().skip(2).collect();
    let geometry_at = tokens.iter().position(|t| parse_geometry(t).is_some());
    let position = geometry_at.and_then(|at| parse_geometry(tokens[at]));
    let transform = geometry_at
        .map(|at| {
            tokens[at + 1..]
                .iter()
                .filter(|t| !t.starts_with("(0x"))
                .copied()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "normal".to_string());
    let mut settings = BTreeMap::new();
    settings.insert(
        "primary".to_string(),
        tokens.contains(&"primary").to_string(),
    );
    Some(DisplayOutput {
        name,
        connected,
        enabled: position.is_some(),
        current: None,
        current_advertised: false,
        modes: Vec::new(),
        x: position.map_or(0, |p| p.0),
        y: position.map_or(0, |p| p.1),
        scale: 1.0,
        transform,
        mirrored: false,
        variable_refresh: None,
        settings,
    })
}

pub(super) fn parse(raw: &str) -> Result<Vec<DisplayOutput>, String> {
    let mut outputs: Vec<DisplayOutput> = Vec::new();
    let mut pending: Option<PendingMode> = None;
    let mut matrix_rows = 0;

    for line in raw.lines() {
        if !line.starts_with([' ', '\t']) {
            pending = None;
            matrix_rows = 0;
            outputs.extend(parse_output_header(line));
            continue;
        }
        let Some(output) = outputs.last_mut() else {
            continue;
        };
        let trimmed = line.trim();

        if let Some(row) = trimmed.strip_prefix("Transform:") {
            output
                .settings
                .insert("transform".to_string(), row.trim().to_string());
            matrix_rows = 2;
        } else if matrix_rows > 0 {
            matrix_rows -= 1;
            if let Some(matrix) = output.settings.get_mut("transform") {
                matrix.push_str(" / ");
                matrix.push_str(trimmed);
            }
        } else if let Some(panning) = trimmed.strip_prefix("Panning:") {
            output
                .settings
                .insert("panning".to_string(), panning.trim().to_string());
        } else if let Some(mode) = parse_mode_header(line) {
            pending = Some(mode);
        } else if let Some(mut mode) = pending.take() {
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            if tokens.first() == Some(&"h:") {
                mode.mode.width = number_after(&tokens, "width").unwrap_or(0);
                mode.h_total = number_after(&tokens, "total").unwrap_or(0);
                pending = Some(mode);
            } else if tokens.first() == Some(&"v:") {
                mode.mode.height = number_after(&tokens, "height").unwrap_or(0);
                let mut lines = f64::from(number_after(&tokens, "total").unwrap_or(0));
                if mode.double_scan {
                    lines *= 2.0;
                }
                if mode.mode.interlaced {
                    lines /= 2.0;
                }
                let rate = mode.clock_hz / (f64::from(mode.h_total) * lines);
                if let Some(refresh_mhz) = hz_to_mhz(rate) {
                    mode.mode.refresh_mhz = refresh_mhz;
                    if mode.current && output.enabled {
                        output.current = Some(mode.mode.clone());
                        output.current_advertised = true;
                    }
                    output.modes.push(mode.mode);
                }
            }
        }
    }
    if outputs.is_empty() {
        return Err("xrandr çıkış listelemedi".to_string());
    }
    Ok(outputs)
}

pub(super) fn switch_command(output: &DisplayOutput, mode: &DisplayMode) -> CommandSpec {
    CommandSpec::new("xrandr", ["--output", &output.name, "--mode", &mode.id])
}
