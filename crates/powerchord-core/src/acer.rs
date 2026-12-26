use std::fs;
use std::path::{Path, PathBuf};

use crate::backend::CoreError;
use crate::chord::FanMode;
use crate::config::{KeyboardConfig, PowerChordConfig, RgbEffect, UsbOffCharging};
use crate::device::DeviceCapabilities;

/// Pluggable vendor-specific extension layered on top of `LinuxStandardBackend`.
///
/// Allows vendor plugins (Acer Nitro/Predator, ASUS, Lenovo, MSI) to expose
/// fan curves, battery limits, keyboard RGB, and firmware toggles uniformly.
pub trait VendorExtension: Send {
    fn name(&self) -> &'static str;
    fn augment_capabilities(&self, caps: &mut DeviceCapabilities);
    fn sync_initial_config(&self, config: &mut PowerChordConfig);

    fn set_battery_charge_limit_80(
        &mut self,
        enabled: bool,
        read_only: bool,
    ) -> Result<(), CoreError>;

    // Battery-only implementations leave cooling and other controls to firmware.
    fn set_fan_mode(&mut self, _: FanMode, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn apply_custom_fan_speeds(&mut self, _: u8, _: u8, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn set_usb_off_charging(&mut self, _: UsbOffCharging, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn set_lcd_overdrive(&mut self, _: bool, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn set_boot_sound(&mut self, _: bool, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn set_keyboard(&mut self, _: &KeyboardConfig, _: bool) -> Result<(), CoreError> {
        Ok(())
    }
    fn restore_safe_defaults(&mut self, _: bool) {}
}

/// Prefer explicit percentage thresholds over firmware-defined conservation mode.
pub struct GenericLaptopExtension {
    paths: Vec<PathBuf>,
    on: &'static str,
    off: &'static str,
}

impl GenericLaptopExtension {
    pub fn probe(root: &Path) -> Option<Self> {
        for (dir, prefix, attr, on, off) in [
            ("class/power_supply", "BAT", "charge_control_end_threshold", "80", "100"),
            ("bus/platform/drivers/ideapad_acpi", "", "conservation_mode", "1", "0"),
        ] {
            let Ok(entries) = fs::read_dir(root.join(dir)) else {
                continue;
            };
            let paths: Vec<_> = entries.flatten()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
                .map(|entry| entry.path().join(attr))
                .filter(|path| path.is_file())
                .collect();
            if !paths.is_empty() {
                return Some(Self { paths, on, off });
            }
        }
        None
    }
}

impl VendorExtension for GenericLaptopExtension {
    fn name(&self) -> &'static str {
        "GenericLaptopExtension"
    }

    fn augment_capabilities(&self, caps: &mut DeviceCapabilities) {
        caps.has_battery_charge_limit = true;
    }

    fn sync_initial_config(&self, config: &mut PowerChordConfig) {
        config.battery_charge_limit_80 = self.paths.iter()
            .all(|path| read_trimmed(path).as_deref() == Some(self.on));
    }

    fn set_battery_charge_limit_80(
        &mut self,
        enabled: bool,
        read_only: bool,
    ) -> Result<(), CoreError> {
        if !read_only {
            for path in &self.paths {
                fs::write(path, if enabled { self.on } else { self.off })?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
enum BatteryLimitPath {
    /// `powerchord_acer_wmi` / `linuwu_sense` `nitro_sense/battery_limiter` (`"1"` / `"0"`).
    SenseLimiter(PathBuf),
    /// Mainline `acer-wmi-battery` `health_mode` (`"1"` / `"0"`).
    HealthMode(PathBuf),
    /// Standard power_supply `charge_behaviour` (`"inhibit-charge"` / `"auto"`).
    ChargeBehaviour(PathBuf),
}

/// Acer Nitro / Predator WMI vendor extension speaking the `powerchord_acer_wmi` sysfs protocol.
pub struct AcerNitroExtension {
    sense_dir: Option<PathBuf>,
    rgb_dir: Option<PathBuf>,
    battery_limit_path: Option<BatteryLimitPath>,
    /// Last `(cpu_pct, gpu_pct)` written to `fan_speed` to deduplicate redundant WMI/EC calls.
    last_fan_pair: Option<(u8, u8)>,
    custom_fan_active: bool,
}

impl AcerNitroExtension {
    /// Probes `<sysfs_root>` for `nitro_sense`, `predator_sense`, `four_zoned_kb`,
    /// or mainline Acer battery charge limit fallbacks.
    pub fn probe(sysfs_root: &Path) -> Option<Self> {
        let acer_platform = sysfs_root.join("devices/platform/acer-wmi");
        let nitro = acer_platform.join("nitro_sense");
        let predator = acer_platform.join("predator_sense");

        let sense_dir = if nitro.is_dir() {
            Some(nitro)
        } else if predator.is_dir() {
            Some(predator)
        } else {
            None
        };

        let rgb_candidate = acer_platform.join("four_zoned_kb");
        let rgb_dir = rgb_candidate.is_dir().then_some(rgb_candidate);

        let battery_limit_path = sense_dir
            .as_ref()
            .map(|d| d.join("battery_limiter"))
            .filter(|p| p.exists())
            .map(BatteryLimitPath::SenseLimiter)
            .or_else(|| find_acer_wmi_battery_health_mode(sysfs_root))
            .or_else(|| {
                if acer_platform.is_dir() {
                    find_charge_behaviour_path(sysfs_root)
                } else {
                    None
                }
            });

        if sense_dir.is_none() && rgb_dir.is_none() && battery_limit_path.is_none() {
            return None;
        }

        Some(Self {
            sense_dir,
            rgb_dir,
            battery_limit_path,
            last_fan_pair: None,
            custom_fan_active: false,
        })
    }

    fn sense_file(&self, name: &str) -> Option<PathBuf> {
        let path = self.sense_dir.as_ref()?.join(name);
        path.exists().then_some(path)
    }

    fn rgb_file(&self, name: &str) -> Option<PathBuf> {
        let path = self.rgb_dir.as_ref()?.join(name);
        path.exists().then_some(path)
    }

    fn write_sysfs(path: &Path, value: &str, read_only: bool) -> Result<(), CoreError> {
        if read_only {
            return Err(CoreError::InvalidParameter(
                "Salt-okunur mod aktif: Acer WMI sysfs yazımı engellendi".to_string(),
            ));
        }
        fs::write(path, value)?;
        Ok(())
    }

    fn write_fan_pair(&mut self, cpu_pct: u8, gpu_pct: u8, read_only: bool) -> Result<(), CoreError> {
        if self.last_fan_pair == Some((cpu_pct, gpu_pct)) {
            return Ok(());
        }
        let Some(path) = self.sense_file("fan_speed") else {
            return Ok(());
        };
        if read_only {
            self.last_fan_pair = Some((cpu_pct, gpu_pct));
            return Ok(());
        }
        let payload = format!("{cpu_pct},{gpu_pct}");
        Self::write_sysfs(&path, &payload, false)?;
        self.last_fan_pair = Some((cpu_pct, gpu_pct));
        Ok(())
    }
}

impl VendorExtension for AcerNitroExtension {
    fn name(&self) -> &'static str {
        "AcerNitroExtension"
    }

    fn augment_capabilities(&self, caps: &mut DeviceCapabilities) {
        if let Some(ref dir) = self.sense_dir {
            if dir.join("fan_speed").exists() {
                caps.has_independent_fans = true;
                caps.has_custom_fan_curve = true;
            }
            if dir.join("usb_charging").exists() {
                caps.has_usb_off_charging = true;
            }
            if dir.join("lcd_override").exists() {
                caps.has_lcd_overdrive = true;
            }
            if dir.join("boot_animation_sound").exists() {
                caps.has_boot_sound = true;
            }
        }
        if self.battery_limit_path.is_some() {
            caps.has_battery_charge_limit = true;
        }
        if self.rgb_dir.is_some() {
            caps.has_four_zone_rgb = true;
        }
    }

    fn sync_initial_config(&self, config: &mut PowerChordConfig) {
        if let Some(ref limit_path) = self.battery_limit_path {
            match limit_path {
                BatteryLimitPath::SenseLimiter(p) | BatteryLimitPath::HealthMode(p) => {
                    if let Some(val) = read_trimmed(p) {
                        config.battery_charge_limit_80 = val == "1";
                    }
                }
                BatteryLimitPath::ChargeBehaviour(p) => {
                    if let Some(val) = read_trimmed(p) {
                        config.battery_charge_limit_80 = val.contains("[inhibit-charge]");
                    }
                }
            }
        }

        if let Some(p) = self.sense_file("usb_charging") {
            if let Some(val) = read_trimmed(&p) {
                config.usb_off_charging = match val.as_str() {
                    "10" => UsbOffCharging::Limit10,
                    "20" => UsbOffCharging::Limit20,
                    "30" => UsbOffCharging::Limit30,
                    _ => UsbOffCharging::Off,
                };
            }
        }

        if let Some(p) = self.sense_file("lcd_override") {
            if let Some(val) = read_trimmed(&p) {
                config.lcd_overdrive = val == "1";
            }
        }

        if let Some(p) = self.sense_file("boot_animation_sound") {
            if let Some(val) = read_trimmed(&p) {
                config.boot_sound = val == "1";
            }
        }

        if let Some(p) = self.sense_file("backlight_timeout") {
            if let Some(val) = read_trimmed(&p) {
                config.keyboard.timeout_30s = val == "1";
            }
        }
    }

    fn set_fan_mode(&mut self, mode: FanMode, read_only: bool) -> Result<(), CoreError> {
        match mode {
            FanMode::Auto => {
                self.custom_fan_active = false;
                self.write_fan_pair(0, 0, read_only)
            }
            FanMode::Max => {
                self.custom_fan_active = true;
                self.write_fan_pair(100, 100, read_only)
            }
            FanMode::Custom => {
                self.custom_fan_active = true;
                // Next `tick()` will compute and apply curve-based speeds.
                self.last_fan_pair = None;
                Ok(())
            }
        }
    }

    fn apply_custom_fan_speeds(
        &mut self,
        cpu_pct: u8,
        gpu_pct: u8,
        read_only: bool,
    ) -> Result<(), CoreError> {
        // Clamp active custom curve output to 1..=100 because `0` means "Auto" in the kernel driver.
        let safe_cpu = cpu_pct.clamp(1, 100);
        let safe_gpu = gpu_pct.clamp(1, 100);
        self.custom_fan_active = true;
        self.write_fan_pair(safe_cpu, safe_gpu, read_only)
    }

    fn set_battery_charge_limit_80(
        &mut self,
        enabled: bool,
        read_only: bool,
    ) -> Result<(), CoreError> {
        let Some(ref target) = self.battery_limit_path else {
            return Ok(());
        };
        if read_only {
            return Ok(());
        }
        match target {
            BatteryLimitPath::SenseLimiter(p) | BatteryLimitPath::HealthMode(p) => {
                Self::write_sysfs(p, if enabled { "1" } else { "0" }, false)
            }
            BatteryLimitPath::ChargeBehaviour(p) => {
                Self::write_sysfs(p, if enabled { "inhibit-charge" } else { "auto" }, false)
            }
        }
    }

    fn set_usb_off_charging(
        &mut self,
        mode: UsbOffCharging,
        read_only: bool,
    ) -> Result<(), CoreError> {
        let Some(path) = self.sense_file("usb_charging") else {
            return Ok(());
        };
        if read_only {
            return Ok(());
        }
        let val = match mode {
            UsbOffCharging::Off => "0",
            UsbOffCharging::Limit10 => "10",
            UsbOffCharging::Limit20 => "20",
            UsbOffCharging::Limit30 => "30",
        };
        Self::write_sysfs(&path, val, false)
    }

    fn set_lcd_overdrive(&mut self, enabled: bool, read_only: bool) -> Result<(), CoreError> {
        let Some(path) = self.sense_file("lcd_override") else {
            return Ok(());
        };
        if read_only {
            return Ok(());
        }
        Self::write_sysfs(&path, if enabled { "1" } else { "0" }, false)
    }

    fn set_boot_sound(&mut self, enabled: bool, read_only: bool) -> Result<(), CoreError> {
        let Some(path) = self.sense_file("boot_animation_sound") else {
            return Ok(());
        };
        if read_only {
            return Ok(());
        }
        Self::write_sysfs(&path, if enabled { "1" } else { "0" }, false)
    }

    fn set_keyboard(
        &mut self,
        keyboard: &KeyboardConfig,
        read_only: bool,
    ) -> Result<(), CoreError> {
        if read_only {
            return Ok(());
        }

        if let Some(timeout_path) = self.sense_file("backlight_timeout") {
            let _ = Self::write_sysfs(
                &timeout_path,
                if keyboard.timeout_30s { "1" } else { "0" },
                false,
            );
        }

        let brightness = keyboard.brightness.min(100);
        match keyboard.effect {
            RgbEffect::Static => {
                if let Some(path) = self.rgb_file("per_zone_mode") {
                    let z1 = normalize_hex6(&keyboard.zones[0]);
                    let z2 = normalize_hex6(&keyboard.zones[1]);
                    let z3 = normalize_hex6(&keyboard.zones[2]);
                    let z4 = normalize_hex6(&keyboard.zones[3]);
                    // Exact 6-char hex WITHOUT '#' prefix required by kernel parser.
                    let payload = format!("{z1},{z2},{z3},{z4},{brightness}");
                    Self::write_sysfs(&path, &payload, false)?;
                }
            }
            RgbEffect::Off => {
                if let Some(path) = self.rgb_file("per_zone_mode") {
                    Self::write_sysfs(&path, "000000,000000,000000,000000,0", false)?;
                }
            }
            RgbEffect::Breathing => {
                if let Some(path) = self.rgb_file("four_zone_mode") {
                    let (r, g, b) = hex_to_rgb(&keyboard.zones[0]);
                    let payload = format!("1,0,{brightness},0,{r},{g},{b}");
                    Self::write_sysfs(&path, &payload, false)?;
                }
            }
            RgbEffect::Wave => {
                if let Some(path) = self.rgb_file("four_zone_mode") {
                    // Kernel requires mode=3, direction!=0, and RGB=0,0,0.
                    let payload = format!("3,5,{brightness},1,0,0,0");
                    Self::write_sysfs(&path, &payload, false)?;
                }
            }
        }

        Ok(())
    }

    fn restore_safe_defaults(&mut self, read_only: bool) {
        if read_only || !self.custom_fan_active {
            return;
        }
        if let Some(path) = self.sense_file("fan_speed") {
            let _ = fs::write(path, "0,0");
            self.last_fan_pair = Some((0, 0));
            self.custom_fan_active = false;
        }
    }
}

fn find_acer_wmi_battery_health_mode(sysfs_root: &Path) -> Option<BatteryLimitPath> {
    let dir = sysfs_root.join("bus/wmi/drivers/acer-wmi-battery");
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join("health_mode");
        if candidate.exists() {
            return Some(BatteryLimitPath::HealthMode(candidate));
        }
    }
    None
}

fn find_charge_behaviour_path(sysfs_root: &Path) -> Option<BatteryLimitPath> {
    let ps_dir = sysfs_root.join("class/power_supply");
    let entries = fs::read_dir(ps_dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("BAT") || name.starts_with("CMB") {
            let candidate = entry.path().join("charge_behaviour");
            if candidate.exists() {
                return Some(BatteryLimitPath::ChargeBehaviour(candidate));
            }
        }
    }
    None
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Normalizes a hex color string to lowercase 6-character RGB without leading `#`.
pub fn normalize_hex6(input: &str) -> String {
    let cleaned: String = input
        .trim()
        .trim_start_matches('#')
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect();
    if cleaned.len() == 6 {
        cleaned.to_ascii_lowercase()
    } else {
        "38bdf8".to_string()
    }
}

fn hex_to_rgb(input: &str) -> (u8, u8, u8) {
    let hex = normalize_hex6(input);
    let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(56);
    let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(189);
    let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(248);
    (r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_fake_acer_sysfs(label: &str) -> (PathBuf, PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("powerchord-acer-{label}-{nanos}"));
        let sense = base.join("devices/platform/acer-wmi/nitro_sense");
        let rgb = base.join("devices/platform/acer-wmi/four_zoned_kb");
        fs::create_dir_all(&sense).unwrap();
        fs::create_dir_all(&rgb).unwrap();

        for (file, initial) in [
            ("fan_speed", "0,0"),
            ("battery_limiter", "1"),
            ("usb_charging", "20"),
            ("lcd_override", "0"),
            ("backlight_timeout", "1"),
            ("boot_animation_sound", "0"),
        ] {
            fs::write(sense.join(file), initial).unwrap();
        }
        fs::write(rgb.join("per_zone_mode"), "").unwrap();
        fs::write(rgb.join("four_zone_mode"), "").unwrap();

        (base.clone(), base)
    }

    #[test]
    fn probes_nitro_sense_and_four_zoned_kb_capabilities() {
        let (base, sysfs) = make_fake_acer_sysfs("caps");
        let ext = AcerNitroExtension::probe(&sysfs).expect("extension should be detected");
        let mut caps = DeviceCapabilities {
            has_dgpu: true,
            has_dgpu_tgp_control: true,
            dgpu_wired_outputs: vec![],
            has_independent_fans: false,
            has_custom_fan_curve: false,
            has_battery_charge_limit: false,
            has_four_zone_rgb: false,
            has_usb_off_charging: false,
            has_lcd_overdrive: false,
            has_boot_sound: false,
            has_display_hz_control: false,
        };
        ext.augment_capabilities(&mut caps);
        assert!(caps.has_independent_fans);
        assert!(caps.has_custom_fan_curve);
        assert!(caps.has_battery_charge_limit);
        assert!(caps.has_four_zone_rgb);
        assert!(caps.has_usb_off_charging);
        assert!(caps.has_lcd_overdrive);
        assert!(caps.has_boot_sound);

        let mut cfg = PowerChordConfig::default();
        cfg.battery_charge_limit_80 = false;
        cfg.usb_off_charging = UsbOffCharging::Off;
        ext.sync_initial_config(&mut cfg);
        assert!(cfg.battery_charge_limit_80);
        assert_eq!(cfg.usb_off_charging, UsbOffCharging::Limit20);
        assert!(cfg.keyboard.timeout_30s);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn fan_curve_writes_clamped_format_and_deduplicates_identical_pairs() {
        let (base, sysfs) = make_fake_acer_sysfs("fan");
        let fan_path = sysfs.join("devices/platform/acer-wmi/nitro_sense/fan_speed");
        let mut ext = AcerNitroExtension::probe(&sysfs).unwrap();

        ext.apply_custom_fan_speeds(0, 45, false).unwrap();
        // 0 is clamped to 1 because kernel interprets 0 as Auto.
        assert_eq!(fs::read_to_string(&fan_path).unwrap(), "1,45");

        // Overwrite sentinel on disk; calling with same (1,45) must NOT rewrite!
        fs::write(&fan_path, "SENTINEL").unwrap();
        ext.apply_custom_fan_speeds(1, 45, false).unwrap();
        assert_eq!(fs::read_to_string(&fan_path).unwrap(), "SENTINEL");

        // Restore safe defaults resets to Auto ("0,0").
        ext.restore_safe_defaults(false);
        assert_eq!(fs::read_to_string(&fan_path).unwrap(), "0,0");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn writes_exact_acer_rgb_and_sense_protocols() {
        let (base, sysfs) = make_fake_acer_sysfs("proto");
        let sense = sysfs.join("devices/platform/acer-wmi/nitro_sense");
        let rgb = sysfs.join("devices/platform/acer-wmi/four_zoned_kb");
        let mut ext = AcerNitroExtension::probe(&sysfs).unwrap();

        let kb_static = KeyboardConfig {
            zones: [
                "#38BDF8".into(),
                "#38bdf8".into(),
                "#60a5fa".into(),
                "#38bdf8".into(),
            ],
            brightness: 65,
            effect: RgbEffect::Static,
            timeout_30s: true,
        };
        ext.set_keyboard(&kb_static, false).unwrap();
        assert_eq!(
            fs::read_to_string(rgb.join("per_zone_mode")).unwrap(),
            "38bdf8,38bdf8,60a5fa,38bdf8,65"
        );
        assert_eq!(
            fs::read_to_string(sense.join("backlight_timeout")).unwrap(),
            "1"
        );

        let kb_wave = KeyboardConfig {
            effect: RgbEffect::Wave,
            brightness: 65,
            ..kb_static.clone()
        };
        ext.set_keyboard(&kb_wave, false).unwrap();
        assert_eq!(
            fs::read_to_string(rgb.join("four_zone_mode")).unwrap(),
            "3,5,65,1,0,0,0"
        );

        let kb_breath = KeyboardConfig {
            effect: RgbEffect::Breathing,
            brightness: 50,
            zones: ["#ff8000".into(), "#000000".into(), "#000000".into(), "#000000".into()],
            timeout_30s: false,
        };
        ext.set_keyboard(&kb_breath, false).unwrap();
        assert_eq!(
            fs::read_to_string(rgb.join("four_zone_mode")).unwrap(),
            "1,0,50,0,255,128,0"
        );
        assert_eq!(
            fs::read_to_string(sense.join("backlight_timeout")).unwrap(),
            "0"
        );

        let kb_off = KeyboardConfig {
            effect: RgbEffect::Off,
            ..kb_static
        };
        ext.set_keyboard(&kb_off, false).unwrap();
        assert_eq!(
            fs::read_to_string(rgb.join("per_zone_mode")).unwrap(),
            "000000,000000,000000,000000,0"
        );

        ext.set_battery_charge_limit_80(false, false).unwrap();
        ext.set_usb_off_charging(UsbOffCharging::Limit30, false)
            .unwrap();
        ext.set_lcd_overdrive(true, false).unwrap();
        ext.set_boot_sound(true, false).unwrap();

        assert_eq!(
            fs::read_to_string(sense.join("battery_limiter")).unwrap(),
            "0"
        );
        assert_eq!(
            fs::read_to_string(sense.join("usb_charging")).unwrap(),
            "30"
        );
        assert_eq!(
            fs::read_to_string(sense.join("lcd_override")).unwrap(),
            "1"
        );
        assert_eq!(
            fs::read_to_string(sense.join("boot_animation_sound")).unwrap(),
            "1"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
