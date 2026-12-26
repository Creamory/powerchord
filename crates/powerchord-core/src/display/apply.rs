//! Switches one output, reads the result back and undoes anything unexpected.

use std::time::Duration;

use super::report::DisplaySyncStatus;
use super::{
    decide, format_mhz, hyprland, internal_panel, kde, sway, xrandr, CommandRunner, CommandSpec,
    Decision, DisplayBackendKind, DisplayConfig, DisplayMode, DisplayOutput, KeepReason,
};

/// Compositors apply modes asynchronously; allow about two seconds before giving up.
const READ_BACK_ATTEMPTS: u32 = 10;
const READ_BACK_INTERVAL: Duration = Duration::from_millis(200);

/// Result of one attempt to satisfy a requested rate on one output.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyOutcome {
    pub status: DisplaySyncStatus,
    pub reason: Option<String>,
    /// Mode chosen for the request, whether or not it could be applied.
    pub selected: Option<DisplayMode>,
    /// Last state read from the desktop, taken after any change.
    pub outputs: Vec<DisplayOutput>,
    /// Outcome per opted-in external connector.
    pub external: Vec<(String, DisplaySyncStatus, Option<String>)>,
}

type Parser = fn(&str) -> Result<Vec<DisplayOutput>, String>;

/// Reads all outputs. Runs only the tool that belongs to `backend`.
pub fn query_outputs(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
) -> Result<Vec<DisplayOutput>, String> {
    let (command, parse): (_, Parser) = match backend {
        DisplayBackendKind::KdeKscreen => (kde::query_command(), kde::parse),
        DisplayBackendKind::Hyprland => (hyprland::query_command(), hyprland::parse),
        DisplayBackendKind::Sway => (sway::query_command(), sway::parse),
        DisplayBackendKind::X11Xrandr => (xrandr::query_command(), xrandr::parse),
        DisplayBackendKind::Unknown => return Err("desteklenmeyen masaüstü".to_string()),
    };
    let output = runner.run(&command)?;
    if !output.success {
        return Err(failure_text(command.program, &output.stderr, &output.stdout));
    }
    parse(&output.stdout).map_err(|err| format!("{} çıktısı okunamadı: {err}", command.program))
}

fn failure_text(program: &str, stderr: &str, stdout: &str) -> String {
    let detail = [stderr, stdout]
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("ayrıntı yok");
    format!("{program} başarısız: {detail}")
}

/// Builds the command that changes only the mode of `output`. May run read-only queries.
pub fn plan_switch(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    output: &DisplayOutput,
    mode: &DisplayMode,
) -> Result<CommandSpec, String> {
    match backend {
        DisplayBackendKind::KdeKscreen => Ok(kde::switch_command(output, mode)),
        DisplayBackendKind::Hyprland => {
            let option = runner.run(&hyprland::vrr_option_command())?;
            let system_info = runner.run(&hyprland::config_command())?;
            let policy =
                hyprland::vrr_policy(&output.name, &option.stdout, &system_info.stdout)?;
            hyprland::switch_command(output, mode, policy)
        }
        DisplayBackendKind::Sway => Ok(sway::switch_command(output, mode)),
        DisplayBackendKind::X11Xrandr => Ok(xrandr::switch_command(output, mode)),
        DisplayBackendKind::Unknown => Err("desteklenmeyen masaüstü".to_string()),
    }
}

fn run_switch(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    command: &CommandSpec,
) -> Result<(), String> {
    let output = runner.run(command)?;
    if !output.success {
        // swaymsg explains itself in JSON on stdout.
        if backend == DisplayBackendKind::Sway {
            sway::check_reply(&output)?;
        }
        return Err(failure_text(command.program, &output.stderr, &output.stdout));
    }
    match backend {
        DisplayBackendKind::Hyprland => hyprland::check_reply(&output),
        DisplayBackendKind::Sway => sway::check_reply(&output),
        _ => Ok(()),
    }
}

fn find<'a>(outputs: &'a [DisplayOutput], name: &str) -> Option<&'a DisplayOutput> {
    outputs.iter().find(|o| o.name == name)
}

/// Same connectors plugged in as before?
fn same_connections(before: &[DisplayOutput], after: &[DisplayOutput]) -> bool {
    let connected = |outputs: &[DisplayOutput]| {
        let mut names: Vec<String> = outputs
            .iter()
            .filter(|o| o.connected)
            .map(|o| o.name.clone())
            .collect();
        names.sort();
        names
    };
    connected(before) == connected(after)
}

/// Describes the first unwanted difference besides the refresh rate of `name`.
fn side_effect(before: &[DisplayOutput], after: &[DisplayOutput], name: &str) -> Option<String> {
    before.iter().filter(|o| o.connected).find_map(|old| {
        let Some(new) = find(after, &old.name) else {
            return Some(format!("{} kayboldu", old.name));
        };
        old.changed_property(new, old.name == name)
            .map(|what| format!("{}: {what} değişti", old.name))
    })
}

struct ReadBack {
    outputs: Option<Vec<DisplayOutput>>,
    /// `None` when the expected state was reached.
    problem: Option<String>,
}

/// Polls until `name` runs `mode` and nothing else differs from `before`.
fn read_back(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    before: &[DisplayOutput],
    name: &str,
    mode: &DisplayMode,
    attempts: u32,
) -> ReadBack {
    let mut result = ReadBack {
        outputs: None,
        problem: Some("sonuç geri okunamadı".to_string()),
    };
    for attempt in 0..attempts {
        if attempt > 0 {
            runner.pause(READ_BACK_INTERVAL);
        }
        let after = match query_outputs(backend, runner) {
            Ok(after) => after,
            Err(err) => {
                result.problem = Some(format!("sonuç geri okunamadı: {err}"));
                continue;
            }
        };
        let current = find(&after, name).and_then(|o| o.current.as_ref());
        result.problem = if !current.is_some_and(|c| c.same_mode(mode)) {
            Some(match current {
                Some(c) if c.same_timing(mode) => {
                    "aynı hızda başka bir mod etkinleşti".to_string()
                }
                Some(c) => format!("{} Hz etkin kaldı", format_mhz(c.refresh_mhz)),
                None => "ekran etkin değil".to_string(),
            })
        } else {
            side_effect(before, &after, name)
        };
        let unplugged = !same_connections(before, &after);
        result.outputs = Some(after);
        if result.problem.is_none() || unplugged {
            break;
        }
    }
    result
}

fn switch_and_verify(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    before: Vec<DisplayOutput>,
    name: &str,
    mode: DisplayMode,
) -> ApplyOutcome {
    let outcome = |status, reason, outputs| ApplyOutcome {
        status,
        reason,
        selected: Some(mode.clone()),
        outputs,
        external: Vec::new(),
    };
    let Some(old) = find(&before, name).cloned() else {
        return outcome(DisplaySyncStatus::Failed, None, before);
    };
    let command = match plan_switch(backend, runner, &old, &mode) {
        Ok(command) => command,
        Err(reason) => return outcome(DisplaySyncStatus::Kept, Some(reason), before),
    };

    // The tool's own verdict is unreliable in both directions, so the state decides.
    let verdict = run_switch(backend, runner, &command);
    let attempts = if verdict.is_ok() { READ_BACK_ATTEMPTS } else { 2 };
    let result = read_back(backend, runner, &before, name, &mode, attempts);
    let Some(problem) = result.problem else {
        let outputs = result.outputs.unwrap_or_default();
        return outcome(DisplaySyncStatus::Applied, None, outputs);
    };
    let mut reason = match verdict {
        Err(err) => err,
        Ok(()) => problem,
    };
    let Some(after) = result.outputs else {
        return outcome(DisplaySyncStatus::Failed, Some(reason), Vec::new());
    };
    if !same_connections(&before, &after) {
        // A cable moved meanwhile. The caller re-evaluates the new topology.
        let reason = "değişiklik sırasında ekran bağlantıları değişti".to_string();
        return outcome(DisplaySyncStatus::Failed, Some(reason), after);
    }
    if side_effect(&before, &after, "").is_none() {
        // Rejected without any effect: nothing to undo.
        return outcome(DisplaySyncStatus::Failed, Some(reason), after);
    }

    // Undo with the previous mode as it is listed now; ids may have been renumbered.
    let previous = old.current.as_ref().and_then(|previous| {
        let panel = find(&after, name).filter(|o| o.is_active())?;
        let listed = panel.modes.iter().filter(|m| m.same_timing(previous));
        listed
            .min_by_key(|m| (m.id != previous.id, m.refresh_mhz.abs_diff(previous.refresh_mhz)))
            .cloned()
    });
    let Some(previous) = previous else {
        reason.push_str("; önceki mod artık sunulmadığı için geri alınamadı");
        return outcome(DisplaySyncStatus::Failed, Some(reason), after);
    };
    let undo = plan_switch(backend, runner, &old, &previous)
        .and_then(|command| run_switch(backend, runner, &command));
    let attempts = if undo.is_ok() { READ_BACK_ATTEMPTS } else { 2 };
    let restored = read_back(backend, runner, &before, name, &previous, attempts);
    let outputs = restored.outputs.unwrap_or_default();
    match restored.problem {
        None => {
            reason.push_str("; önceki moda dönüldü");
            outcome(DisplaySyncStatus::Reverted, Some(reason), outputs)
        }
        Some(problem) => {
            reason.push_str(&format!("; geri alma tamamlanamadı ({problem})"));
            outcome(DisplaySyncStatus::Failed, Some(reason), outputs)
        }
    }
}

fn apply_to(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    outputs: Vec<DisplayOutput>,
    name: &str,
    target_hz: u16,
    config: &DisplayConfig,
) -> ApplyOutcome {
    let decision = match find(&outputs, name) {
        Some(output) => decide(output, &outputs, target_hz, config),
        None => Decision::Keep(KeepReason::CurrentModeUnknown),
    };
    match decision {
        Decision::Switch(mode) => switch_and_verify(backend, runner, outputs, name, mode),
        Decision::Keep(reason) => kept(reason, find(&outputs, name).cloned(), outputs),
    }
}

fn kept(
    reason: KeepReason,
    output: Option<DisplayOutput>,
    outputs: Vec<DisplayOutput>,
) -> ApplyOutcome {
    let active = reason == KeepReason::AlreadyActive;
    ApplyOutcome {
        status: if active {
            DisplaySyncStatus::AlreadyActive
        } else {
            DisplaySyncStatus::Kept
        },
        reason: (!active).then(|| reason.to_string()),
        selected: output.filter(|_| active).and_then(|o| o.current),
        outputs,
        external: Vec::new(),
    }
}

/// Applies the requested rate to the internal panel, then to opted-in external connectors.
/// `Err` means the desktop could not be queried and nothing was attempted.
pub fn apply_refresh(
    backend: DisplayBackendKind,
    runner: &dyn CommandRunner,
    target_hz: u16,
    config: &DisplayConfig,
) -> Result<ApplyOutcome, String> {
    let outputs = query_outputs(backend, runner)?;
    let mut outcome = match internal_panel(&outputs).map(|panel| panel.name.clone()) {
        Ok(name) => apply_to(backend, runner, outputs, &name, target_hz, config),
        Err(reason) => kept(reason, None, outputs),
    };
    for name in &config.external_connectors {
        let eligible =
            find(&outcome.outputs, name).is_some_and(|o| o.is_active() && !o.is_internal());
        if eligible {
            let outputs = std::mem::take(&mut outcome.outputs);
            let result = apply_to(backend, runner, outputs, name, target_hz, config);
            outcome.outputs = result.outputs;
            outcome
                .external
                .push((name.clone(), result.status, result.reason));
        }
    }
    Ok(outcome)
}
