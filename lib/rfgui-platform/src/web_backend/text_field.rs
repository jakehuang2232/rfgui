//! The element of the page that takes text.
//!
//! Browsers let input methods compose, and phones show their keyboard, only for
//! an element that can be edited, which a canvas is not. While the app edits
//! text, an invisible field next to the canvas therefore has the focus of the
//! browser. For the app, that is the same as the canvas having it. The field
//! does not hold the text of the app.
use rfgui::platform::ImeCommand;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::spawn_local;
use web_sys::{Event, FocusEvent, HtmlCanvasElement, HtmlTextAreaElement, PointerEvent};
use winit::platform::web::WindowExtWebSys;
use winit::window::Window;

/// Keyboards do not report a deletion in an empty field.
const CONTENT: &str = " ";
/// A finger that moves further, in CSS pixels, scrolls and does not tap.
const TAP_DISTANCE: f32 = 10.;

type Listener = Closure<dyn FnMut(Event)>;

struct Finger {
    pointer: i32,
    start: (f32, f32),
}

pub(crate) struct TextField {
    canvas: HtmlCanvasElement,
    element: HtmlTextAreaElement,
    /// The app edits text.
    wanted: Cell<bool>,
    fingers: RefCell<Vec<Finger>>,
    /// Since the first finger came down, none has left its place.
    is_tap: Cell<bool>,
    is_composing: Cell<bool>,
    /// The text that the browser composes belongs to an earlier editor.
    is_stale: Cell<bool>,
    listeners: RefCell<Vec<Listener>>,
}

impl TextField {
    /// Has to follow the creation of the window, whose own listeners run in
    /// between those added here.
    pub(crate) fn new(
        canvas: &HtmlCanvasElement,
        window: &std::sync::Arc<Window>,
    ) -> Result<Rc<Self>, JsValue> {
        let document = canvas.owner_document().ok_or("missing canvas document")?;
        let element: HtmlTextAreaElement = document.create_element("textarea")?.unchecked_into();
        // Browsers on phones zoom in on a field with smaller text.
        element.set_attribute(
            "style",
            "position:absolute;left:0;top:0;width:1px;height:1px;margin:0;padding:0;border:0;\
             outline:none;resize:none;overflow:hidden;white-space:pre;font-size:16px;opacity:0;\
             caret-color:transparent;pointer-events:none",
        )?;
        // The field does not know the text around the caret, so there is
        // nothing for the keyboard to correct.
        for (name, value) in [
            ("tabindex", "-1"),
            ("autocomplete", "off"),
            ("autocorrect", "off"),
            ("autocapitalize", "off"),
            ("spellcheck", "false"),
        ] {
            element.set_attribute(name, value)?;
        }
        element.set_attribute("aria-hidden", "true")?;
        element.set_value(CONTENT);
        canvas.insert_adjacent_element("afterend", &element)?;
        let field = Rc::new(Self {
            canvas: canvas.clone(),
            element,
            wanted: Cell::new(false),
            fingers: RefCell::default(),
            is_tap: Cell::new(false),
            is_composing: Cell::new(false),
            is_stale: Cell::new(false),
            listeners: RefCell::default(),
        });
        field.follow_focus()?;
        field.follow_pointers(window)?;
        field.follow_composition()?;
        Ok(field)
    }

    pub(crate) fn element(&self) -> &HtmlTextAreaElement {
        &self.element
    }

    fn has_focus(&self) -> bool {
        is_active(&self.element)
    }

    /// Drop what the browser put in here once the app has it.
    pub(crate) fn clear(&self) {
        self.hold("");
    }

    /// Keep what the last key typed, which the browser may still replace. On
    /// macOS, for example, holding a letter offers it with accents.
    pub(crate) fn hold(&self, typed: &str) {
        let content = format!("{CONTENT}{typed}");
        let end = content.encode_utf16().count() as u32;
        self.element.set_value(&content);
        let _ = self.element.set_selection_range(end, end);
    }

    /// How many characters of [`Self::hold`] the text that comes now replaces.
    pub(crate) fn replaced(&self) -> usize {
        let at = |offset: Result<Option<u32>, JsValue>| offset.ok().flatten().unwrap_or(0) as usize;
        let start = at(self.element.selection_start()).max(CONTENT.len());
        let end = at(self.element.selection_end());
        let content: Vec<u16> = self.element.value().encode_utf16().collect();
        content
            .get(start..end)
            .map_or(0, |held| String::from_utf16_lossy(held).chars().count())
    }

    pub(crate) fn apply(self: &Rc<Self>, command: ImeCommand) {
        match command {
            ImeCommand::Enable => self.wanted.set(true),
            ImeCommand::Disable => {
                self.wanted.set(false);
                self.is_stale.set(self.is_composing.get());
            }
            ImeCommand::SetCursorRect(x, y, _, height) => return self.place(x, y, height),
            _ => return,
        }
        // Moving from one editor to another takes two commands, and the
        // viewport is busy until both are through.
        self.settle_later();
    }

    /// A microtask still counts as part of the click or key press.
    fn settle_later(self: &Rc<Self>) {
        let field = Rc::downgrade(self);
        spawn_local(async move {
            if let Some(field) = field.upgrade() {
                field.settle();
            }
        });
    }

    fn settle(&self) {
        // Losing the focus ends a composition.
        if self.has_focus() && (self.is_stale.take() || !self.wanted.get()) {
            let _ = self.canvas.focus();
        }
        // Whether a finger that is down taps or scrolls is still open.
        if self.wanted.get() && self.fingers.borrow().is_empty() && is_active(&self.canvas) {
            let _ = self.element.focus();
        }
    }

    /// Keep the field at the caret, which the browser scrolls into view next to
    /// the keyboard. It stays on the canvas so that the page does not grow.
    fn place(&self, x: f32, y: f32, height: f32) {
        let (width, bottom) = (self.canvas.client_width(), self.canvas.client_height());
        let height = height.clamp(1., bottom.max(1) as f32);
        let x = x.clamp(0., (width - 1).max(0) as f32) + self.canvas.offset_left() as f32;
        let y = y.clamp(0., (bottom as f32 - height).max(0.)) + self.canvas.offset_top() as f32;
        let style = self.element.style();
        for (name, value) in [("left", x), ("top", y), ("height", height)] {
            let _ = style.set_property(name, &format!("{value}px"));
        }
    }

    /// The window hears that the canvas has the focus while the field has it.
    fn follow_focus(self: &Rc<Self>) -> Result<(), JsValue> {
        self.listen(&self.canvas, "blur", true, |field, event| {
            if goes_to(event, &field.element) {
                event.stop_immediate_propagation();
            }
        })?;
        let weak = Rc::downgrade(self);
        self.listen(&self.canvas, "focus", false, move |field, event| {
            // The page, not the listener below. An editor may have the focus of
            // the app all along.
            if event.is_trusted()
                && field.wanted.get()
                && let Some(field) = weak.upgrade()
            {
                field.settle_later();
            }
        })?;
        self.listen(&self.element, "focus", false, |field, _| {
            field.clear();
            let _ = field.element.remove_attribute("aria-hidden");
            let _ = FocusEvent::new("focus").map(|event| field.canvas.dispatch_event(&event));
        })?;
        self.listen(&self.element, "blur", false, |field, event| {
            field.is_composing.set(false);
            let _ = field.element.set_attribute("aria-hidden", "true");
            if !goes_to(event, &field.canvas) {
                let _ = FocusEvent::new("blur").map(|event| field.canvas.dispatch_event(&event));
            }
        })
    }

    fn follow_pointers(self: &Rc<Self>, window: &std::sync::Arc<Window>) -> Result<(), JsValue> {
        let keeps_default = !window.prevent_default();
        let weak = std::sync::Arc::downgrade(window);
        self.listen(&self.canvas, "pointerdown", true, move |field, event| {
            let Some(pointer) = event.dyn_ref::<PointerEvent>() else {
                return;
            };
            if pointer.pointer_type() == "touch" {
                let mut fingers = field.fingers.borrow_mut();
                if fingers.is_empty() {
                    field.is_tap.set(true);
                }
                fingers.push(Finger {
                    pointer: pointer.pointer_id(),
                    start: position(pointer),
                });
            }
            if !field.has_focus() {
                return;
            }
            // The window would focus the canvas, which closes the keyboard.
            if let Some(window) = weak.upgrade() {
                event.prevent_default();
                window.set_prevent_default(false);
            }
            // The app itself ends a composition where the press asks for it.
            if !field.is_composing.get() {
                field.clear();
            }
        })?;
        let weak = std::sync::Arc::downgrade(window);
        self.listen(&self.canvas, "pointerdown", false, move |_, _| {
            if let Some(window) = weak.upgrade() {
                window.set_prevent_default(!keeps_default);
            }
        })?;
        self.listen(&self.canvas, "pointermove", true, |field, event| {
            let Some(pointer) = event.dyn_ref::<PointerEvent>() else {
                return;
            };
            let (x, y) = position(pointer);
            let moved = field.fingers.borrow().iter().any(|finger| {
                finger.pointer == pointer.pointer_id()
                    && (x - finger.start.0).hypot(y - finger.start.1) > TAP_DISTANCE
            });
            if moved {
                field.is_tap.set(false);
            }
        })?;
        for kind in ["pointerup", "pointercancel"] {
            self.listen(&self.canvas, kind, true, move |field, event| {
                let Some(pointer) = event.dyn_ref::<PointerEvent>() else {
                    return;
                };
                let id = pointer.pointer_id();
                field.fingers.borrow_mut().retain(|f| f.pointer != id);
                if kind == "pointercancel" {
                    field.is_tap.set(false);
                }
            })?;
        }
        // Follows `pointerup`, which the app has handled by now. Safari opens
        // the keyboard only from here. For a field that has the focus already,
        // this brings back a keyboard that the user has closed.
        self.listen(&self.canvas, "touchend", false, |field, event| {
            if field.wanted.get() && field.is_tap.get() && field.fingers.borrow().is_empty() {
                // A mouse press made up from the tap would focus the canvas.
                event.prevent_default();
                let _ = field.element.focus();
            }
        })
    }

    fn follow_composition(self: &Rc<Self>) -> Result<(), JsValue> {
        self.listen(&self.element, "compositionstart", true, |field, _| {
            field.is_composing.set(true);
        })?;
        self.listen(&self.element, "compositionend", true, |field, _| {
            field.is_composing.set(false);
            field.clear();
        })?;
        // Some browsers put the text in only after the composition has ended.
        self.listen(&self.element, "input", false, |field, _| {
            if !field.is_composing.get() {
                field.clear();
            }
        })
    }

    fn listen(
        self: &Rc<Self>,
        target: &web_sys::EventTarget,
        kind: &str,
        capture: bool,
        call: impl Fn(&Self, &Event) + 'static,
    ) -> Result<(), JsValue> {
        let field = Rc::downgrade(self);
        let listener = Listener::new(move |event: Event| {
            if let Some(field) = field.upgrade() {
                call(&field, &event);
            }
        });
        target.add_event_listener_with_callback_and_bool(
            kind,
            listener.as_ref().unchecked_ref(),
            capture,
        )?;
        self.listeners.borrow_mut().push(listener);
        Ok(())
    }
}

fn is_active(element: &web_sys::Element) -> bool {
    let document = element.owner_document();
    document
        .and_then(|document| document.active_element())
        .is_some_and(|active| &active == element)
}

fn goes_to(event: &Event, element: &web_sys::EventTarget) -> bool {
    event
        .dyn_ref::<FocusEvent>()
        .and_then(FocusEvent::related_target)
        .is_some_and(|target| &target == element)
}

fn position(pointer: &PointerEvent) -> (f32, f32) {
    (pointer.client_x() as f32, pointer.client_y() as f32)
}
