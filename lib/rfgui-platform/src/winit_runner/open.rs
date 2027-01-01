//! Hands something to the app the user chose for it.
use rfgui::platform::OpenTarget;
use std::path::Path;

/// Waits for the commands that do it. `false` if that failed.
pub(crate) fn open(target: &OpenTarget) -> bool {
    let full = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    match target {
        OpenTarget::Url(url) => xdg_open(url.as_ref()),
        OpenTarget::File(path) => xdg_open(full(path).as_ref()),
        OpenTarget::Reveal(path) => {
            let path = full(path);
            show_in_file_manager(&path)
                || (path.parent()).is_some_and(|parent| xdg_open(parent.as_ref()))
        }
        _ => false,
    }
}

fn succeeds(command: &mut std::process::Command) -> bool {
    use std::process::Stdio;
    let command = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.status().is_ok_and(|status| status.success())
}

fn xdg_open(what: &std::ffi::OsStr) -> bool {
    succeeds(std::process::Command::new("xdg-open").arg(what))
}

/// The interface that file managers share. Not every desktop has it.
fn show_in_file_manager(path: &Path) -> bool {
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
