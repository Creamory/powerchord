//! Outcome of a refresh rate request.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplaySyncStatus {
    /// The requested rate was set and read back.
    Applied,
    /// The requested rate was running already.
    AlreadyActive,
    /// Left alone on purpose; see the reason.
    Kept,
    /// The user picked another mode; it stays until the requested rate changes.
    UserOverride,
    /// This session does not switch modes (read-only daemon or no requested rate).
    ObservedOnly,
    /// The change did not take effect or the desktop could not be queried.
    Failed,
    /// The change had side effects and the previous mode was restored.
    Reverted,
    /// No adapter for this desktop.
    Unsupported,
}
