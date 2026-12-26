//! Hands something to the app the user chose for it.
use rfgui::platform::OpenTarget;

#[cfg(windows)]
pub(super) fn open(target: &OpenTarget) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |text: &OsStr| -> Vec<u16> { text.encode_wide().chain([0]).collect() };
    let execute = |what: Vec<u16>| {
        // SAFETY: the text ends with a zero and outlives the call.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                null(),
                what.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        // Up to 32 are error codes.
        result as usize > 32
    };
    let opened = match target {
        OpenTarget::Url(url) => execute(wide(url.as_ref())),
        OpenTarget::File(path) => execute(wide(path.as_os_str())),
        OpenTarget::Reveal(path) => {
            let path = wide(path.as_os_str());
            // SAFETY: as above. winit has set up COM on this thread.
            unsafe {
                let item = ILCreateFromPathW(path.as_ptr());
                let shown = !item.is_null() && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
                ILFree(item);
                shown
            }
        }
        _ => false,
    };
    if !opened {
        eprintln!("[warn] Windows could not open {target:?}");
    }
}

#[cfg(not(windows))]
pub(super) fn open(target: &OpenTarget) {
    let target = target.clone();
    // The commands may take a while, and someone has to wait for them.
    let worker = std::thread::Builder::new().spawn(move || {
        let opened = match &target {
            OpenTarget::Url(url) => xdg_open(url.as_ref()),
            OpenTarget::File(path) => {
                let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
                xdg_open(path.as_ref())
            }
            OpenTarget::Reveal(path) => {
                let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
                show_in_file_manager(&path)
                    || path
                        .parent()
                        .is_some_and(|parent| xdg_open(parent.as_ref()))
            }
            _ => false,
        };
        if !opened {
            eprintln!("[warn] could not open {target:?}");
        }
    });
    if let Err(error) = worker {
        eprintln!("[warn] could not start a thread: {error}");
    }
}

#[cfg(not(windows))]
fn succeeds(command: &mut std::process::Command) -> bool {
    use std::process::Stdio;
    let command = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.status().is_ok_and(|status| status.success())
}

#[cfg(not(windows))]
fn xdg_open(what: &std::ffi::OsStr) -> bool {
    succeeds(std::process::Command::new("xdg-open").arg(what))
}

/// The interface that file managers share. Not every desktop has it.
#[cfg(not(windows))]
fn show_in_file_manager(path: &std::path::Path) -> bool {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut item = String::from("array:string:file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(&byte) {
            item.push(byte as char);
        } else {
            let _ = write!(item, "%{byte:02X}");
        }
    }
    succeeds(std::process::Command::new("dbus-send").args([
        "--session",
        "--print-reply",
        "--dest=org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1.ShowItems",
        &item,
        "string:",
    ]))
}
