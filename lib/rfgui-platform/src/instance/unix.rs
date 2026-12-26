//! A socket in a directory of the user. A lock tells whether its owner runs,
//! because the socket of a process that crashed stays behind.
use super::PATIENCE;
use std::ffi::{OsStr, OsString};
use std::fs::{File, TryLockError};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub(crate) struct Listener {
    socket: UnixListener,
    // Held for as long as this process listens.
    _lock: File,
}

fn path(id: &str, extension: &str) -> io::Result<PathBuf> {
    // macOS has a temporary directory for each user, others share theirs.
    let dir = if cfg!(target_os = "macos") {
        std::env::temp_dir()
    } else if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        dir.into()
    } else {
        let home = std::env::var_os("HOME").ok_or(io::ErrorKind::NotFound)?;
        let dir = PathBuf::from(home).join(".cache");
        std::fs::create_dir_all(&dir)?;
        dir
    };
    Ok(dir.join(format!("{id}.{extension}")))
}

/// `None` while another process has the name.
pub(super) fn listen(id: &str) -> io::Result<Option<Listener>> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(id, "lock")?)?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let path = path(id, "sock")?;
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let socket = UnixListener::bind(path)?;
    Ok(Some(Listener {
        socket,
        _lock: lock,
    }))
}

pub(super) fn connect(id: &str) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path(id, "sock")?)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    Ok(stream)
}

impl Listener {
    /// Until `handle` returns false.
    pub(super) fn serve(self, handle: impl Fn(&mut UnixStream) -> bool) {
        for mut stream in self.socket.incoming().flatten() {
            // One that sends nothing must not block the others for long. macOS
            // refuses the limit when the other side has gone, and then no read
            // blocks.
            let _ = stream.set_read_timeout(Some(PATIENCE));
            if !handle(&mut stream) {
                return;
            }
        }
    }
}

pub(super) fn encode(part: &OsStr, bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(part.as_bytes());
    bytes.push(0);
}

pub(super) fn decode(bytes: &[u8]) -> Vec<OsString> {
    (bytes.split_inclusive(|byte| *byte == 0))
        .map(|part| OsString::from_vec(part.strip_suffix(&[0]).unwrap_or(part).to_vec()))
        .collect()
}
