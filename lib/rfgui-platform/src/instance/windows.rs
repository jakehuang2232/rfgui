//! A named pipe. Only the process that created its first end can listen.
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FlushFileBuffers, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

pub(crate) struct Listener(File);

/// Pipes belong to the machine, so the name has the user in it.
fn name(id: &str) -> OsString {
    let mut name = OsString::from(r"\\.\pipe\");
    name.push(id);
    for part in ["USERDOMAIN", "USERNAME"] {
        name.push("-");
        name.push(std::env::var_os(part).unwrap_or_default());
    }
    name
}

/// `None` while another process has the name.
pub(super) fn listen(id: &str) -> io::Result<Option<Listener>> {
    let name: Vec<u16> = name(id).encode_wide().chain([0]).collect();
    // SAFETY: the name ends with a zero, and default security needs no pointer.
    let pipe = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            std::ptr::null(),
        )
    };
    if pipe == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        let taken = [ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY].map(|code| Some(code as i32));
        return if taken.contains(&error.raw_os_error()) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    // SAFETY: nothing else owns the new handle.
    Ok(Some(Listener(unsafe { File::from_raw_handle(pipe) })))
}

pub(super) fn connect(id: &str) -> io::Result<File> {
    let pipe = File::options().read(true).write(true).open(name(id))?;
    // Only the process that the user just started may show windows in front.
    // Pass that on.
    let mut process = 0;
    // SAFETY: the handle is open, and the pointer valid for the call.
    unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut process) != 0 {
            AllowSetForegroundWindow(process);
        }
    }
    Ok(pipe)
}

impl Listener {
    /// Until `handle` returns false.
    pub(super) fn serve(mut self, handle: impl Fn(&mut File) -> bool) {
        let pipe = self.0.as_raw_handle();
        loop {
            // SAFETY: `self` keeps the handle open.
            let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) } != 0;
            if !connected
                && io::Error::last_os_error().raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32)
            {
                return;
            }
            if !handle(&mut self.0) {
                return;
            }
            // SAFETY: as above. The other side has to read before it closes.
            unsafe {
                FlushFileBuffers(pipe);
                DisconnectNamedPipe(pipe);
            }
        }
    }
}

pub(super) fn encode(part: &OsStr, bytes: &mut Vec<u8>) {
    for unit in part.encode_wide().chain([0]) {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
}

pub(super) fn decode(bytes: &[u8]) -> Vec<OsString> {
    let units: Vec<u16> = (bytes.chunks_exact(2))
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    (units.split_inclusive(|unit| *unit == 0))
        .map(|part| OsString::from_wide(part.strip_suffix(&[0]).unwrap_or(part)))
        .collect()
}
