//! Durable storage for [`PowerChordConfig`]: tolerant loading, backups and atomic saves.
//!
//! Loading never fails and never discards more than it has to. A syntax error yields defaults,
//! a single bad value yields the default for that value only. Whenever the file on disk holds
//! something this version could not represent, the original is preserved as `<name>.bak-N`
//! before the first save replaces it. If it cannot be preserved, saving is refused.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{fchown, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;
use toml::{Table, Value};

use crate::backend::CoreError;
use crate::chord::{ChordId, ChordProfile};
use crate::config::{KeyboardConfig, PowerChordConfig};
use crate::fan::FanCurve;
use crate::telemetry::TelemetrySnapshot;

const MAX_SYMLINKS: usize = 16;
const MAX_BACKUPS: u32 = 999;
const MAX_LISTED_FIELDS: usize = 5;

/// In-process state that travels with a config but is never written to disk or sent over IPC.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigRuntime {
    /// The user's own choice while a hold or automation overrides `active_chord`.
    chosen: Option<ChordId>,
    held: bool,
    load_warnings: Vec<String>,
    load_notes: Vec<String>,
    save_warning: Option<String>,
    backup_pending: bool,
}

impl PowerChordConfig {
    /// Loads the config from disk, or returns defaults when there is no file.
    ///
    /// Unreadable or invalid content never fails the call; see [`Self::storage_warnings`].
    pub fn load_from_path(path: &Path) -> Result<Self, CoreError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Ok(Self::unusable(path, &err.to_string())),
        };
        let parsed = std::str::from_utf8(&bytes)
            .map_err(|err| err.to_string())
            .and_then(|raw| toml::from_str::<Table>(raw).map_err(|err| err.message().to_string()));
        Ok(match parsed {
            Ok(user) => Self::from_user_table(&user),
            Err(reason) => Self::unusable(path, &reason),
        })
    }

    fn unusable(path: &Path, reason: &str) -> Self {
        let mut cfg = Self::default();
        cfg.runtime.backup_pending = true;
        cfg.runtime.load_warnings.push(format!(
            "Yapılandırma okunamadı, varsayılan ayarlar kullanılıyor ({}): {reason}",
            path.display()
        ));
        cfg
    }

    /// Lays the file over the defaults so that missing fields, from any older version, are filled.
    fn from_user_table(user: &Table) -> Self {
        let defaults = Table::try_from(Self::default()).expect("default config serializes");
        let mut leaves = Vec::new();
        collect_leaves(user, &mut Vec::new(), &mut leaves);

        let mut merged = defaults.clone();
        for (path, value) in &leaves {
            set_path(&mut merged, path, value);
        }
        let mut rejected = Vec::new();
        let mut cfg = Self::deserialize(Value::Table(merged)).unwrap_or_else(|_| {
            // Something does not fit. Keep every value that is individually acceptable.
            let mut accepted = defaults;
            for (path, value) in &leaves {
                let mut candidate = accepted.clone();
                set_path(&mut candidate, path, value);
                if Self::deserialize(Value::Table(candidate.clone())).is_ok() {
                    accepted = candidate;
                } else {
                    rejected.push(path.join("."));
                }
            }
            Self::deserialize(Value::Table(accepted)).expect("only accepted values were merged")
        });

        let known = Table::try_from(&cfg).expect("config serializes");
        let mut unknown = Vec::new();
        for (key, value) in user {
            collect_unknown(key, value, known.get(key), &mut unknown);
        }
        unknown.retain(|path| !rejected.contains(path));
        rejected.extend(cfg.repair());

        if !rejected.is_empty() {
            cfg.runtime.backup_pending = true;
            cfg.runtime.load_warnings.push(format!(
                "Yapılandırmadaki geçersiz değerler varsayılanla değiştirildi: {}",
                summarize(&rejected)
            ));
        }
        if !unknown.is_empty() {
            // Written by another version. Saving would drop these, so keep a copy first.
            cfg.runtime.backup_pending = true;
            cfg.runtime.load_notes.push(format!(
                "Yapılandırmada bu sürümün tanımadığı alanlar var: {}",
                summarize(&unknown)
            ));
        }
        cfg
    }

    /// Replaces values that parse but are unsafe or meaningless. Returns the affected fields.
    fn repair(&mut self) -> Vec<String> {
        let mut repaired = Vec::new();
        for (id, profile) in &mut self.profiles {
            let default = ChordProfile::default_for(*id);
            if profile.id != *id {
                profile.id = *id;
                repaired.push(format!("profiles.{id}.id"));
            }
            for (name, curve, fallback) in [
                ("cpu_fan_curve", &mut profile.cpu_fan_curve, default.cpu_fan_curve),
                ("gpu_fan_curve", &mut profile.gpu_fan_curve, default.gpu_fan_curve),
            ] {
                if FanCurve::validate(curve).is_err() {
                    *curve = fallback;
                    repaired.push(format!("profiles.{id}.{name}"));
                }
            }
            if profile.brightness_pct.is_some_and(|pct| pct > 100) {
                profile.brightness_pct = default.brightness_pct;
                repaired.push(format!("profiles.{id}.brightness_pct"));
            }
        }
        let default = KeyboardConfig::default();
        for (index, zone) in self.keyboard.zones.iter_mut().enumerate() {
            if !is_rgb_hex(zone) {
                zone.clone_from(&default.zones[index]);
                repaired.push(format!("keyboard.zones[{index}]"));
            }
        }
        if self.keyboard.brightness > 100 {
            self.keyboard.brightness = default.brightness;
            repaired.push("keyboard.brightness".to_string());
        }
        repaired
    }

    /// Atomically and durably replaces the config file.
    pub fn save_to_path(&self, path: &Path) -> Result<(), CoreError> {
        self.store(path).map(|_| ())
    }

    /// Saves and remembers the outcome, so a failure reaches the snapshot instead of being lost.
    pub fn persist(&mut self, path: &Path) {
        match self.store(path) {
            Ok(backup) => {
                self.runtime.save_warning = None;
                self.runtime.backup_pending = false;
                if let Some(backup) = backup {
                    self.runtime.load_warnings.push(format!(
                        "Önceki yapılandırma dosyası korundu: {}",
                        backup.display()
                    ));
                }
            }
            Err(err) => {
                self.runtime.save_warning = Some(format!(
                    "Ayarlar diske kaydedilemedi, yeniden başlatınca kaybolabilir ({}): {err}",
                    path.display()
                ));
            }
        }
    }

    /// Returns the backup created for this save, if one was needed.
    fn store(&self, path: &Path) -> Result<Option<PathBuf>, CoreError> {
        let target = resolve_symlinks(path)?;
        let parent = parent_dir(&target);
        fs::create_dir_all(parent)?;
        let serialized = match self.runtime.chosen {
            Some(chosen) => {
                let mut on_disk = self.clone();
                on_disk.active_chord = chosen;
                // Follows the active profile, so the override must not leak into it.
                on_disk.lcd_overdrive = self.profile(chosen).lcd_overdrive;
                toml::to_string_pretty(&on_disk)?
            }
            None => toml::to_string_pretty(self)?,
        };
        let backup = if self.runtime.backup_pending {
            back_up(&target)?
        } else {
            None
        };
        replace_file(&target, serialized.as_bytes())?;
        Ok(backup)
    }

    /// The chord the user chose. This is what `active_chord` means in the file; in memory it
    /// differs from the active one while a hold or automation is in force.
    pub fn chosen_chord(&self) -> ChordId {
        self.runtime.chosen.unwrap_or(self.active_chord)
    }

    /// Makes `chord` the user's choice and the active one. Ends every override.
    pub fn choose_chord(&mut self, chord: ChordId) {
        self.active_chord = chord;
        self.runtime.chosen = None;
        self.runtime.held = false;
    }

    /// Activates `chord` without touching the user's choice.
    pub fn override_chord(&mut self, chord: ChordId) {
        let chosen = self.chosen_chord();
        self.active_chord = chord;
        self.runtime.chosen = (chord != chosen).then_some(chosen);
    }

    /// Starts, changes or (with `None`) ends a temporary hold. Returns the chord to activate, for
    /// the end that is the user's choice, or `None` when there is nothing to do.
    pub fn apply_hold(&mut self, chord: Option<ChordId>) -> Option<ChordId> {
        let was_held = std::mem::replace(&mut self.runtime.held, chord.is_some());
        chord.or_else(|| was_held.then(|| self.chosen_chord()))
    }

    pub fn is_held(&self) -> bool {
        self.runtime.held
    }

    /// Problems the user should see. Included in every snapshot's telemetry warnings.
    pub fn storage_warnings(&self) -> Vec<String> {
        let runtime = &self.runtime;
        runtime.load_warnings.iter().chain(&runtime.save_warning).cloned().collect()
    }

    /// Details that only belong in the log.
    pub fn storage_notes(&self) -> &[String] {
        &self.runtime.load_notes
    }

    /// Adds storage problems to the telemetry of a snapshot.
    pub fn annotate(&self, mut telemetry: TelemetrySnapshot) -> TelemetrySnapshot {
        telemetry.warnings.extend(self.storage_warnings());
        telemetry
    }
}

/// `rrggbb` with an optional leading `#`.
pub fn is_rgb_hex(value: &str) -> bool {
    let hex = value.strip_prefix('#').unwrap_or(value);
    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn summarize(fields: &[String]) -> String {
    let mut text = fields[..fields.len().min(MAX_LISTED_FIELDS)].join(", ");
    if fields.len() > MAX_LISTED_FIELDS {
        text.push_str(&format!(" (+{})", fields.len() - MAX_LISTED_FIELDS));
    }
    text
}

fn collect_leaves(table: &Table, prefix: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    for (key, value) in table {
        prefix.push(key.clone());
        match value {
            Value::Table(inner) => collect_leaves(inner, prefix, out),
            leaf => out.push((prefix.clone(), leaf.clone())),
        }
        prefix.pop();
    }
}

fn set_path(table: &mut Table, path: &[String], value: &Value) {
    let (last, parents) = path.split_last().expect("leaf paths are never empty");
    let mut current = table;
    for key in parents {
        let slot = current
            .entry(key.clone())
            .or_insert_with(|| Value::Table(Table::new()));
        if !slot.is_table() {
            *slot = Value::Table(Table::new());
        }
        current = slot.as_table_mut().expect("slot was just made a table");
    }
    current.insert(last.clone(), value.clone());
}

/// Lists what is in the file but would be missing after a save, at any depth.
fn collect_unknown(path: &str, user: &Value, known: Option<&Value>, out: &mut Vec<String>) {
    match (user, known) {
        (_, None) => out.push(path.to_string()),
        (Value::Table(user), Some(Value::Table(known))) => {
            for (key, value) in user {
                collect_unknown(&format!("{path}.{key}"), value, known.get(key), out);
            }
        }
        (Value::Array(user), Some(Value::Array(known))) => {
            for (index, value) in user.iter().enumerate() {
                collect_unknown(&format!("{path}[{index}]"), value, known.get(index), out);
            }
        }
        _ => {}
    }
}

fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn file_name(path: &Path) -> io::Result<&str> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid config file name"))
}

/// Follows symlinks so that a linked (dotfiles) config stays linked and its target is updated.
///
/// Root refuses links owned by anyone else, which could redirect a privileged write.
fn resolve_symlinks(path: &Path) -> io::Result<PathBuf> {
    let privileged = unsafe { libc::geteuid() } == 0;
    let mut current = path.to_path_buf();
    for _ in 0..MAX_SYMLINKS {
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if privileged && meta.uid() != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "config symlink is not owned by root",
                    ));
                }
                current = parent_dir(&current).join(fs::read_link(&current)?);
            }
            Ok(meta) if !meta.is_file() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "config path is not a regular file",
                ));
            }
            Ok(_) => return Ok(current),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(current),
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other("too many levels of symbolic links"))
}

/// Preserves the current file under the first free `.bak-N` name. Existing backups are kept.
fn back_up(target: &Path) -> io::Result<Option<PathBuf>> {
    let name = file_name(target)?;
    for index in 1..=MAX_BACKUPS {
        let backup = target.with_file_name(format!("{name}.bak-{index}"));
        // A hard link never overwrites, keeps mode and owner, and works for unreadable content.
        let result = fs::hard_link(target, &backup).or_else(|err| match err.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound => Err(err),
            _ => copy_new(target, &backup),
        });
        match result {
            Ok(()) => return Ok(Some(backup)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::other("too many config backups"))
}

fn copy_new(source: &Path, destination: &Path) -> io::Result<()> {
    let content = fs::read(source)?;
    let mode = fs::metadata(source)?.permissions().mode() & 0o777;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(destination)?;
    file.write_all(&content).and_then(|()| file.sync_all()).inspect_err(|_| {
        let _ = fs::remove_file(destination);
    })
}

fn replace_file(target: &Path, content: &[u8]) -> io::Result<()> {
    let existing = fs::metadata(target).ok();
    let (tmp_path, mut tmp) = create_temp(target)?;
    let written = (|| {
        tmp.write_all(content)?;
        if let Some(meta) = &existing {
            // Only root can give files away; an unprivileged owner already matches.
            let _ = fchown(&tmp, Some(meta.uid()), Some(meta.gid()));
        }
        let mode = existing.as_ref().map_or(0o644, |meta| meta.mode() & 0o777);
        tmp.set_permissions(fs::Permissions::from_mode(mode))?;
        tmp.sync_all()?;
        fs::rename(&tmp_path, target)
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    match File::open(parent_dir(target)).and_then(|dir| dir.sync_all()) {
        // Some filesystems cannot sync a directory. The rename itself already succeeded.
        Err(err) if err.kind() != io::ErrorKind::InvalidInput => Err(err),
        _ => Ok(()),
    }
}

fn create_temp(target: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = file_name(target)?;
    loop {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = target.with_file_name(format!(".{name}.tmp.{}.{unique}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(file) => return Ok((path, file)),
            // Left behind by a crash of an earlier process with the same PID.
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::HardwareBackend;
    use crate::chord::CpuEpp;
    use crate::config::ThemeId;
    use crate::mock::MockNitro16Backend;
    use std::os::unix::fs::symlink;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "powerchord-store-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn config(&self, content: &str) -> PathBuf {
            let path = self.0.join("config.toml");
            fs::write(&path, content).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn corrupt_file_survives_the_next_save_and_is_reported() {
        let dir = TempDir::new("corrupt");
        let path = dir.config("active_chord = \"max\"\nthis is not toml");
        let mut backend = MockNitro16Backend::new(Some(path.clone()));
        let warnings = backend.snapshot().telemetry.warnings;
        assert!(warnings.iter().any(|w| w.contains("okunamadı")), "{warnings:?}");

        backend.set_chord(ChordId::Low).unwrap();
        backend.set_chord(ChordId::Medium).unwrap();

        assert_eq!(dir.names(), ["config.toml", "config.toml.bak-1"]);
        let kept = fs::read_to_string(dir.0.join("config.toml.bak-1")).unwrap();
        assert_eq!(kept, "active_chord = \"max\"\nthis is not toml");
        let reloaded = PowerChordConfig::load_from_path(&path).unwrap();
        assert_eq!(reloaded.active_chord, ChordId::Medium);
        assert!(reloaded.storage_warnings().is_empty());
    }

    #[test]
    fn a_hold_is_never_saved_as_the_users_choice() {
        let dir = TempDir::new("hold");
        let path = dir.0.join("config.toml");
        let saved = || PowerChordConfig::load_from_path(&path).unwrap().active_chord;
        let mut backend = MockNitro16Backend::new(Some(path.clone()));
        backend.set_chord(ChordId::MaxLlm).unwrap();

        backend.set_chord_hold(Some(ChordId::Low)).unwrap();
        backend.set_boot_sound(true).unwrap();
        assert_eq!(backend.snapshot().active_chord, ChordId::Low);
        assert_eq!(saved(), ChordId::MaxLlm);

        backend.set_chord_hold(Some(ChordId::Max)).unwrap();
        backend.set_chord_hold(None).unwrap();
        assert!(!backend.chord_hold_active());
        assert_eq!(backend.snapshot().active_chord, ChordId::MaxLlm);

        backend.set_chord_hold(Some(ChordId::Low)).unwrap();
        backend.set_chord(ChordId::Max).unwrap();
        assert!(!backend.chord_hold_active());
        backend.set_chord_hold(None).unwrap();
        assert_eq!(backend.snapshot().active_chord, ChordId::Max);
        assert_eq!(saved(), ChordId::Max);
    }

    #[test]
    fn backups_are_never_overwritten() {
        let dir = TempDir::new("numbered");
        let path = dir.config("[[[");
        fs::write(dir.0.join("config.toml.bak-1"), "older").unwrap();
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        cfg.persist(&path);
        assert_eq!(fs::read_to_string(dir.0.join("config.toml.bak-1")).unwrap(), "older");
        assert_eq!(fs::read_to_string(dir.0.join("config.toml.bak-2")).unwrap(), "[[[");
    }

    #[test]
    fn non_utf8_content_is_preserved() {
        let dir = TempDir::new("binary");
        let path = dir.config("");
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        cfg.persist(&path);
        assert_eq!(fs::read(dir.0.join("config.toml.bak-1")).unwrap(), [0xff, 0xfe, 0x00]);
    }

    /// Written by the first release's daemon after `mode max` and `fan custom`.
    #[test]
    fn file_from_the_first_release_only_gains_new_settings() {
        let original = include_str!("../testdata/config-first-release.toml");
        let dir = TempDir::new("first-release");
        let path = dir.config(original);
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        assert_eq!(cfg.active_chord, ChordId::Max);
        assert!(cfg.storage_warnings().is_empty() && cfg.storage_notes().is_empty());
        cfg.persist(&path);
        let without_additions = fs::read_to_string(&path)
            .unwrap()
            .replace("[display]\nallow_nearest_rate = false\nexternal_connectors = []\n\n", "")
            .replace("dgpu_tgp_user_set = false\n", "");
        assert_eq!(without_additions, original);
        assert_eq!(dir.names(), ["config.toml"]);
    }

    #[test]
    fn old_file_with_missing_fields_keeps_what_it_has() {
        let dir = TempDir::new("old");
        let path = dir.config(
            "active_chord = \"max\"\n[automation]\nauto_max_on_gaming = false\n\
             [profiles.low]\ncpu_boost = true\n",
        );
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        assert_eq!(cfg.active_chord, ChordId::Max);
        assert!(!cfg.automation.auto_max_on_gaming);
        assert!(cfg.automation.auto_low_on_battery);
        let low = cfg.profile(ChordId::Low);
        assert!(low.cpu_boost);
        assert_eq!(low.cpu_epp, CpuEpp::Power, "missing fields come from the same chord");
        assert_eq!(cfg.profiles.len(), 4);
        assert!(cfg.storage_warnings().is_empty());
        cfg.persist(&path);
        assert_eq!(dir.names(), ["config.toml"], "nothing was lost, so no backup is needed");
    }

    #[test]
    fn newer_file_keeps_known_values_and_backs_up_the_rest() {
        let dir = TempDir::new("new");
        let path = dir.config(
            "active_chord = \"low\"\ntheme = \"theme-from-2030\"\nfuture = 1\n\
             [profiles.turbo]\nid = \"turbo\"\n[keyboard]\nbrightness = 10\n",
        );
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        assert_eq!(cfg.active_chord, ChordId::Low);
        assert_eq!(cfg.keyboard.brightness, 10);
        assert_eq!(cfg.theme, ThemeId::default());
        assert!(cfg.storage_warnings()[0].contains("theme"));
        assert!(cfg.storage_warnings()[0].contains("profiles.turbo.id"));
        assert!(cfg.storage_notes()[0].contains("future"));
        cfg.persist(&path);
        assert!(fs::read_to_string(dir.0.join("config.toml.bak-1")).unwrap().contains("2030"));
    }

    #[test]
    fn unknown_data_at_any_depth_is_backed_up() {
        for (content, expected) in [
            (
                "[profiles.max.cpu_fan_curve]\npoints = [{ temp_c = 40, speed_pct = 30 }, \
                 { temp_c = 90, speed_pct = 100, ramp = \"slow\" }]\n",
                "profiles.max.cpu_fan_curve.points[1].ramp",
            ),
            ("[future_section]\n", "future_section"),
            ("[keyboard]\neffect_speed = 3\n", "keyboard.effect_speed"),
        ] {
            let dir = TempDir::new("nested");
            let path = dir.config(content);
            let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
            assert!(cfg.storage_warnings().is_empty());
            assert!(cfg.storage_notes().iter().any(|note| note.contains(expected)), "{expected}");
            cfg.persist(&path);
            let backup = fs::read_to_string(dir.0.join("config.toml.bak-1")).unwrap();
            assert_eq!(backup, content);
        }
    }

    #[test]
    fn unsafe_values_fall_back_per_field() {
        let dir = TempDir::new("unsafe");
        let path = dir.config(
            "[keyboard]\nzones = [\"#112233\", \"red\", \"445566\", \"#12\"]\nbrightness = 200\n\
             [profiles.max.cpu_fan_curve]\npoints = []\n\
             [profiles.max.gpu_fan_curve]\n\
             points = [{ temp_c = 40, speed_pct = 90 }, { temp_c = 90, speed_pct = 5 }]\n",
        );
        let cfg = PowerChordConfig::load_from_path(&path).unwrap();
        let max = cfg.profile(ChordId::Max);
        assert_eq!(max.cpu_fan_curve, FanCurve::default_cpu());
        assert_eq!(max.gpu_fan_curve, FanCurve::default_gpu());
        let default = KeyboardConfig::default();
        assert_eq!(cfg.keyboard.zones[0], "#112233");
        assert_eq!(cfg.keyboard.zones[1], default.zones[1]);
        assert_eq!(cfg.keyboard.zones[2], "445566");
        assert_eq!(cfg.keyboard.brightness, default.brightness);
        assert_eq!(cfg.storage_warnings().len(), 1);
    }

    #[test]
    fn save_keeps_mode_and_symlink_and_leaves_no_temp_file() {
        let dir = TempDir::new("symlink");
        let real_dir = dir.0.join("dotfiles");
        fs::create_dir(&real_dir).unwrap();
        let real = real_dir.join("powerchord.toml");
        fs::write(&real, "").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.0.join("config.toml");
        symlink("dotfiles/powerchord.toml", &link).unwrap();

        let mut cfg = PowerChordConfig::load_from_path(&link).unwrap();
        cfg.active_chord = ChordId::Max;
        cfg.persist(&link);

        assert!(cfg.storage_warnings().is_empty(), "{:?}", cfg.storage_warnings());
        assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(fs::metadata(&real).unwrap().mode() & 0o777, 0o600);
        assert_eq!(PowerChordConfig::load_from_path(&real).unwrap().active_chord, ChordId::Max);
        assert_eq!(fs::read_dir(&real_dir).unwrap().count(), 1);
    }

    #[test]
    fn symlink_loops_and_directories_are_errors() {
        let dir = TempDir::new("loop");
        let link = dir.0.join("config.toml");
        symlink("config.toml", &link).unwrap();
        assert!(PowerChordConfig::default().save_to_path(&link).is_err());
        assert!(PowerChordConfig::default().save_to_path(&dir.0).is_err());
    }

    #[test]
    fn save_failure_is_visible_and_clears_after_recovery() {
        let dir = TempDir::new("denied");
        let blocker = dir.0.join("sub");
        fs::write(&blocker, "a file where the directory should be").unwrap();
        let mut backend = MockNitro16Backend::new(Some(blocker.join("config.toml")));
        backend.set_chord(ChordId::Low).unwrap();
        let failed = |b: &MockNitro16Backend| {
            b.snapshot().telemetry.warnings.iter().any(|w| w.contains("kaydedilemedi"))
        };
        assert!(failed(&backend));

        fs::remove_file(&blocker).unwrap();
        backend.set_chord(ChordId::Max).unwrap();
        assert!(!failed(&backend));
    }

    #[test]
    fn refuses_to_save_when_the_original_cannot_be_preserved() {
        let dir = TempDir::new("nobackup");
        let path = dir.config("[[[");
        for index in 1..=MAX_BACKUPS {
            fs::write(dir.0.join(format!("config.toml.bak-{index}")), "").unwrap();
        }
        let mut cfg = PowerChordConfig::load_from_path(&path).unwrap();
        cfg.persist(&path);
        assert_eq!(fs::read_to_string(&path).unwrap(), "[[[");
        assert_eq!(cfg.storage_warnings().len(), 2);
    }
}
