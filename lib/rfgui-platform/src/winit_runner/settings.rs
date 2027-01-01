//! What the user set for the whole system and winit does not tell.
use rfgui::platform::PlatformInfo;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) type SharedInfo = Arc<Mutex<PlatformInfo>>;

/// `changed` wakes the window if the answer comes later. `wait` a moment for
/// it before the first frame, which would show the wrong colors otherwise.
pub(super) fn refresh(info: &SharedInfo, changed: Arc<dyn Fn() + Send + Sync>, wait: bool) {
    use std::sync::mpsc;
    info.lock().unwrap().languages = languages().into();
    let shared = info.clone();
    let (sender, answer) = mpsc::channel();
    // The desktop may take a while, and someone has to wait for it.
    let worker = std::thread::Builder::new().spawn(move || {
        if let Some(settings) = ask_desktop(Duration::from_secs(25)) {
            settings.store(&mut shared.lock().unwrap());
            changed();
        }
        let _ = sender.send(());
    });
    if worker.is_ok() && wait {
        let _ = answer.recv_timeout(Duration::from_millis(100));
    }
}

/// Without a window.
pub(crate) fn info() -> PlatformInfo {
    let mut info = PlatformInfo::default();
    info.opens_windows = true;
    info.languages = languages().into();
    if let Some(settings) = ask_desktop(Duration::from_secs(1)) {
        settings.store(&mut info);
    }
    info
}

pub(crate) fn languages() -> Vec<String> {
    crate::linux_settings::languages(|name| std::env::var(name).ok())
}

/// All desktops answer here through their portal.
fn ask_desktop(at_most: Duration) -> Option<crate::linux_settings::DesktopSettings> {
    let answer = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            &format!("--reply-timeout={}", at_most.as_millis()),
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
