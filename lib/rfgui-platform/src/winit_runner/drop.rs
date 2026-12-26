//! Takes what is dragged here from other apps on Windows. winit only tells
//! about files, so this stands in for it.
//!
//! Windows calls in while the event loop waits for messages, when the viewport
//! is out of reach. The next turn of the loop passes the news on, and the
//! answer goes out with the call after that. Those keep coming for as long as
//! the pointer is over the window.
use super::drag;
use crate::drag_formats;
use rfgui::platform::{FileHandle, ImageData, PlatformIncomingDrag};
use rfgui::ui::{DataTransfer, DragEffect, DragPayload, PayloadKind, PayloadOffer};
use rfgui::view::viewport::Viewport;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, POINT, POINTL, S_OK};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_DIB, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize,
    RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT, MODIFIERKEYS_FLAGS};
use windows_core::{Ref, Result, implement, w};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// From `oleidl.h`, which the bindings leave out.
const MK_ALT: MODIFIERKEYS_FLAGS = MODIFIERKEYS_FLAGS(0x20);

/// Registered for as long as it lives.
pub(super) struct DropTarget {
    handle: HWND,
    state: Rc<State>,
    // The registration has to go before the window does.
    _window: Arc<Window>,
}

struct State {
    news: RefCell<Vec<News>>,
    /// What the viewport made of the last news.
    effect: Cell<Option<DragEffect>>,
    wake: EventLoopProxy<()>,
}

/// Positions are physical pixels from the corner of the content.
enum News {
    Over { at: POINT, data: DataTransfer },
    Left,
    Dropped { at: POINT, data: DataTransfer },
}

impl State {
    /// A place that nobody has looked at yet no longer matters.
    fn push(&self, news: News) {
        let mut waiting = self.news.borrow_mut();
        waiting.retain(|news| !matches!(news, News::Over { .. }));
        waiting.push(news);
        drop(waiting);
        // It only fails once the event loop is gone.
        let _ = self.wake.send_event(());
    }
}

impl DropTarget {
    pub(super) fn new(window: &Arc<Window>, wake: EventLoopProxy<()>) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let handle = HWND(handle.hwnd.get() as _);
        let state = Rc::new(State {
            news: RefCell::default(),
            effect: Cell::new(None),
            wake,
        });
        let target: IDropTarget = Target {
            window: handle,
            state: state.clone(),
            drag: RefCell::new(None),
        }
        .into();
        // SAFETY: the window is alive and belongs to this thread. Drags that
        // start here need OLE as well.
        let registered =
            unsafe { OleInitialize(None).and_then(|()| RegisterDragDrop(handle, &target)) };
        if let Err(error) = registered {
            eprintln!("[warn] the window takes nothing from other apps: {error}");
            return None;
        }
        Some(Self {
            handle,
            state,
            _window: window.clone(),
        })
    }

    /// Tell the viewport what happened since the last call.
    pub(super) fn deliver(&self, viewport: &mut Viewport) {
        for news in self.state.news.take() {
            let place = |at: POINT| viewport.physical_to_logical_point(at.x as f32, at.y as f32);
            let drag = match news {
                News::Over { at, data } => {
                    let position = place(at);
                    PlatformIncomingDrag::Over { position, data }
                }
                News::Left => PlatformIncomingDrag::Leave,
                News::Dropped { at, data } => {
                    let position = place(at);
                    PlatformIncomingDrag::Drop { position, data }
                }
            };
            let effect = viewport.dispatch_app_incoming_drag(drag);
            self.state.effect.set(effect);
        }
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        // SAFETY: the window is still alive, because this holds on to it.
        let _ = unsafe { RevokeDragDrop(self.handle) };
    }
}

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    state: Rc<State>,
    drag: RefCell<Option<Drag>>,
}

struct Drag {
    data: DataTransfer,
    /// Where it was last, and what the user wanted.
    last: Option<(POINT, DragEffect)>,
}

impl Target {
    /// Report the place if it is a new one, and answer with what a drop does.
    fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) {
        // SAFETY: OLE passes what the source allows, and takes the answer.
        let effect = unsafe { &mut *effect };
        let mut drag = self.drag.borrow_mut();
        let Some(drag) = drag.as_mut() else {
            *effect = DROPEFFECT_NONE;
            return;
        };
        let allowed = wanted(keys, *effect);
        let place = (self.place(at), drag::allowed_effect(allowed));
        if drag.last.replace(place) != Some(place) {
            drag.data.set_effect_allowed(place.1);
            let data = drag.data.clone();
            self.state.push(News::Over { at: place.0, data });
        }
        *effect = self.answer(allowed);
    }

    fn answer(&self, allowed: DROPEFFECT) -> DROPEFFECT {
        // The drag comes from another window of this app, which waits for the
        // end of it. This one can only look at it then.
        if drag::is_carrying() {
            return DROPEFFECT(allowed.0 & DROPEFFECT_COPY.0);
        }
        let effect = match self.state.effect.get() {
            None | Some(DragEffect::None) => DROPEFFECT_NONE,
            Some(DragEffect::Copy | DragEffect::All) => DROPEFFECT_COPY,
            Some(DragEffect::Move) => DROPEFFECT_MOVE,
            Some(DragEffect::Link) => DROPEFFECT_LINK,
        };
        DROPEFFECT(allowed.0 & effect.0)
    }

    fn place(&self, at: &POINTL) -> POINT {
        let mut at = POINT { x: at.x, y: at.y };
        // SAFETY: the window is alive while it is registered.
        let _ = unsafe { ScreenToClient(self.window, &mut at) };
        at
    }
}

/// Windows leaves it to the target to follow the keys that the user holds.
fn wanted(keys: MODIFIERKEYS_FLAGS, allowed: DROPEFFECT) -> DROPEFFECT {
    let holds = |key: MODIFIERKEYS_FLAGS| keys.0 & key.0 != 0;
    let wanted = match (holds(MK_CONTROL), holds(MK_SHIFT)) {
        (true, true) => DROPEFFECT_LINK,
        (true, false) => DROPEFFECT_COPY,
        (false, true) => DROPEFFECT_MOVE,
        (false, false) if holds(MK_ALT) => DROPEFFECT_LINK,
        (false, false) => return allowed,
    };
    DROPEFFECT(allowed.0 & wanted.0)
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.state.effect.set(None);
        let offer = data.cloned().map(Offer);
        *self.drag.borrow_mut() = offer.map(|offer| Drag {
            data: DataTransfer::with_offer(offer),
            last: None,
        });
        self.over(keys, at, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.over(keys, at, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.drag.take();
        self.state.push(News::Left);
        Ok(())
    }

    fn Drop(
        &self,
        _: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.over(keys, at, effect);
        let drag = self.drag.take();
        // SAFETY: `over` has put the answer there.
        let effect = unsafe { &mut *effect };
        let Some(drag) = drag.filter(|_| *effect != DROPEFFECT_NONE) else {
            self.state.push(News::Left);
            return Ok(());
        };
        // No element has answered for this place yet. The other app must not
        // delete what may end up nowhere.
        if *effect == DROPEFFECT_MOVE && !self.state.news.borrow().is_empty() {
            *effect = DROPEFFECT_NONE;
        }
        // The other app may be gone by the time an element looks.
        drag.data.items();
        let (at, data) = (self.place(at), drag.data);
        self.state.push(News::Dropped { at, data });
        Ok(())
    }
}

/// The content of the other app, which it may only now put together.
struct Offer(IDataObject);

fn formats(kind: PayloadKind) -> Vec<u16> {
    // SAFETY: the names are valid strings.
    let named = |name| unsafe { RegisterClipboardFormatW(name) } as u16;
    match kind {
        PayloadKind::Files => vec![CF_HDROP.0],
        PayloadKind::Html => vec![named(w!("HTML Format"))],
        PayloadKind::Text => vec![CF_UNICODETEXT.0],
        PayloadKind::Image => vec![named(w!("PNG")), CF_DIB.0],
        _ => Vec::new(),
    }
}

fn request(format: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

impl Offer {
    fn has_format(&self, format: u16) -> bool {
        // SAFETY: the object lives as long as this holds on to it.
        unsafe { self.0.QueryGetData(&request(format)) == S_OK }
    }

    fn bytes(&self, format: u16) -> Option<Vec<u8>> {
        // SAFETY: the object fills in memory of the kind that was asked for,
        // which stays until it is released.
        unsafe {
            let mut medium = self.0.GetData(&request(format)).ok()?;
            let memory = medium.u.hGlobal;
            let start = GlobalLock(memory).cast::<u8>();
            let bytes = (!start.is_null())
                .then(|| std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec());
            // It reports an error when nothing else holds the lock.
            let _ = GlobalUnlock(memory);
            ReleaseStgMedium(&mut medium);
            bytes
        }
    }
}

impl PayloadOffer for Offer {
    fn has(&self, kind: PayloadKind) -> bool {
        // A file can come with the picture of its icon.
        let is_icon = kind == PayloadKind::Image && self.has_format(CF_HDROP.0);
        !is_icon
            && formats(kind)
                .into_iter()
                .any(|format| self.has_format(format))
    }

    fn read(&self, kind: PayloadKind) -> Option<DragPayload> {
        formats(kind).into_iter().find_map(|format| {
            let bytes = self.bytes(format)?;
            Some(match kind {
                PayloadKind::Text => DragPayload::Text(drag_formats::read_text(&bytes)),
                PayloadKind::Html => DragPayload::Html(drag_formats::read_html(&bytes)?),
                PayloadKind::Image if format == CF_DIB.0 => {
                    DragPayload::Image(drag_formats::read_bitmap(&bytes)?)
                }
                PayloadKind::Image => DragPayload::Image(ImageData::decode(&bytes)?),
                PayloadKind::Files => {
                    let paths = drag_formats::read_files(&bytes)?.into_iter();
                    let files = paths.map(|path| PathBuf::from(OsString::from_wide(&path)));
                    DragPayload::Files(files.map(FileHandle::from).collect())
                }
                _ => return None,
            })
        })
    }
}
