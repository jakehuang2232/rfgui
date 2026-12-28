//! The cursors that every Windows has.
use rfgui::style::Cursor;
use windows::Win32::UI::WindowsAndMessaging::{
    HCURSOR, IDC_APPSTARTING, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM, IDC_NO,
    IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT, LoadCursorW,
};

pub(super) fn native(cursor: Cursor) -> HCURSOR {
    use Cursor as C;
    let name = match cursor {
        C::Pointer => IDC_HAND,
        C::Crosshair | C::Cell => IDC_CROSS,
        C::Text | C::VerticalText => IDC_IBEAM,
        C::NoDrop | C::NotAllowed => IDC_NO,
        C::Move | C::Grab | C::Grabbing | C::AllScroll | C::AllResize => IDC_SIZEALL,
        C::EResize | C::WResize | C::EwResize | C::ColResize => IDC_SIZEWE,
        C::NResize | C::SResize | C::NsResize | C::RowResize => IDC_SIZENS,
        C::NeResize | C::SwResize | C::NeswResize => IDC_SIZENESW,
        C::NwResize | C::SeResize | C::NwseResize => IDC_SIZENWSE,
        C::Wait => IDC_WAIT,
        C::Progress => IDC_APPSTARTING,
        C::Help => IDC_HELP,
        // Windows has none for the rest.
        _ => IDC_ARROW,
    };
    // SAFETY: Windows owns these, and they stay.
    unsafe { LoadCursorW(None, name) }.unwrap_or_default()
}
