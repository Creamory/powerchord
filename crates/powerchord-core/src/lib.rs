pub mod acer;
pub mod backend;
pub mod chord;
pub mod config;
pub mod config_store;
pub mod device;
pub mod display;
pub mod fan;
pub mod linux;
pub mod mock;
pub mod nvml;
pub mod process;
pub mod telemetry;

pub use acer::{normalize_hex6, AcerNitroExtension, GenericLaptopExtension, VendorExtension};
pub use backend::{CoreError, HardwareBackend};
pub use chord::{ChordId, ChordProfile, CpuEpp, DgpuPolicy, FanMode, PlatformProfile};
pub use config::{
    AutomationConfig, KeyboardConfig, PowerChordConfig, RgbEffect, ThemeId, UsbOffCharging,
};
pub use config_store::is_rgb_hex;
pub use device::{DeviceCapabilities, DeviceInfo};
pub use display::{
    is_internal_panel_name, parse_hyprland_monitors_json, parse_kscreen_json,
    parse_sway_outputs_json, parse_xrandr_output, plan_hyprland_hz, plan_kscreen_hz,
    plan_sway_hz, plan_xrandr_hz, DisplayBackendKind, DisplayCommandPlan, DisplayManager,
    DisplayModeInfo, InternalPanelInfo,
};
pub use fan::{FanCurve, FanCurveState, FanPoint};
pub use linux::LinuxStandardBackend;
pub use mock::{MockNitro16Backend, MAX_USER_TGP_W, MIN_USER_TGP_W};
pub use telemetry::{
    DgpuPowerState, DgpuProcess, MockWorkload, SimScenarioState, SystemSnapshot, TelemetrySnapshot,
};
