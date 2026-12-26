//! Ownership checks for processes a client asks the daemon to stop.

use std::fs;
use std::path::Path;

/// True only when the real, effective, saved and filesystem UIDs of `pid` all equal `uid`.
///
/// `/proc/<pid>` directory ownership is not enough: setuid programs started by a user run with
/// other privileges. Anything unreadable or malformed counts as not owned.
pub fn runs_entirely_as(proc_root: &Path, pid: u32, uid: u32) -> bool {
    let Ok(status) = fs::read_to_string(proc_root.join(pid.to_string()).join("status")) else {
        return false;
    };
    let Some(uids) = status.lines().find_map(|line| line.strip_prefix("Uid:")) else {
        return false;
    };
    let uids: Vec<_> = uids.split_whitespace().map(str::parse::<u32>).collect();
    uids.len() == 4 && uids.iter().all(|value| *value == Ok(uid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_uid_must_match() {
        let root = std::env::temp_dir().join(format!("powerchord-owner-{}", std::process::id()));
        for (pid, status) in [
            ("10", "Name:\tapp\nUid:\t1000\t1000\t1000\t1000\nGid:\t0\t0\t0\t0\n"),
            ("11", "Name:\tsu\nUid:\t1000\t0\t0\t0\n"),
            ("12", "Name:\tbroken\nUid:\t1000\n"),
            ("13", "Name:\tUid: 1000\n"),
        ] {
            fs::create_dir_all(root.join(pid)).unwrap();
            fs::write(root.join(pid).join("status"), status).unwrap();
        }
        assert!(runs_entirely_as(&root, 10, 1000));
        assert!(!runs_entirely_as(&root, 10, 1001));
        for pid in [11, 12, 13, 14] {
            assert!(!runs_entirely_as(&root, pid, 1000), "pid {pid}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn recognises_the_current_process() {
        let uid = unsafe { libc::getuid() };
        assert!(runs_entirely_as(Path::new("/proc"), std::process::id(), uid));
        assert!(!runs_entirely_as(Path::new("/proc"), std::process::id(), uid + 1));
    }
}
