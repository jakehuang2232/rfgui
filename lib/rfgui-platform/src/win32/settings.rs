//! What the user set for the whole system.
use rfgui::app::WindowTheme;
use rfgui::platform::PlatformInfo;
use rfgui::style::Color;
use std::ptr::null_mut;
use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SystemParametersInfoW,
};
use windows_sys::w;

/// Everything but the screens.
pub(super) fn read() -> PlatformInfo {
    let mut info = PlatformInfo::default();
    info.opens_windows = true;
    info.reduce_motion = !animates();
    info.high_contrast = high_contrast();
    // Its own colors take the place of the dark ones.
    if !info.high_contrast && prefers_dark() {
        info.theme = WindowTheme::Dark;
    }
    info.accent_color = accent_color();
    info.languages = languages().into();
    info
}

/// Without a window.
pub(crate) fn info() -> PlatformInfo {
    super::app::know_scales();
    let mut info = read();
    info.screens = super::screens::read().1.into();
    info
}

fn animates() -> bool {
    let mut on = 1i32;
    // SAFETY: this setting is one BOOL.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

fn high_contrast() -> bool {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    let mut setting = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: the structure tells its size.
    let known =
        unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, (&raw mut setting).cast(), 0) };
    known != 0 && setting.dwFlags & HCF_HIGHCONTRASTON != 0
}

/// A number in the settings of this user.
fn number(key: *const u16, name: *const u16) -> Option<u32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the names end with a zero. The buffer has the size it says, and
    // only numbers fit.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (result == 0).then_some(value)
}

fn prefers_dark() -> bool {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    number(key, w!("AppsUseLightTheme")) == Some(0)
}

fn accent_color() -> Option<Color> {
    let color = number(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor"))?;
    let [red, green, blue, _] = color.to_le_bytes();
    Some(Color::rgb(red, green, blue))
}

pub(crate) fn languages() -> Vec<String> {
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
