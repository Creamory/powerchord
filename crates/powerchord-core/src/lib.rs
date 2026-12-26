pub mod acer;
pub mod backend;
pub mod chord;
pub mod config;
pub mod device;
pub mod display;
pub mod fan;
pub mod linux;
pub mod mock;
pub mod nvml;
pub mod telemetry;

pub use acer::{normalize_hex6, AcerNitroExtension, GenericLaptopExtension, VendorExtension};
pub use backend::{CoreError, HardwareBackend};
pub use chord::{ChordId, ChordProfile, CpuEpp, DgpuPolicy, FanMode, PlatformProfile};
pub use config::{
    AutomationConfig, KeyboardConfig, PowerChordConfig, RgbEffect, ThemeId, UsbOffCharging,
};
pub use device::{DeviceCapabilities, DeviceInfo};
pub use display::{
    is_internal_panel_name, DesktopSession, DisplayBackendKind, DisplayConfig, DisplayReport,
    DisplayReportSlot, DisplaySyncStatus, DisplayTelemetry, ObservedMode, SessionSync, SyncRequest,
};
pub use fan::{FanCurve, FanCurveState, FanPoint};
pub use linux::LinuxStandardBackend;
pub use mock::{MockNitro16Backend, MAX_USER_TGP_W, MIN_USER_TGP_W};
pub use telemetry::{
    DgpuPowerState, DgpuProcess, MockWorkload, SimScenarioState, SystemSnapshot, TelemetrySnapshot,
};
