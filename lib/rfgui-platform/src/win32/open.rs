//! Hands something to the app the user chose for it.
use rfgui::platform::OpenTarget;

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
            // SAFETY: as above. The message loop has set up COM on this thread.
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
