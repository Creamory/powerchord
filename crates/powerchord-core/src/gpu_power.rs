//! GPU power-limit control for the selected discrete GPU.
//!
//! Rules enforced here:
//! - Bounds come from the driver of that device. Unknown bounds mean firmware stays in control.
//! - A value outside the current bounds is never written and never silently clamped. The stored
//!   preference is left untouched and the reason is reported.
//! - Control is advertised only after a write was accepted *and* confirmed by reading it back.
//! - The limit found before the first change is restored when no request is in force.

use std::fs;
use std::path::{Path, PathBuf};

use crate::control::{
    control_id, is_writable_attr, read_u64, sysfs_write, ControlRange, ControlState,
    ControlStatus, ControlValue,
};
use crate::gpu::pci_dir;
use crate::nvml::NvmlApi;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PowerLimits {
    pub min_mw: Option<u32>,
    pub max_mw: Option<u32>,
    pub step_mw: Option<u32>,
    pub default_mw: Option<u32>,
    pub current_mw: Option<u32>,
    /// Lowest of all active limiters, when the driver reports it.
    pub enforced_mw: Option<u32>,
}

impl PowerLimits {
    /// Usable bounds. A zero or missing bound means the driver does not know its limits.
    fn range(&self) -> Option<(u32, u32)> {
        match (self.min_mw, self.max_mw) {
            (Some(min), Some(max)) if min > 0 && min <= max => Some((min, max)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowerLimitError {
    NotSupported,
    PermissionDenied,
    Other(String),
}

impl PowerLimitError {
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::NotSupported => {
                "sürücü veya firmware bu GPU için güç sınırı ayarını desteklemiyor".to_string()
            }
            Self::PermissionDenied => "GPU güç sınırı için yetki yok".to_string(),
            Self::Other(message) => message.clone(),
        }
    }
}

/// One awake device whose limit can be read and possibly written.
pub(crate) trait PowerLimitPort {
    fn source(&self) -> &'static str;
    fn limits(&self) -> Result<PowerLimits, PowerLimitError>;
    fn set_mw(&self, milliwatts: u32) -> Result<(), PowerLimitError>;
}

pub(crate) struct NvmlPort<'a> {
    pub api: &'a dyn NvmlApi,
    pub bdf: &'a str,
}

impl PowerLimitPort for NvmlPort<'_> {
    fn source(&self) -> &'static str {
        "nvml"
    }
    fn limits(&self) -> Result<PowerLimits, PowerLimitError> {
        self.api.power_limits(self.bdf)
    }
    fn set_mw(&self, milliwatts: u32) -> Result<(), PowerLimitError> {
        self.api.set_power_limit_mw(self.bdf, milliwatts)
    }
}

/// amdgpu `power1_cap*` (microwatts). Resolved from the PCI device on every use because hwmon
/// numbering is not stable.
pub(crate) struct HwmonPort {
    dir: PathBuf,
}

impl HwmonPort {
    pub fn find(sysfs_root: &Path, bdf: &str) -> Option<Self> {
        let entries = fs::read_dir(pci_dir(sysfs_root, bdf).join("hwmon")).ok()?;
        entries
            .flatten()
            .map(|e| e.path())
            .find(|p| p.join("power1_cap").exists())
            .map(|dir| Self { dir })
    }

    fn read_mw(&self, name: &str) -> Option<u32> {
        read_u64(&self.dir.join(name)).and_then(|uw| u32::try_from(uw / 1000).ok())
    }
}

impl PowerLimitPort for HwmonPort {
    fn source(&self) -> &'static str {
        "hwmon:power1_cap"
    }

    fn limits(&self) -> Result<PowerLimits, PowerLimitError> {
        Ok(PowerLimits {
            min_mw: self.read_mw("power1_cap_min"),
            max_mw: self.read_mw("power1_cap_max"),
            // amdgpu stores the cap in whole watts.
            step_mw: Some(1000),
            default_mw: self.read_mw("power1_cap_default"),
            current_mw: self.read_mw("power1_cap"),
            enforced_mw: None,
        })
    }

    fn set_mw(&self, milliwatts: u32) -> Result<(), PowerLimitError> {
        let path = self.dir.join("power1_cap");
        if !is_writable_attr(&path) {
            return Err(PowerLimitError::NotSupported);
        }
        sysfs_write(&path, &(u64::from(milliwatts) * 1000).to_string()).map_err(|err| {
            match err.raw_os_error() {
                Some(libc::EOPNOTSUPP) => PowerLimitError::NotSupported,
                Some(libc::EACCES | libc::EPERM) => PowerLimitError::PermissionDenied,
                _ => PowerLimitError::Other(err.to_string()),
            }
        })
    }
}

/// The active profile's stored GPU power target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GpuPowerRequest {
    /// Zero means "leave the firmware default".
    pub watts: u16,
    /// False for built-in reference numbers nobody chose for this device.
    pub chosen: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Support {
    #[default]
    Unknown,
    Proven,
    Unsupported(String),
}

#[derive(Debug, Default)]
pub(crate) struct GpuPowerController {
    identity: Option<String>,
    limits: Option<PowerLimits>,
    support: Support,
    /// Limit in force before our first write.
    original_mw: Option<u32>,
    /// Limit we left on the device, as read back.
    owned_mw: Option<u32>,
    /// A write decision is due. Between triggers the device is only observed, so changes made
    /// by firmware or another tool are reported instead of being fought every second.
    pending: bool,
    state: Option<ControlState>,
    warning: Option<String>,
}

fn watts(mw: u32) -> String {
    if mw.is_multiple_of(1000) {
        format!("{} W", mw / 1000)
    } else {
        format!("{:.1} W", f64::from(mw) / 1000.0)
    }
}

fn check_range(request_w: u16, (min, max): (u32, u32)) -> Result<u32, String> {
    let mw = u32::from(request_w) * 1000;
    if (min..=max).contains(&mw) {
        Ok(mw)
    } else {
        Err(format!(
            "{request_w} W bu GPU'nun şu anki {} – {} aralığının dışında",
            watts(min),
            watts(max)
        ))
    }
}

impl GpuPowerController {
    /// Attaches to a device. A different device never inherits bounds, proof or ownership.
    pub fn bind(&mut self, identity: Option<String>) {
        if self.identity != identity {
            *self = Self {
                identity,
                pending: true,
                ..Self::default()
            };
        }
    }

    /// Forgets the bounds after AC, resume or topology changes. They are unknown until the
    /// device is awake and can be asked again.
    pub fn invalidate(&mut self) {
        self.limits = None;
        self.support = Support::Unknown;
        self.pending = true;
    }

    pub fn request_apply(&mut self) {
        self.pending = true;
    }

    pub fn has_control(&self) -> bool {
        self.support == Support::Proven && self.range().is_some_and(|(min, max)| min < max)
    }

    pub fn owns_limit(&self) -> bool {
        self.owned_mw.is_some()
    }

    pub fn state(&self) -> Option<&ControlState> {
        self.state.as_ref()
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    fn range(&self) -> Option<(u32, u32)> {
        self.limits.as_ref()?.range()
    }

    /// Whole-watt bounds for the legacy fields, rounded inwards so both ends are valid requests.
    pub fn range_watts(&self) -> Option<(u16, u16)> {
        let (min, max) = self.range()?;
        let clamp = |w: u32| u16::try_from(w).unwrap_or(u16::MAX);
        Some((clamp(min.div_ceil(1000)), clamp(max / 1000)))
    }

    /// Checks a request against what is known right now. Unknown bounds are not an error: the
    /// request is stored and evaluated when the GPU is next awake.
    pub fn validate(&self, request_w: u16) -> Result<(), String> {
        if request_w == 0 {
            return Ok(());
        }
        if let Support::Unsupported(reason) = &self.support {
            return Err(reason.clone());
        }
        if let Some(state) = self.state.as_ref().filter(|s| s.status == ControlStatus::Unsupported)
        {
            return Err(state.reason.clone().unwrap_or_default());
        }
        match self.range() {
            Some(range) => check_range(request_w, range).map(|_| ()),
            None => Ok(()),
        }
    }

    fn publish(
        &mut self,
        request: GpuPowerRequest,
        source: &str,
        status: ControlStatus,
        reason: Option<String>,
    ) {
        let mut state = ControlState::new(
            control_id::GPU_POWER_LIMIT,
            self.identity.as_deref().unwrap_or_default(),
            "mW",
            source,
        );
        let limits = self.limits.unwrap_or_default();
        state.range = limits.range().map(|(min, max)| ControlRange {
            min: min.into(),
            max: max.into(),
            step: limits.step_mw.map(Into::into),
            default: limits.default_mw.map(Into::into),
        });
        state.requested =
            (request.watts > 0).then(|| ControlValue::from(u32::from(request.watts) * 1000));
        state.selected = matches!(
            status,
            ControlStatus::Applied
                | ControlStatus::ReadOnly
                | ControlStatus::Mismatch
                | ControlStatus::Failed
        )
        .then(|| state.requested.clone())
        .flatten();
        state.applied = self
            .owned_mw
            .or(limits.current_mw.filter(|_| status == ControlStatus::Applied))
            .map(ControlValue::from);
        state.observed = limits.current_mw.map(ControlValue::from);
        let problem = matches!(
            status,
            ControlStatus::Rejected
                | ControlStatus::Unsupported
                | ControlStatus::Mismatch
                | ControlStatus::Failed
        );
        self.warning = reason
            .as_ref()
            .filter(|_| problem && (request.chosen || self.owned_mw.is_some()))
            .map(|r| format!("GPU güç hedefi etkin değil: {r}."));
        self.state = Some(state.finish(status, reason));
    }

    /// The device cannot be asked without waking it.
    pub fn defer(&mut self, request: GpuPowerRequest) {
        self.pending = true;
        let source = self.state.as_ref().map(|s| s.source.clone()).unwrap_or_default();
        if let Support::Unsupported(why) = &self.support {
            let why = why.clone();
            self.publish(request, &source, ControlStatus::Unsupported, Some(why));
        } else if request.chosen && request.watts > 0 {
            self.publish(
                request,
                &source,
                ControlStatus::Deferred,
                Some("GPU uykuda; istek, GPU kendiliğinden uyandığında değerlendirilecek".into()),
            );
        } else {
            self.publish(
                request,
                &source,
                ControlStatus::FirmwareDefault,
                Some("GPU uykuda; firmware varsayılanı geçerli".into()),
            );
        }
        // A sleeping device has no observable limit.
        if let Some(state) = &mut self.state {
            state.observed = None;
        }
    }

    /// The interface needed to ask the device is missing right now. Not remembered as a property
    /// of the device: a driver may still be loading.
    pub fn unavailable(&mut self, request: GpuPowerRequest, reason: String) {
        self.limits = None;
        self.pending = true;
        self.publish(request, "", ControlStatus::Unsupported, Some(reason));
    }

    fn mark_unsupported(&mut self, request: GpuPowerRequest, source: &str, reason: String) {
        self.support = Support::Unsupported(reason.clone());
        self.pending = false;
        self.publish(request, source, ControlStatus::Unsupported, Some(reason));
    }

    /// Reads the device and, when a decision is due, applies the stored request to it.
    pub fn reconcile(
        &mut self,
        port: &dyn PowerLimitPort,
        request: GpuPowerRequest,
        read_only: bool,
    ) {
        let source = port.source();
        let limits = match port.limits() {
            Ok(limits) => limits,
            Err(PowerLimitError::NotSupported) => {
                self.limits = None;
                let reason = PowerLimitError::NotSupported.describe();
                return self.mark_unsupported(request, source, reason);
            }
            Err(err) => {
                self.limits = None;
                return self.publish(request, source, ControlStatus::Failed, Some(err.describe()));
            }
        };
        if self.limits.and_then(|l| l.range()) != limits.range() {
            // First look at this device, or its firmware changed the bounds without a trigger.
            self.pending = true;
            self.support = Support::Unknown;
        }
        self.limits = Some(limits);

        let Some(range) = limits.range() else {
            let reason = "sürücü güç sınırı aralığını bildirmiyor".to_string();
            return self.mark_unsupported(request, source, reason);
        };
        let Some(current) = limits.current_mw else {
            let reason = "geçerli güç sınırı geri okunamıyor".to_string();
            return self.mark_unsupported(request, source, reason);
        };
        if range.0 == range.1 {
            let reason = format!("GPU güç sınırı {} değerinde kilitli", watts(range.0));
            return self.mark_unsupported(request, source, reason);
        }

        let (target, status, mut reason) = self.plan(request, range);
        if read_only {
            let reason = reason.unwrap_or_else(|| "salt-okunur mod: yazılmadı".to_string());
            let status = if target.is_some() { ControlStatus::ReadOnly } else { status };
            return self.publish(request, source, status, Some(reason));
        }
        if let Support::Unsupported(why) = &self.support {
            let why = why.clone();
            return self.publish(request, source, ControlStatus::Unsupported, Some(why));
        }

        if !self.pending {
            return self.observe(request, source, target, current, (status, reason));
        }
        self.pending = false;

        let result = match target {
            Some(mw) => self.write(port, mw, current),
            None => {
                let restored = self.release(port);
                if restored.is_ok() && self.support == Support::Unknown {
                    // The restore above may just have changed the current limit.
                    let now = self.limits.and_then(|l| l.current_mw).unwrap_or(current);
                    self.prove(port, now, range)
                } else {
                    restored
                }
            }
        };
        if let (Ok(()), Some(mw), None) = (&result, target, self.owned_mw) {
            // Already at the requested value before our first write: most likely left by a run
            // that was killed. The driver default is then the best known original.
            self.original_mw = limits.default_mw.filter(|d| *d != mw);
            self.owned_mw = self.original_mw.map(|_| mw);
        }
        match result {
            Ok(()) => {
                if let Some(l) = self.limits.filter(|_| target.is_some()) {
                    reason = enforced_note(&l);
                }
                self.publish(request, source, status, reason);
            }
            Err((status, why)) => self.publish(request, source, status, Some(why)),
        }
    }

    /// Decides what a stored request means under the given bounds.
    fn plan(
        &self,
        request: GpuPowerRequest,
        range: (u32, u32),
    ) -> (Option<u32>, ControlStatus, Option<String>) {
        if request.watts == 0 {
            let why = "güç hedefi seçilmedi; firmware varsayılanı geçerli";
            return (None, ControlStatus::FirmwareDefault, Some(why.into()));
        }
        match check_range(request.watts, range) {
            Err(why) => (
                None,
                ControlStatus::Rejected,
                Some(format!("{why}; tercih saklandı, firmware varsayılanı korunuyor")),
            ),
            Ok(_) if !request.chosen => (
                None,
                ControlStatus::FirmwareDefault,
                Some(format!(
                    "{} W yerleşik referans değerdir, bu cihaz için seçilmedi; \
                     firmware varsayılanı geçerli",
                    request.watts
                )),
            ),
            Ok(mw) => (Some(mw), ControlStatus::Applied, None),
        }
    }

    /// Between triggers: report drift, do not write.
    fn observe(
        &mut self,
        request: GpuPowerRequest,
        source: &str,
        target: Option<u32>,
        current: u32,
        (status, reason): (ControlStatus, Option<String>),
    ) {
        let last = self.state.as_ref().map(|s| (s.status, s.reason.clone()));
        let (status, reason) = match (target, last) {
            (Some(_), Some((ControlStatus::Failed, why))) => (ControlStatus::Failed, why),
            (Some(mw), _) if mw != current => (
                ControlStatus::Mismatch,
                Some(format!(
                    "istenen {}, geri okunan {}",
                    watts(mw),
                    watts(current)
                )),
            ),
            (Some(_), _) => (
                ControlStatus::Applied,
                self.limits.as_ref().and_then(enforced_note),
            ),
            (None, Some((ControlStatus::Failed, why))) => (ControlStatus::Failed, why),
            // An earlier restore did not succeed; keep saying so until the next trigger.
            (None, Some(last)) if self.owned_mw.is_some() => last,
            (None, _) => (status, reason),
        };
        self.publish(request, source, status, reason);
    }

    fn write(
        &mut self,
        port: &dyn PowerLimitPort,
        mw: u32,
        current: u32,
    ) -> Result<(), (ControlStatus, String)> {
        if mw == current && self.support == Support::Proven {
            return Ok(());
        }
        port.set_mw(mw).map_err(|err| self.classify(err))?;
        // Take ownership before reading back, so a failed readback still gets restored.
        let first_change = self.owned_mw.is_none();
        if first_change {
            self.original_mw = Some(current);
        }
        self.owned_mw = Some(mw);
        let observed = self.read_back(port)?;
        if first_change && observed == current {
            self.owned_mw = None;
            self.original_mw = None;
        } else {
            self.owned_mw = Some(observed);
        }
        if observed == mw {
            self.support = Support::Proven;
            Ok(())
        } else {
            self.support = Support::Unknown;
            Err((
                ControlStatus::Mismatch,
                format!("istenen {}, geri okunan {}", watts(mw), watts(observed)),
            ))
        }
    }

    /// Rewrites the value already in force. Nothing changes on a device that supports it, and
    /// drivers that expose bounds but refuse writes (common on laptops) are found out here.
    fn prove(
        &mut self,
        port: &dyn PowerLimitPort,
        current: u32,
        (min, max): (u32, u32),
    ) -> Result<(), (ControlStatus, String)> {
        if !(min..=max).contains(&current) {
            return Ok(());
        }
        self.write(port, current, current)
    }

    /// Restores the limit found before our first change, if ours is still in force.
    pub fn release(&mut self, port: &dyn PowerLimitPort) -> Result<(), (ControlStatus, String)> {
        let Some(owned) = self.owned_mw else {
            return Ok(());
        };
        let limits = port.limits().map_err(|err| self.classify(err))?;
        self.limits = Some(limits);
        let in_range =
            |mw: &u32| limits.range().is_some_and(|(min, max)| (min..=max).contains(mw));
        let target = self
            .original_mw
            .filter(in_range)
            .or(limits.default_mw.filter(in_range));
        match (limits.current_mw, target) {
            // Someone else changed the limit after us; it is no longer ours to restore.
            (Some(current), _) if current != owned => {}
            (_, Some(target)) if target != owned => {
                port.set_mw(target).map_err(|err| self.classify(err))?;
                let observed = self.read_back(port)?;
                if observed != target {
                    self.owned_mw = Some(observed);
                    return Err((
                        ControlStatus::Mismatch,
                        format!("özgün {} sınırı geri yüklenemedi", watts(target)),
                    ));
                }
            }
            _ => {}
        }
        self.owned_mw = None;
        self.original_mw = None;
        Ok(())
    }

    fn read_back(&mut self, port: &dyn PowerLimitPort) -> Result<u32, (ControlStatus, String)> {
        let limits = port.limits().map_err(|err| self.classify(err))?;
        self.limits = Some(limits);
        limits.current_mw.ok_or_else(|| {
            (ControlStatus::Failed, "yazılan güç sınırı geri okunamadı".to_string())
        })
    }

    fn classify(&mut self, err: PowerLimitError) -> (ControlStatus, String) {
        let why = err.describe();
        if err == PowerLimitError::NotSupported {
            self.support = Support::Unsupported(why.clone());
            (ControlStatus::Unsupported, why)
        } else {
            (ControlStatus::Failed, why)
        }
    }

    /// Applies an explicit user request. On any failure the caller keeps the old preference and
    /// reconciles again, which puts the previous limit back.
    pub fn set_explicit(
        &mut self,
        port: &dyn PowerLimitPort,
        request_w: u16,
        read_only: bool,
    ) -> Result<(), String> {
        self.pending = true;
        if request_w == 0 {
            return Ok(());
        }
        // Always judge against fresh bounds: the adapter may have changed since the last look.
        let limits = port.limits().map_err(|err| self.classify(err).1)?;
        self.limits = Some(limits);
        if let Support::Unsupported(why) = &self.support {
            return Err(why.clone());
        }
        let range = limits
            .range()
            .ok_or("sürücü güç sınırı aralığını bildirmiyor")?;
        let mw = check_range(request_w, range)?;
        let current = limits
            .current_mw
            .ok_or("geçerli güç sınırı geri okunamıyor")?;
        if range.0 == range.1 {
            return Err(format!("GPU güç sınırı {} değerinde kilitli", watts(range.0)));
        }
        if read_only {
            return Ok(());
        }
        self.write(port, mw, current).map_err(|(_, why)| why)
    }
}

fn enforced_note(limits: &PowerLimits) -> Option<String> {
    let (enforced, current) = (limits.enforced_mw?, limits.current_mw?);
    (enforced < current).then(|| {
        format!(
            "firmware şu anda daha düşük bir sınır uyguluyor: {}",
            watts(enforced)
        )
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    pub(crate) const NO_REQUEST: GpuPowerRequest = GpuPowerRequest {
        watts: 0,
        chosen: false,
    };

    fn chosen(watts: u16) -> GpuPowerRequest {
        GpuPowerRequest {
            watts,
            chosen: true,
        }
    }

    struct FakePort {
        limits: Cell<PowerLimits>,
        writes: RefCell<Vec<u32>>,
        set_error: RefCell<Option<PowerLimitError>>,
        /// Driver accepts the call but settles on another value.
        settles_at: Cell<Option<u32>>,
    }

    impl FakePort {
        fn new(min_w: u32, max_w: u32, default_w: u32) -> Self {
            Self {
                limits: Cell::new(PowerLimits {
                    min_mw: Some(min_w * 1000),
                    max_mw: Some(max_w * 1000),
                    default_mw: Some(default_w * 1000),
                    current_mw: Some(default_w * 1000),
                    ..PowerLimits::default()
                }),
                writes: RefCell::default(),
                set_error: RefCell::default(),
                settles_at: Cell::default(),
            }
        }

        fn update(&self, f: impl FnOnce(&mut PowerLimits)) {
            let mut l = self.limits.get();
            f(&mut l);
            self.limits.set(l);
        }

        fn current(&self) -> u32 {
            self.limits.get().current_mw.unwrap()
        }
    }

    impl PowerLimitPort for FakePort {
        fn source(&self) -> &'static str {
            "fake"
        }
        fn limits(&self) -> Result<PowerLimits, PowerLimitError> {
            Ok(self.limits.get())
        }
        fn set_mw(&self, mw: u32) -> Result<(), PowerLimitError> {
            self.writes.borrow_mut().push(mw);
            if let Some(err) = self.set_error.borrow().clone() {
                return Err(err);
            }
            let l = self.limits.get();
            assert!(
                (l.min_mw.unwrap()..=l.max_mw.unwrap()).contains(&mw),
                "out-of-range write: {mw} mW"
            );
            self.update(|l| l.current_mw = Some(self.settles_at.get().unwrap_or(mw)));
            Ok(())
        }
    }

    fn controller() -> GpuPowerController {
        let mut c = GpuPowerController::default();
        c.bind(Some("pci:test".into()));
        c
    }

    fn status(c: &GpuPowerController) -> ControlStatus {
        c.state().unwrap().status
    }

    #[test]
    fn old_140w_profile_on_80w_gpu_is_not_written_and_firmware_default_stays() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.reconcile(&port, chosen(140), false);
        assert_eq!(status(&c), ControlStatus::Rejected);
        assert_eq!(port.current(), 80_000);
        // Only the no-op capability check touched the driver.
        assert_eq!(*port.writes.borrow(), [80_000]);
        let state = c.state().unwrap();
        assert_eq!(state.requested, Some(ControlValue::Number(140_000)));
        assert_eq!(state.selected, None);
        assert!(state.reason.as_ref().unwrap().contains("140 W"));
        assert!(c.warning().unwrap().contains("140 W"));
        assert!(c.has_control());
        assert_eq!(c.range_watts(), Some((35, 80)));
    }

    #[test]
    fn builtin_reference_value_never_caps_a_larger_gpu() {
        let (port, mut c) = (FakePort::new(60, 175, 175), controller());
        let builtin = GpuPowerRequest {
            watts: 140,
            chosen: false,
        };
        c.reconcile(&port, builtin, false);
        assert_eq!(status(&c), ControlStatus::FirmwareDefault);
        assert_eq!(port.current(), 175_000);
        assert_eq!(c.warning(), None);

        // Above the old 140 W ceiling is an ordinary request here.
        c.request_apply();
        c.reconcile(&port, chosen(160), false);
        assert_eq!(status(&c), ControlStatus::Applied);
        assert_eq!(port.current(), 160_000);
    }

    #[test]
    fn applied_limit_is_read_back_and_original_restored_when_request_ends() {
        let (port, mut c) = (FakePort::new(35, 80, 75), controller());
        c.reconcile(&port, chosen(50), false);
        assert_eq!(status(&c), ControlStatus::Applied);
        assert_eq!(c.state().unwrap().observed, Some(ControlValue::Number(50_000)));
        c.reconcile(&port, chosen(50), false);
        assert_eq!(*port.writes.borrow(), [50_000], "no rewrite between triggers");

        c.request_apply();
        c.reconcile(&port, chosen(60), false);
        c.request_apply();
        c.reconcile(&port, NO_REQUEST, false);
        assert_eq!(port.current(), 75_000);
        assert!(!c.owns_limit());
    }

    #[test]
    fn sub_watt_bounds_are_not_truncated() {
        let port = FakePort::new(1, 1, 1);
        port.update(|l| {
            l.min_mw = Some(35_500);
            l.max_mw = Some(80_400);
            l.current_mw = Some(80_400);
            l.default_mw = Some(80_400);
        });
        let mut c = controller();
        c.reconcile(&port, NO_REQUEST, false);
        assert_eq!(c.range_watts(), Some((36, 80)));
        assert_eq!(*port.writes.borrow(), [80_400]);
        assert!(c.validate(35).is_err());
        assert!(c.validate(36).is_ok());
    }

    #[test]
    fn unsupported_setter_is_found_by_noop_write_and_not_retried() {
        let (port, mut c) = (FakePort::new(5, 140, 140), controller());
        *port.set_error.borrow_mut() = Some(PowerLimitError::NotSupported);
        for _ in 0..3 {
            c.request_apply();
            c.reconcile(&port, chosen(90), false);
        }
        assert_eq!(status(&c), ControlStatus::Unsupported);
        assert!(!c.has_control());
        assert_eq!(port.writes.borrow().len(), 1);
        assert!(c.validate(90).is_err());
        assert!(c.set_explicit(&port, 90, false).is_err());
        assert_eq!(port.writes.borrow().len(), 1);
    }

    #[test]
    fn locked_and_unknown_bounds_leave_firmware_in_control() {
        let locked = FakePort::new(60, 60, 60);
        let unknown = FakePort::new(1, 1, 60);
        unknown.update(|l| {
            l.min_mw = None;
            l.max_mw = None;
        });
        let zero_min = FakePort::new(0, 200, 200);
        for port in [locked, unknown, zero_min] {
            let mut c = controller();
            c.reconcile(&port, chosen(60), false);
            assert_eq!(status(&c), ControlStatus::Unsupported);
            assert!(!c.has_control());
            assert!(c.set_explicit(&port, 60, false).is_err());
            assert!(port.writes.borrow().is_empty());
        }
    }

    #[test]
    fn readback_mismatch_is_reported_and_is_not_proof_of_control() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        port.settles_at.set(Some(65_000));
        c.reconcile(&port, chosen(50), false);
        assert_eq!(status(&c), ControlStatus::Mismatch);
        assert!(!c.has_control());
        assert_eq!(c.state().unwrap().observed, Some(ControlValue::Number(65_000)));
        assert!(c.warning().unwrap().contains("65 W"));

        // An explicit request reports the same thing as an error, and the next decision restores.
        assert!(c.set_explicit(&port, 45, false).unwrap_err().contains("65 W"));
        port.settles_at.set(None);
        c.reconcile(&port, NO_REQUEST, false);
        assert_eq!(port.current(), 80_000);
    }

    #[test]
    fn shrinking_bounds_after_unplugging_drop_the_request_and_return_later() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.reconcile(&port, chosen(70), false);
        assert_eq!(status(&c), ControlStatus::Applied);

        port.update(|l| {
            l.max_mw = Some(55_000);
            l.default_mw = Some(55_000);
            l.current_mw = Some(55_000);
        });
        c.invalidate();
        assert!(!c.has_control(), "bounds are unknown until asked again");
        c.reconcile(&port, chosen(70), false);
        assert_eq!(status(&c), ControlStatus::Rejected);
        assert_eq!(port.current(), 55_000);

        // Bounds growing back without any trigger are noticed too.
        port.update(|l| l.max_mw = Some(80_000));
        c.reconcile(&port, chosen(70), false);
        assert_eq!(status(&c), ControlStatus::Applied);
        assert_eq!(port.current(), 70_000);
    }

    #[test]
    fn external_changes_are_reported_not_fought() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.reconcile(&port, chosen(50), false);
        port.update(|l| l.current_mw = Some(62_000));
        c.reconcile(&port, chosen(50), false);
        assert_eq!(status(&c), ControlStatus::Mismatch);
        assert_eq!(port.writes.borrow().len(), 1);
        // The other tool's limit is not "restored" away either.
        c.request_apply();
        c.reconcile(&port, NO_REQUEST, false);
        assert_eq!(port.current(), 62_000);
    }

    #[test]
    fn sleeping_gpu_defers_and_read_only_never_writes() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.defer(chosen(50));
        assert_eq!(status(&c), ControlStatus::Deferred);
        assert!(c.validate(500).is_ok(), "unknown bounds cannot reject");
        c.reconcile(&port, chosen(50), true);
        assert_eq!(status(&c), ControlStatus::ReadOnly);
        assert!(!c.has_control());
        assert!(c.validate(500).is_err());
        assert!(c.set_explicit(&port, 500, true).is_err());
        assert!(c.set_explicit(&port, 50, true).is_ok());
        assert!(port.writes.borrow().is_empty());
    }

    #[test]
    fn failed_restore_keeps_ownership_for_a_later_attempt() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.reconcile(&port, chosen(50), false);
        *port.set_error.borrow_mut() = Some(PowerLimitError::PermissionDenied);
        c.request_apply();
        c.reconcile(&port, NO_REQUEST, false);
        assert_eq!(status(&c), ControlStatus::Failed);
        assert!(c.owns_limit() && c.warning().is_some());
        *port.set_error.borrow_mut() = None;
        c.release(&port).unwrap();
        assert_eq!(port.current(), 80_000);
    }

    #[test]
    fn limit_left_by_a_killed_run_is_adopted_and_restored_to_the_default() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        port.update(|l| l.current_mw = Some(50_000));
        c.reconcile(&port, chosen(50), false);
        assert!(c.owns_limit());
        c.release(&port).unwrap();
        assert_eq!(port.current(), 80_000);
    }

    #[test]
    fn another_device_inherits_nothing() {
        let (port, mut c) = (FakePort::new(35, 80, 80), controller());
        c.reconcile(&port, chosen(50), false);
        c.bind(Some("pci:other".into()));
        assert!(!c.has_control() && !c.owns_limit());
        assert_eq!(c.range_watts(), None);
    }
}
