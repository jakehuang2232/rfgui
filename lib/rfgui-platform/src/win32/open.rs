//! Hands something to the app the user chose for it.
use rfgui::platform::OpenTarget;

/// `false` if that failed.
pub(crate) fn open(target: &OpenTarget) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows_sys::Win32::UI::Shell::{
        ILCreateFromPathW, ILFree, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems,
        ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |text: &OsStr| -> Vec<u16> { text.encode_wide().chain([0]).collect() };
    let execute = |what: Vec<u16>| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // The program may end right after this.
            fMask: SEE_MASK_NOASYNC,
            lpFile: what.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: the structure tells its size. The text ends with a zero and
        // outlives the call.
        unsafe { ShellExecuteExW(&mut info) != 0 }
    };
    // Both ways need COM, which only a thread with windows has already.
    // SAFETY: what succeeds is undone below, on the same thread.
    let has_com = unsafe { OleInitialize(None) }.is_ok();
    let opened = match target {
        OpenTarget::Url(url) => execute(wide(url.as_ref())),
        OpenTarget::File(path) => execute(wide(path.as_os_str())),
        OpenTarget::Reveal(path) => {
            let path = wide(path.as_os_str());
            // SAFETY: as above.
            unsafe {
                let item = ILCreateFromPathW(path.as_ptr());
                let shown = !item.is_null() && SHOpenFolderAndSelectItems(item, 0, null(), 0) >= 0;
                ILFree(item);
                shown
            }
        }
        _ => false,
    };
    if has_com {
        // SAFETY: as above.
        unsafe { OleUninitialize() };
    }
    opened
}
