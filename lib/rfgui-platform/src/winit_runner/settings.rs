//! What the user set for the whole system and winit does not tell.
use rfgui::platform::PlatformInfo;
use std::sync::{Arc, Mutex};

pub(super) type SharedInfo = Arc<Mutex<PlatformInfo>>;

/// `changed` wakes the window if the answer comes later. `wait` a moment for
/// it before the first frame, which would show the wrong colors otherwise.
#[cfg(windows)]
pub(super) fn refresh(info: &SharedInfo, _changed: Arc<dyn Fn() + Send + Sync>, _wait: bool) {
    let mut info = info.lock().unwrap();
    info.reduce_motion = !windows::animates();
    info.high_contrast = windows::high_contrast();
    info.accent_color = windows::accent_color();
    info.languages = windows::languages();
}

#[cfg(windows)]
mod windows {
    use rfgui::style::Color;
    use std::ptr::null_mut;
    use std::sync::Arc;
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
    };
    use windows_sys::w;

    pub(super) fn animates() -> bool {
        let mut on = 1i32;
        // SAFETY: this setting is one BOOL.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
        on != 0
    }

    pub(super) fn high_contrast() -> bool {
        let size = size_of::<HIGHCONTRASTW>() as u32;
        let mut setting = HIGHCONTRASTW {
            cbSize: size,
            ..Default::default()
        };
        // SAFETY: the structure tells its size.
        let known = unsafe {
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut setting).cast(), 0)
        };
        known != 0 && setting.dwFlags & HCF_HIGHCONTRASTON != 0
    }

    pub(super) fn accent_color() -> Option<Color> {
        let mut color = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: the buffer has the size it says, and only numbers fit.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\DWM"),
                w!("AccentColor"),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut color).cast(),
                &mut size,
            )
        };
        let [red, green, blue, _] = color.to_le_bytes();
        (result == 0).then(|| Color::rgb(red, green, blue))
    }

    pub(super) fn languages() -> Arc<[String]> {
        let (mut count, mut length) = (0, 0);
        // SAFETY: the first call asks for the length of the buffer.
        let list = unsafe {
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, null_mut(), &mut length);
            let mut list = vec![0u16; length as usize];
            let known = GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut count,
                list.as_mut_ptr(),
                &mut length,
            );
            if known == 0 { Vec::new() } else { list }
        };
        list.split(|&unit| unit == 0)
            .filter(|name| !name.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

/// `changed` wakes the window if the answer comes later. `wait` a moment for
/// it before the first frame, which would show the wrong colors otherwise.
#[cfg(not(windows))]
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
#[cfg(not(windows))]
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
