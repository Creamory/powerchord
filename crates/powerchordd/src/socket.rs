//! Binding and removing the daemon's Unix socket without disturbing anything else.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

/// Removes its socket on drop, but only while the path still refers to the socket it created.
#[derive(Debug)]
pub struct SocketGuard {
    path: PathBuf,
    identity: (u64, u64),
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Binds `path`, replacing only a stale socket that belongs to the current user.
///
/// Refuses when another daemon answers on it, when it is anything but a socket (including a
/// symlink) or when someone else owns it.
pub fn bind(path: &Path, mode: u32) -> io::Result<(UnixListener, SocketGuard)> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    // Two daemons starting together must not both decide that the socket is stale.
    let _starting = lock_directory(parent)?;
    remove_stale(path)?;
    let listener = UnixListener::bind(path)?;
    let meta = fs::symlink_metadata(path)?;
    let guard = SocketGuard {
        path: path.to_path_buf(),
        identity: (meta.dev(), meta.ino()),
    };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    listener.set_nonblocking(true)?;
    Ok((listener, guard))
}

fn remove_stale(path: &Path) -> io::Result<()> {
    let refuse = |kind, reason: &str| {
        Err(io::Error::new(kind, format!("{}: {reason}", path.display())))
    };
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if !meta.file_type().is_socket() {
        return refuse(ErrorKind::AlreadyExists, "soket olmayan bir dosya var, silinmedi");
    }
    if meta.uid() != unsafe { libc::geteuid() } {
        return refuse(ErrorKind::PermissionDenied, "soket başka bir kullanıcıya ait");
    }
    match UnixStream::connect(path) {
        Ok(_) => refuse(ErrorKind::AddrInUse, "başka bir powerchordd zaten çalışıyor"),
        Err(err) if err.kind() == ErrorKind::ConnectionRefused => fs::remove_file(path),
        Err(err) => Err(err),
    }
}

/// Held only while binding, so it leaves no lock file and does not limit other sockets.
fn lock_directory(directory: &Path) -> io::Result<File> {
    let handle = File::open(directory)?;
    for _ in 0..20 {
        if unsafe { libc::flock(handle.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(handle);
        }
        let err = io::Error::last_os_error();
        if err.kind() != ErrorKind::WouldBlock {
            return Err(err);
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err(io::Error::new(
        ErrorKind::WouldBlock,
        format!("{}: soket dizini kilitli", directory.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn temp_dir(label: &str) -> PathBuf {
        let name = format!("powerchord-sock-{label}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn second_instance_is_refused_and_the_first_keeps_working() {
        let dir = temp_dir("second");
        let path = dir.join("p.sock");
        let (_listener, guard) = bind(&path, 0o600).unwrap();
        assert_eq!(bind(&path, 0o600).unwrap_err().kind(), ErrorKind::AddrInUse);
        assert!(UnixStream::connect(&path).is_ok());
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        drop(guard);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "nothing is left behind");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stale_socket_is_replaced() {
        let dir = temp_dir("stale");
        let path = dir.join("p.sock");
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        // Tests that spawn processes briefly duplicate the closed listener between fork and exec.
        let bound = std::iter::repeat_with(|| bind(&path, 0o666))
            .take(1000)
            .find(|result| !matches!(result, Err(err) if err.kind() == ErrorKind::AddrInUse));
        assert!(matches!(bound, Some(Ok(_))), "{bound:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_and_symlinks_are_never_removed() {
        let dir = temp_dir("files");
        let file = dir.join("precious");
        fs::write(&file, "data").unwrap();
        assert_eq!(bind(&file, 0o600).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&file).unwrap(), "data");

        let target = dir.join("target.sock");
        drop(UnixListener::bind(&target).unwrap());
        let link = dir.join("link.sock");
        symlink(&target, &link).unwrap();
        assert!(bind(&link, 0o600).is_err());
        assert!(target.exists() && link.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn guard_leaves_a_successors_socket_alone() {
        let dir = temp_dir("successor");
        let path = dir.join("p.sock");
        let (_first, guard) = bind(&path, 0o600).unwrap();
        fs::rename(&path, dir.join("moved.sock")).unwrap();
        let (_second, _keep) = bind(&path, 0o600).unwrap();
        drop(guard);
        assert!(path.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
