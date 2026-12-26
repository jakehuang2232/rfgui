//! Drags that leave the window for other apps.
//!
//! Windows only returns once the drag is over, so the window stands still
//! while it is outside. It comes back to the viewport as soon as the pointer
//! is over the window again.
use crate::drag_formats;
use rfgui::platform::PlatformPointerEventKind;
use rfgui::platform::{FileHandle, PendingDrag, PlatformDrag, PlatformPointerButton};
use rfgui::ui::{DragEffect, DragPayload};
use rfgui::view::viewport::Viewport;
use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::rc::Rc;
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, RECT, S_OK,
};
use windows::Win32::Graphics::Gdi::{PtInRect, ScreenToClient};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE, DROPEFFECT_NONE, DoDragDrop, IDropSource, IDropSource_Impl,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::SetCapture;
use windows::Win32::UI::Shell::SHCreateDataObject;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, WindowFromPoint};
use windows_core::{BOOL, HRESULT, Result, implement, w};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

thread_local! {
    static CARRYING: Cell<bool> = const { Cell::new(false) };
}

/// Whether a window of this app waits for the end of its drag.
pub(super) fn is_carrying() -> bool {
    CARRYING.get()
}

/// Runs the drag to its end, or until it is back over the window.
pub(super) fn run(window: &Window, viewport: &mut Viewport, drag: PendingDrag) {
    let handle = window.window_handle().map(|handle| handle.as_raw());
    let Ok(RawWindowHandle::Win32(handle)) = handle else {
        viewport.dispatch_app_drag(PlatformDrag::Ended { effect: None });
        return;
    };
    let window = HWND(handle.hwnd.get() as _);
    let returned = Rc::new(Cell::new(None));
    CARRYING.set(true);
    let result = carry(window, &drag, returned.clone());
    CARRYING.set(false);
    let Some(back) = returned.get() else {
        let effect = result.unwrap_or_else(|error| {
            eprintln!("[warn] could not drag to another app: {error}");
            None
        });
        viewport.dispatch_app_drag(PlatformDrag::Ended { effect });
        return;
    };
    viewport.dispatch_app_drag(PlatformDrag::Returned);
    let (x, y) = viewport.physical_to_logical_point(back.at.x as f32, back.at.y as f32);
    viewport.dispatch_app_pointer(&super::mouse(PlatformPointerEventKind::Move { x, y }));
    if back.released {
        let up = PlatformPointerEventKind::Up(PlatformPointerButton::Left);
        viewport.dispatch_app_pointer(&super::mouse(up));
    } else {
        // winit had it since the press, and gives it up at the release.
        unsafe { SetCapture(window) };
    }
}

/// Where the drag came back over the window, in physical pixels.
#[derive(Clone, Copy)]
struct Return {
    at: POINT,
    released: bool,
}

fn carry(
    window: HWND,
    drag: &PendingDrag,
    returned: Rc<Cell<Option<Return>>>,
) -> Result<Option<DragEffect>> {
    // SAFETY: the drop target has set up OLE on this thread, and the data and
    // the source live until the call returns.
    unsafe {
        let data: IDataObject = SHCreateDataObject(None, None, None)?;
        for item in &drag.payload {
            store(&data, item)?;
        }
        let source: IDropSource = Source { window, returned }.into();
        let mut done = DROPEFFECT_NONE;
        let result = DoDragDrop(&data, &source, effects(drag.effect_allowed), &mut done);
        result.ok()?;
        Ok((result == DRAGDROP_S_DROP).then(|| effect(done)).flatten())
    }
}

unsafe fn store(data: &IDataObject, item: &DragPayload) -> Result<()> {
    let set = |format: u32, bytes: &[u8]| unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
        // It reports an error when nothing else holds the lock.
        let _ = GlobalUnlock(memory);
        let format = FORMATETC {
            cfFormat: format as u16,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        };
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            ..Default::default()
        };
        // The object owns the memory from here on.
        data.SetData(&format, &medium, true)
    };
    match item {
        DragPayload::Text(text) => {
            let text = text.encode_utf16().chain([0]);
            let bytes: Vec<u8> = text.flat_map(u16::to_le_bytes).collect();
            set(CF_UNICODETEXT.0.into(), &bytes)
        }
        DragPayload::Html(html) => {
            let format = unsafe { RegisterClipboardFormatW(w!("HTML Format")) };
            set(format, &drag_formats::html(html))
        }
        DragPayload::Image(image) => {
            let format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
            set(format, &image.to_png())?;
            set(CF_DIB.0.into(), &drag_formats::bitmap(image))
        }
        DragPayload::Files(files) => {
            let paths = files.iter().filter_map(FileHandle::path);
            let paths: Vec<Vec<u16>> = (paths)
                .filter_map(|path| std::path::absolute(path).ok())
                .map(|path| path.as_os_str().encode_wide().collect())
                .collect();
            if paths.is_empty() {
                return Ok(());
            }
            set(CF_HDROP.0.into(), &drag_formats::files(paths))
        }
        // What only this app knows, or this host does not know yet.
        _ => Ok(()),
    }
}

fn effects(allowed: DragEffect) -> DROPEFFECT {
    match allowed {
        DragEffect::None => DROPEFFECT_NONE,
        DragEffect::Copy => DROPEFFECT_COPY,
        DragEffect::Move => DROPEFFECT_MOVE,
        DragEffect::Link => DROPEFFECT_LINK,
        DragEffect::All => DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
    }
}

pub(super) fn allowed_effect(allowed: DROPEFFECT) -> DragEffect {
    let one = effect(allowed);
    let rest = DROPEFFECT(allowed.0 & !one.map_or(0, |one| effects(one).0));
    match effect(rest) {
        Some(_) => DragEffect::All,
        None => one.unwrap_or_default(),
    }
}

fn effect(done: DROPEFFECT) -> Option<DragEffect> {
    let effects = [
        (DROPEFFECT_MOVE, DragEffect::Move),
        (DROPEFFECT_LINK, DragEffect::Link),
        (DROPEFFECT_COPY, DragEffect::Copy),
    ];
    let mut done = effects.into_iter().filter(|(bit, _)| done.0 & bit.0 != 0);
    done.next().map(|(_, effect)| effect)
}

#[implement(IDropSource)]
struct Source {
    window: HWND,
    returned: Rc<Cell<Option<Return>>>,
}

impl Source {
    /// The place in the window, if nothing else covers it there.
    fn over_window(&self) -> Option<POINT> {
        let (mut at, mut size) = (POINT::default(), RECT::default());
        // SAFETY: the window is alive and belongs to this thread.
        unsafe {
            GetCursorPos(&mut at).ok()?;
            if WindowFromPoint(at) != self.window {
                return None;
            }
            GetClientRect(self.window, &mut size).ok()?;
            let known = ScreenToClient(self.window, &mut at);
            (known.as_bool() && PtInRect(&size, at).as_bool()).then_some(at)
        }
    }
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        let released = keys.0 & MK_LBUTTON.0 == 0;
        if let Some(at) = self.over_window() {
            self.returned.set(Some(Return { at, released }));
            return DRAGDROP_S_CANCEL;
        }
        if released { DRAGDROP_S_DROP } else { S_OK }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}
