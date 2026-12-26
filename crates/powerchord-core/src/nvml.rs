use std::ffi::{c_char, c_uint, c_ulonglong, c_void, CStr, CString};

use libloading::Library;

const NVML_SUCCESS: c_uint = 0;
const NVML_ERROR_NOT_SUPPORTED: c_uint = 3;
const NVML_ERROR_INSUFFICIENT_SIZE: c_uint = 7;
const NVML_TEMPERATURE_GPU: c_uint = 0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlProcessInfo {
    pid: c_uint,
    used_gpu_memory: c_ulonglong,
    gpu_instance_id: c_uint,
    compute_instance_id: c_uint,
}

type NvmlDevice = *mut c_void;

type FnInit = unsafe extern "C" fn() -> c_uint;
type FnShutdown = unsafe extern "C" fn() -> c_uint;
type FnDeviceGetHandleByPciBusId = unsafe extern "C" fn(*const c_char, *mut NvmlDevice) -> c_uint;
type FnDeviceGetName = unsafe extern "C" fn(NvmlDevice, *mut c_char, c_uint) -> c_uint;
type FnDeviceGetTemperature = unsafe extern "C" fn(NvmlDevice, c_uint, *mut c_uint) -> c_uint;
type FnDeviceGetPowerUsage = unsafe extern "C" fn(NvmlDevice, *mut c_uint) -> c_uint;
type FnDeviceGetUtilizationRates =
    unsafe extern "C" fn(NvmlDevice, *mut NvmlUtilization) -> c_uint;
type FnDeviceGetPowerLimitConstraints =
    unsafe extern "C" fn(NvmlDevice, *mut c_uint, *mut c_uint) -> c_uint;
type FnDeviceSetPowerLimit = unsafe extern "C" fn(NvmlDevice, c_uint) -> c_uint;
type FnDeviceSetGpuLockedClocks = unsafe extern "C" fn(NvmlDevice, c_uint, c_uint) -> c_uint;
type FnDeviceResetGpuLockedClocks = unsafe extern "C" fn(NvmlDevice) -> c_uint;
type FnDeviceGetRunningProcesses =
    unsafe extern "C" fn(NvmlDevice, *mut c_uint, *mut NvmlProcessInfo) -> c_uint;

/// Live telemetry queried from `libnvidia-ml.so.1` ONLY when the dGPU is already `D0` (`active`).
#[derive(Debug, Clone, Default)]
pub struct NvmlTelemetry {
    pub name: Option<String>,
    pub temp_c: f32,
    pub power_w: f32,
    pub gpu_usage_pct: f32,
    pub min_power_limit_w: Option<u16>,
    pub max_power_limit_w: Option<u16>,
    pub processes: Vec<(u32, u32)>, // (pid, vram_mb)
}

/// Outcome of applying a TGP cap via NVML (or clock-lock fallback on mobile VBIOS).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TgpApplyOutcome {
    PowerLimitSet { watts: u16 },
    ClockLockFallback { max_mhz: u32 },
    ClockLockReset,
}

/// Dynamically loaded NVML wrapper. Safe to omit on non-NVIDIA systems.
pub struct NvmlClient {
    lib: Library,
    initialized: bool,
}

// `Library` is Send; NVML calls are serialized behind `&mut LinuxStandardBackend`.
unsafe impl Send for NvmlClient {}

impl NvmlClient {
    /// Loads `libnvidia-ml.so.1` and initializes NVML.
    /// Callers MUST verify PCI `runtime_status == "active"` before calling this!
    pub fn try_load() -> Option<Self> {
        let lib = unsafe { Library::new("libnvidia-ml.so.1") }
            .or_else(|_| unsafe { Library::new("/usr/lib/libnvidia-ml.so.1") })
            .ok()?;

        let init: libloading::Symbol<'_, FnInit> = unsafe { lib.get(b"nvmlInit_v2\0") }
            .or_else(|_| unsafe { lib.get(b"nvmlInit\0") })
            .ok()?;

        if unsafe { init() } != NVML_SUCCESS {
            return None;
        }

        Some(Self {
            lib,
            initialized: true,
        })
    }

    fn device_handle(&self, pci_bdf: &str) -> Option<NvmlDevice> {
        let c_bdf = CString::new(pci_bdf).ok()?;
        let get_handle: libloading::Symbol<'_, FnDeviceGetHandleByPciBusId> =
            unsafe { self.lib.get(b"nvmlDeviceGetHandleByPciBusId_v2\0") }
                .or_else(|_| unsafe { self.lib.get(b"nvmlDeviceGetHandleByPciBusId\0") })
                .ok()?;

        let mut dev: NvmlDevice = std::ptr::null_mut();
        if unsafe { get_handle(c_bdf.as_ptr(), &mut dev) } == NVML_SUCCESS && !dev.is_null() {
            Some(dev)
        } else {
            None
        }
    }

    fn query_processes_with_sym(&self, dev: NvmlDevice, sym_name: &[u8]) -> Vec<(u32, u32)> {
        let Ok(func): Result<libloading::Symbol<'_, FnDeviceGetRunningProcesses>, _> =
            (unsafe { self.lib.get(sym_name) })
        else {
            return Vec::new();
        };

        let mut count: c_uint = 0;
        let rc = unsafe { func(dev, &mut count, std::ptr::null_mut()) };
        if rc != NVML_ERROR_INSUFFICIENT_SIZE || count == 0 {
            return Vec::new();
        }

        let mut buf = vec![NvmlProcessInfo::default(); count as usize];
        let rc = unsafe { func(dev, &mut count, buf.as_mut_ptr()) };
        if rc != NVML_SUCCESS {
            return Vec::new();
        }

        buf.truncate(count as usize);
        buf.into_iter()
            .filter(|p| p.pid > 0)
            .map(|p| {
                // NVML reports u64::MAX when VRAM usage is unavailable.
                let vram_mb = if p.used_gpu_memory == u64::MAX {
                    0
                } else {
                    (p.used_gpu_memory / (1024 * 1024)) as u32
                };
                (p.pid, vram_mb)
            })
            .collect()
    }

    /// Queries GPU temperature, wattage, utilization, power limits, and active PIDs.
    pub fn query_telemetry(&self, pci_bdf: &str) -> Option<NvmlTelemetry> {
        let dev = self.device_handle(pci_bdf)?;
        let mut out = NvmlTelemetry::default();

        if let Ok(get_name) =
            unsafe { self.lib.get::<FnDeviceGetName>(b"nvmlDeviceGetName\0") }
        {
            let mut buf = [0i8; 96];
            if unsafe { get_name(dev, buf.as_mut_ptr(), buf.len() as c_uint) } == NVML_SUCCESS {
                if let Ok(name) = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str() {
                    out.name = Some(name.trim().to_string());
                }
            }
        }

        if let Ok(get_temp) =
            unsafe { self.lib.get::<FnDeviceGetTemperature>(b"nvmlDeviceGetTemperature\0") }
        {
            let mut temp: c_uint = 0;
            if unsafe { get_temp(dev, NVML_TEMPERATURE_GPU, &mut temp) } == NVML_SUCCESS {
                out.temp_c = temp as f32;
            }
        }

        if let Ok(get_power) =
            unsafe { self.lib.get::<FnDeviceGetPowerUsage>(b"nvmlDeviceGetPowerUsage\0") }
        {
            let mut mw: c_uint = 0;
            if unsafe { get_power(dev, &mut mw) } == NVML_SUCCESS {
                out.power_w = mw as f32 / 1000.0;
            }
        }

        if let Ok(get_util) = unsafe {
            self.lib
                .get::<FnDeviceGetUtilizationRates>(b"nvmlDeviceGetUtilizationRates\0")
        } {
            let mut util = NvmlUtilization::default();
            if unsafe { get_util(dev, &mut util) } == NVML_SUCCESS {
                out.gpu_usage_pct = util.gpu as f32;
            }
        }

        if let Ok(get_constraints) = unsafe {
            self.lib
                .get::<FnDeviceGetPowerLimitConstraints>(b"nvmlDeviceGetPowerManagementLimitConstraints\0")
        } {
            let mut min_mw: c_uint = 0;
            let mut max_mw: c_uint = 0;
            if unsafe { get_constraints(dev, &mut min_mw, &mut max_mw) } == NVML_SUCCESS {
                out.min_power_limit_w = Some((min_mw / 1000) as u16);
                out.max_power_limit_w = Some((max_mw / 1000) as u16);
            }
        }

        let mut procs =
            self.query_processes_with_sym(dev, b"nvmlDeviceGetGraphicsRunningProcesses_v3\0");
        for item in self.query_processes_with_sym(dev, b"nvmlDeviceGetComputeRunningProcesses_v3\0")
        {
            if let Some(existing) = procs.iter_mut().find(|(pid, _)| *pid == item.0) {
                existing.1 = existing.1.max(item.1);
            } else {
                procs.push(item);
            }
        }
        out.processes = procs;

        Some(out)
    }

    /// Maps target TGP (45..140W) to a locked clock ceiling (900..2400 MHz) for mobile VBIOS fallback.
    pub fn watts_to_clock_cap_mhz(watts: u16) -> u32 {
        let clamped = watts.clamp(45, 140) as f32;
        let ratio = (clamped - 45.0) / (140.0 - 45.0);
        (900.0 + ratio * (2400.0 - 900.0)).round() as u32
    }

    /// Applies power limit via NVML, falling back to GPU locked clocks if VBIOS returns `NotSupported`.
    pub fn set_power_limit_or_clocks(
        &self,
        pci_bdf: &str,
        watts: u16,
    ) -> Result<TgpApplyOutcome, String> {
        let dev = self
            .device_handle(pci_bdf)
            .ok_or_else(|| format!("NVML handle unavailable for {pci_bdf}"))?;

        if let Ok(set_limit) = unsafe {
            self.lib
                .get::<FnDeviceSetPowerLimit>(b"nvmlDeviceSetPowerManagementLimit\0")
        } {
            let rc = unsafe { set_limit(dev, (watts as c_uint) * 1000) };
            if rc == NVML_SUCCESS {
                return Ok(TgpApplyOutcome::PowerLimitSet { watts });
            }
            if rc != NVML_ERROR_NOT_SUPPORTED {
                return Err(format!("nvmlDeviceSetPowerManagementLimit failed (code {rc})"));
            }
        }

        // Fallback for mobile RTX 4060 VBIOSes where direct wattage caps are not supported.
        if watts >= 140 {
            let reset_clocks: libloading::Symbol<'_, FnDeviceResetGpuLockedClocks> = unsafe {
                self.lib
                    .get(b"nvmlDeviceResetGpuLockedClocks\0")
                    .map_err(|e| format!("NVML clock reset symbol missing: {e}"))?
            };
            let rc = unsafe { reset_clocks(dev) };
            if rc == NVML_SUCCESS {
                Ok(TgpApplyOutcome::ClockLockReset)
            } else {
                Err(format!("nvmlDeviceResetGpuLockedClocks failed (code {rc})"))
            }
        } else {
            let max_mhz = Self::watts_to_clock_cap_mhz(watts);
            let set_clocks: libloading::Symbol<'_, FnDeviceSetGpuLockedClocks> = unsafe {
                self.lib
                    .get(b"nvmlDeviceSetGpuLockedClocks\0")
                    .map_err(|e| format!("NVML clock lock symbol missing: {e}"))?
            };
            let rc = unsafe { set_clocks(dev, 210, max_mhz) };
            if rc == NVML_SUCCESS {
                Ok(TgpApplyOutcome::ClockLockFallback { max_mhz })
            } else {
                Err(format!("nvmlDeviceSetGpuLockedClocks failed (code {rc})"))
            }
        }
    }
}

impl Drop for NvmlClient {
    fn drop(&mut self) {
        if self.initialized {
            if let Ok(shutdown) = unsafe { self.lib.get::<FnShutdown>(b"nvmlShutdown\0") } {
                let _ = unsafe { shutdown() };
            }
        }
    }
}
