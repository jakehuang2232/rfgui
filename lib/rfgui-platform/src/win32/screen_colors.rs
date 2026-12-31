//! What the colors of a screen are, and who takes care of them.
use rfgui::platform::ColorProfile;
use std::os::windows::ffi::OsStringExt;
use std::{ffi::OsString, fs, mem::size_of};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SDR_WHITE_LEVEL,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, MAX_PATH};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC};
use windows::Win32::UI::ColorSystem::GetICMProfileW;
use windows_core::{Interface, PCWSTR, PWSTR};

/// As `MONITORINFOEXW` has it, with a zero at the end.
type DeviceName = [u16; 32];

/// The profile that the user or the driver chose for the screen.
pub(super) fn profile(device: &DeviceName) -> Option<ColorProfile> {
    let mut path = [0; MAX_PATH as usize];
    let mut length = path.len() as u32;
    // SAFETY: the name ends with a zero, the buffer has the length it says, and
    // the context is gone after this.
    let known = unsafe {
        let context = CreateDCW(PCWSTR(device.as_ptr()), None, None, None);
        if context.is_invalid() {
            return None;
        }
        let known = GetICMProfileW(context, &mut length, Some(PWSTR(path.as_mut_ptr())));
        let _ = DeleteDC(context);
        known
    };
    if !known.as_bool() {
        return None;
    }
    let path = path.split(|unit| *unit == 0).next()?;
    ColorProfile::new(fs::read(OsString::from_wide(path)).ok()?)
}

/// How many nits the brightest part of a picture can have on each screen.
pub(super) fn brightest() -> Vec<(DeviceName, f32)> {
    let mut found = Vec::new();
    // SAFETY: the objects count their users themselves.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return found;
        };
        for adapter in (0..).map_while(|index| factory.EnumAdapters1(index).ok()) {
            for output in (0..).map_while(|index| adapter.EnumOutputs(index).ok()) {
                let known = output.cast::<IDXGIOutput6>();
                if let Ok(known) = known.and_then(|output| output.GetDesc1()) {
                    found.push((known.DeviceName, known.MaxLuminance));
                }
            }
        }
    }
    found
}

/// A screen for which Windows turns sRGB into the colors that it has.
pub(super) struct Managed {
    pub device: DeviceName,
    /// [`Screen::white_level`](rfgui::platform::Screen::white_level) if HDR is on.
    pub white_level: Option<f32>,
}

/// The brightness the user chose for everything that is not HDR.
fn white_level(path: &DISPLAYCONFIG_PATH_INFO) -> f32 {
    let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
    level.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
        size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
        adapterId: path.targetInfo.adapterId,
        id: path.targetInfo.id,
    };
    // SAFETY: the header is the start of a structure of the size and kind it
    // tells.
    let known = unsafe { DisplayConfigGetDeviceInfo(&mut level.header) } == 0;
    // In thousandths of 80 nits.
    match level.SDRWhiteLevel {
        thousandths @ 1.. if known => thousandths as f32 / 1000.,
        _ => 1.,
    }
}

pub(super) fn managed() -> Vec<Managed> {
    let (mut paths, mut modes) = (Vec::new(), Vec::new());
    let (mut path_count, mut mode_count) = (0, 0);
    // SAFETY: the lists have the lengths that the call gets.
    let result = unsafe {
        let sizes =
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count);
        if sizes != ERROR_SUCCESS {
            return Vec::new();
        }
        paths.resize(path_count as usize, DISPLAYCONFIG_PATH_INFO::default());
        modes.resize(mode_count as usize, DISPLAYCONFIG_MODE_INFO::default());
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if result != ERROR_SUCCESS {
        return Vec::new();
    }
    paths.truncate(path_count as usize);
    let screens = paths.iter().filter_map(|path| {
        let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        color.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        };
        // SAFETY: each header is the start of a structure of the size and kind
        // it tells. All bits of the color flags are valid.
        let flags = unsafe {
            if DisplayConfigGetDeviceInfo(&mut color.header) != 0
                || DisplayConfigGetDeviceInfo(&mut source.header) != 0
            {
                return None;
            }
            color.Anonymous.value
        };
        // Windows calls both kinds "advanced color": HDR, and wide colors at
        // the usual brightness.
        let (enabled, wide_only) = (flags & 1 << 1 != 0, flags & 1 << 2 != 0);
        enabled.then_some(Managed {
            device: source.viewGdiDeviceName,
            white_level: (!wide_only).then(|| white_level(path)),
        })
    });
    screens.collect()
}
