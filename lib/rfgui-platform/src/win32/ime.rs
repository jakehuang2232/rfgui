//! Input methods, through the interface that all of them know (IMM32).
use super::window::NativeWindow;
use crate::win32_composition::Composition;
use rfgui::host::WindowInput;
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, CPS_COMPLETE, GCS_COMPATTR,
    GCS_COMPCLAUSE, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IACE_CHILDREN, IACE_DEFAULT,
    IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmAssociateContextEx,
    ImmGetCompositionStringW, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow, NI_COMPOSITIONSTR, NOTIFY_IME_INDEX,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION,
};

#[derive(Default)]
pub(super) struct Ime {
    /// A text field has the focus.
    allowed: Cell<bool>,
    /// The host was told that a composition started, but not that it ended.
    active: Cell<bool>,
    /// There is text that is not final.
    composing: Cell<bool>,
    /// The caret of the text field, in physical pixels.
    caret: Cell<RECT>,
    /// Text that came from the end of a composition.
    ended_with: RefCell<Option<String>>,
}

impl Ime {
    pub(super) fn is_composing(&self) -> bool {
        self.composing.get()
    }
}

/// The input method of a window.
struct Context {
    window: HWND,
    handle: HIMC,
}

impl Context {
    fn of(window: HWND) -> Option<Self> {
        // SAFETY: it accepts any handle.
        let handle = unsafe { ImmGetContext(window) };
        (!handle.is_invalid()).then_some(Self { window, handle })
    }

    fn bytes(&self, what: IME_COMPOSITION_STRING) -> Vec<u8> {
        // SAFETY: the first call asks for the length of the buffer.
        unsafe {
            let length = ImmGetCompositionStringW(self.handle, what, None, 0).max(0);
            let mut bytes = vec![0u8; length as usize];
            let at = bytes.as_mut_ptr().cast();
            let length = ImmGetCompositionStringW(self.handle, what, Some(at), length as u32);
            bytes.truncate(length.max(0) as usize);
            bytes
        }
    }

    fn units(&self, what: IME_COMPOSITION_STRING) -> Vec<u16> {
        (self.bytes(what).chunks_exact(2))
            .map(|unit| u16::from_ne_bytes([unit[0], unit[1]]))
            .collect()
    }

    fn composition(&self) -> Composition {
        // SAFETY: this one is a number instead of a buffer.
        let caret = unsafe { ImmGetCompositionStringW(self.handle, GCS_CURSORPOS, None, 0) };
        let clauses = self.bytes(GCS_COMPCLAUSE);
        Composition {
            text: self.units(GCS_COMPSTR),
            caret: caret.max(0) as usize,
            attributes: self.bytes(GCS_COMPATTR),
            clauses: (clauses.chunks_exact(4))
                .map(|start| u32::from_ne_bytes([start[0], start[1], start[2], start[3]]))
                .collect(),
        }
    }

    fn result(&self) -> String {
        String::from_utf16_lossy(&self.units(GCS_RESULTSTR))
    }

    fn end(&self, how: NOTIFY_IME_INDEX) {
        // SAFETY: the handle is valid until it is released.
        let _ = unsafe { ImmNotifyIME(self.handle, NI_COMPOSITIONSTR, how, 0) };
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the handle came from this window.
        let _ = unsafe { ImmReleaseContext(self.window, self.handle) };
    }
}

impl NativeWindow {
    /// Keys only go to an input method while a text field has the focus.
    pub(super) fn set_up_ime(&self) {
        self.connect_ime(false);
    }

    fn connect_ime(&self, connect: bool) {
        let how = if connect { IACE_DEFAULT } else { IACE_CHILDREN };
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { ImmAssociateContextEx(self.native(), HIMC::default(), how) };
    }

    pub(super) fn set_ime_allowed(&self, allowed: bool) {
        if self.ime.allowed.get() == allowed {
            return;
        }
        if !allowed {
            // Before the input method loses the window.
            self.end_composition(CPS_CANCEL);
        }
        self.ime.allowed.set(allowed);
        self.connect_ime(allowed);
        self.composition_over();
    }

    /// Accept the text as it stands.
    pub(super) fn finish_composition(&self) {
        self.end_composition(CPS_COMPLETE);
    }

    /// The input method answers before this returns.
    fn end_composition(&self, how: NOTIFY_IME_INDEX) {
        if self.ime.composing.get()
            && let Some(context) = Context::of(self.native())
        {
            // Some would hand over the text of the last time.
            if how == CPS_CANCEL {
                self.ime.composing.set(false);
            }
            context.end(how);
        }
    }

    /// Where the input method places its candidate window, in logical pixels.
    pub(super) fn set_ime_caret(&self, x: f32, y: f32, width: f32, height: f32) {
        let pixels = |at: f32| (f64::from(at) * self.scale()).round() as i32;
        self.ime.caret.set(RECT {
            left: pixels(x),
            top: pixels(y),
            right: pixels(x + width),
            bottom: pixels(y + height),
        });
        self.place_candidates();
    }

    fn place_candidates(&self) {
        let Some(context) = Context::of(self.native()) else {
            return;
        };
        let area = self.ime.caret.get();
        let at = POINT {
            x: area.left,
            y: area.top,
        };
        // SAFETY: Windows copies both.
        unsafe {
            let beside = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: at,
                rcArea: area,
            };
            let _ = ImmSetCandidateWindow(context.handle, &beside);
            let from = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: at,
                rcArea: area,
            };
            let _ = ImmSetCompositionWindow(context.handle, &from);
        }
    }

    pub(super) fn receive_ime(
        &self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        match message {
            // The text field shows the composition itself.
            WM_IME_SETCONTEXT => {
                let shown = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
                return Some(self.default_answer(message, wparam, shown));
            }
            _ if !self.ime.allowed.get() => return None,
            WM_IME_STARTCOMPOSITION => {
                self.ime.ended_with.take();
                self.place_candidates();
                self.composition_started();
            }
            WM_IME_COMPOSITION => {
                let context = Context::of(self.native())?;
                self.composition_changed(&context, IME_COMPOSITION_STRING(lparam.0 as u32));
            }
            WM_IME_ENDCOMPOSITION => {
                // Korean input methods end it before they send the result.
                if self.ime.composing.get()
                    && let Some(context) = Context::of(self.native())
                {
                    let result = context.result();
                    self.commit(result.clone());
                    *self.ime.ended_with.borrow_mut() = Some(result);
                }
                self.composition_over();
                return None;
            }
            _ => return None,
        }
        // Windows would show the text once more, and type the result.
        Some(LRESULT(0))
    }

    fn composition_started(&self) {
        if !self.ime.active.replace(true) {
            self.push(WindowInput::ImeEnabled);
        }
    }

    fn composition_over(&self) {
        self.ime.composing.set(false);
        if self.ime.active.replace(false) {
            self.push(WindowInput::ImeDisabled);
        }
    }

    fn composition_changed(&self, context: &Context, what: IME_COMPOSITION_STRING) {
        let _hold = self.host().hold();
        let has = |part: IME_COMPOSITION_STRING| what.0 & part.0 != 0;
        // The user cleared it.
        if what.0 == 0 {
            return self.show_composition(Composition::default());
        }
        if has(GCS_RESULTSTR) {
            let result = context.result();
            // It may be the one that the end of the composition had already.
            if self.ime.ended_with.take().as_ref() != Some(&result) {
                self.commit(result);
            }
        }
        // The next composition can start with the same key.
        if has(GCS_COMPSTR) {
            self.composition_started();
            self.show_composition(context.composition());
        }
    }

    fn show_composition(&self, composition: Composition) {
        self.ime.composing.set(!composition.text.is_empty());
        self.push(WindowInput::ImePreedit(composition.preedit()));
    }

    fn commit(&self, text: String) {
        let _hold = self.host().hold();
        self.show_composition(Composition::default());
        if !text.is_empty() {
            self.push(WindowInput::ImeCommit(text));
        }
    }
}
