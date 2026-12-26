//! Remembers across daemon restarts which GPU power limits are ours to restore.
//!
//! The daemon can be killed, or stop while the GPU sleeps, with a changed limit still in force.
//! A small file in its runtime directory holds the original for the next start. `/run` is emptied
//! on boot, just like the limits themselves.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "gpu-power-limits.json";

/// Microwatts, like everything in `gpu_power`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LimitRecord {
    /// Limit in force before our first change.
    pub original: u64,
    /// Last value we set. A value in force that is not named here belongs to somebody else.
    pub last_set: u64,
    /// Our value before that. Set until `last_set` was read back, as either may be in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<u64>,
    /// Where firmware was seen to move `last_set` when the range no longer had room for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clamped: Option<u64>,
}

/// The file, keyed by GPU identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnershipFile(PathBuf);

impl OwnershipFile {
    pub fn new(runtime_dir: &Path) -> Self {
        Self(runtime_dir.join(FILE_NAME))
    }

    /// An unreadable or damaged file holds no usable claim.
    pub fn load(&self) -> BTreeMap<String, LimitRecord> {
        fs::read(&self.0)
            .ok()
            .and_then(|content| serde_json::from_slice(&content).ok())
            .unwrap_or_default()
    }

    /// Replaces or removes the record of one GPU. The file never holds half of an update.
    pub fn update(&self, identity: &str, record: Option<LimitRecord>) -> io::Result<()> {
        let mut records = self.load();
        match record {
            Some(record) => records.insert(identity.to_string(), record),
            None => records.remove(identity),
        };
        if records.is_empty() {
            return match fs::remove_file(&self.0) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            };
        }
        let tmp = self.0.with_extension("json.tmp");
        let written = (|| {
            // Only a crash of an earlier run can have left one behind.
            match fs::remove_file(&tmp) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
            let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
            file.write_all(&serde_json::to_vec(&records)?)?;
            file.sync_all()?;
            fs::rename(&tmp, &self.0)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempTree;

    #[test]
    fn records_are_kept_per_gpu_and_the_file_goes_with_the_last_one() {
        let t = TempTree::new("ownership");
        let file = OwnershipFile::new(&t.base);
        let path = t.base.join(FILE_NAME);
        let record = |original| LimitRecord { original, last_set: 5, previous: None, clamped: None };
        file.update("a", Some(record(1))).unwrap();
        file.update("b", Some(record(2))).unwrap();
        file.update("a", Some(record(3))).unwrap();
        assert_eq!(file.load()["a"], record(3));
        file.update("a", None).unwrap();
        assert_eq!(file.load().into_iter().collect::<Vec<_>>(), [("b".to_string(), record(2))]);
        assert_eq!(fs::read_dir(&t.base).unwrap().count(), 3, "sys, proc and one file");
        file.update("b", None).unwrap();
        file.update("b", None).unwrap();
        assert!(!path.exists());

        fs::write(&path, "{\"a\":{\"original\":").unwrap();
        assert!(file.load().is_empty());
        file.update("a", Some(record(1))).unwrap();
        assert_eq!(file.load()["a"], record(1));
    }
}
