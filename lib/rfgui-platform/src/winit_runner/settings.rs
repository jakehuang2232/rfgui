//! What the user set for the whole system and winit does not tell.
use rfgui::platform::PlatformInfo;
use std::sync::{Arc, Mutex};

pub(super) type SharedInfo = Arc<Mutex<PlatformInfo>>;

/// `changed` wakes the window if the answer comes later. `wait` a moment for
/// it before the first frame, which would show the wrong colors otherwise.
pub(super) fn refresh(info: &SharedInfo, changed: Arc<dyn Fn() + Send + Sync>, wait: bool) {
    use std::sync::mpsc;
    use std::time::Duration;
    let variable = |name: &str| std::env::var(name).ok();
    info.lock().unwrap().languages = crate::linux_settings::languages(variable).into();
    let shared = info.clone();
    let (sender, answer) = mpsc::channel();
    // The desktop may take a while, and someone has to wait for it.
    let worker = std::thread::Builder::new().spawn(move || {
        if let Some(settings) = ask_desktop() {
            settings.store(&mut shared.lock().unwrap());
            changed();
        }
        let _ = sender.send(());
    });
    if worker.is_ok() && wait {
        let _ = answer.recv_timeout(Duration::from_millis(100));
    }
}

/// All desktops answer here through their portal.
fn ask_desktop() -> Option<crate::linux_settings::DesktopSettings> {
    let answer = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--dest=org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings.ReadAll",
            "array:string:org.freedesktop.appearance,org.gnome.desktop.interface",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&answer.stdout);
    (answer.status.success()).then(|| crate::linux_settings::DesktopSettings::parse(&text))
}
