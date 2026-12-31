//! Wasm runner that mirrors `winit_runner` for browser hosts.
//!
//! winit on wasm uses the same `ApplicationHandler` shape as native, so
//! the bulk of the event-translation logic is identical. The
//! differences this file owns:
//!
//! 1. Viewport setup is unavoidably async on wasm (wgpu adapter +
//!    surface). We use `wasm_bindgen_futures::spawn_local` and connect the
//!    viewport to its `WindowHost` after `resumed` has returned.
//! 2. There is no `arboard`; browser copy/cut/paste goes through DOM
//!    clipboard events. See `web_backend::clipboard` for anything else.
//! 3. winit has no input methods here, and browsers give a canvas none. See
//!    `web_backend::text_field`.
//!
//! The page has a canvas, see `WindowConfigWeb::canvas`; we
//! pass it to winit via `WindowAttributesExtWebSys::with_canvas` so
//! winit and our scene paint into the same canvas the bootstrap script
//! sized.

#![cfg(target_arch = "wasm32")]

use crate::web_backend::text_field::TextField;
use crate::web_backend::{
    PlatformWeb, WindowConfigWeb, clipboard, drop, load_browser_fonts, load_web_font_from_url,
};
use crate::winit_key_map::{physical_key_to_rf, winit_modifiers_to_rf};
use rfgui::app::{App, AppEvent, WindowRelation};
use rfgui::host::{WindowHost, WindowInput, Windows};
use rfgui::platform::{
    Key, Modifiers, PlatformImePreedit, PlatformIncomingDrag, PlatformKeyEvent,
    PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind,
};
use rfgui::time::{Duration, Instant};
use rfgui::ui::{DefaultShortcut, DragPayload, next_timer_deadline};
use rfgui::view::viewport::{SurfaceFormatPreference, Viewport};
use rfgui::view::{set_default_font_families, set_emoji_font_family};
use smol_str::SmolStr;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{
    ClipboardEvent, CompositionEvent, EventTarget, HtmlCanvasElement, InputEvent, KeyboardEvent,
    window,
};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton as WinitMouseButton, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys, WindowExtWebSys};
use winit::window::{Window, WindowId};

/// Spawn the rfgui `App` on the browser event loop.
///
/// Non-blocking — winit's wasm backend hooks into the JS event loop
/// rather than running its own. `console_error_panic_hook` is installed
/// so Rust panics surface as a readable JS error.
pub fn run<A: App + 'static>(app: A, config: impl Into<WindowConfigWeb>) {
    console_error_panic_hook::set_once();
    let event_loop = EventLoop::new().expect("failed to create winit event loop");
    event_loop.set_control_flow(ControlFlow::Wait);
    let runner = Runner::new(Box::new(app), config.into());
    event_loop.spawn_app(runner);
}

#[derive(Clone, Copy)]
struct TouchStamp {
    pointer: u64,
    phase: TouchPhase,
    time: Instant,
}

struct Runner {
    /// Holds the App until the Viewport is created, then `None`.
    pending_app: Option<Box<dyn App>>,
    config: WindowConfigWeb,
    window: Option<Arc<Window>>,
    /// Has no viewport until the browser hands out a graphics device.
    host: Rc<WindowHost>,
    /// The page has only the one.
    windows: Windows<()>,
    /// The canvas is out of sight.
    occluded: bool,
    last_mouse_logical: Option<(f32, f32)>,
    touch: crate::winit_touch::TouchDevices,
    touch_stamp: Rc<Cell<Option<TouchStamp>>>,
    text_field: Option<Rc<TextField>>,
    boot_overlay_hidden: bool,
    resize_listener: Option<wasm_bindgen::closure::Closure<dyn FnMut()>>,
    dom_input_listeners: Vec<wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>>,
}

impl Runner {
    fn new(app: Box<dyn App>, config: WindowConfigWeb) -> Self {
        let host = WindowHost::new(WindowRelation::Independent, None);
        let windows = Windows::default();
        windows.add(host.clone(), ());
        Self {
            pending_app: Some(app),
            config,
            window: None,
            host,
            windows,
            occluded: false,
            last_mouse_logical: None,
            touch: Default::default(),
            touch_stamp: Default::default(),
            text_field: None,
            boot_overlay_hidden: false,
            resize_listener: None,
            dom_input_listeners: Vec::new(),
        }
    }

    fn create_viewport(&mut self, window: Arc<Window>) {
        let Some(app) = self.pending_app.take() else {
            return;
        };
        let host = self.host.clone();
        let canvas = self.config.canvas.clone();
        let clear_color = self.config.app.clear_color;
        let wheel = self.config.app.wheel;
        let colors = self.config.app.colors;
        let text_field = self.text_field.clone();
        sync_canvas_size(&canvas, &window);
        spawn_local(async move {
            let loaded_from_manifest = load_declared_font_urls().await;
            let loaded_from_browser = load_browser_fonts().await.unwrap_or(0);
            if loaded_from_manifest + loaded_from_browser > 0 {
                set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
                set_emoji_font_family("Noto Color Emoji");
            }

            let mut platform = PlatformWeb::new(window.clone());
            if let Some(field) = text_field {
                platform.set_text_field(field);
            }
            let mut viewport = Viewport::with_platform(platform);
            viewport.set_wheel_config(wheel);
            viewport.set_color_config(colors);
            viewport.set_focus_boundary(rfgui::view::FocusBoundary::Release);
            viewport.set_app(app);
            viewport.set_msaa_sample_count(1);
            viewport.set_surface_format_preference(SurfaceFormatPreference::PreferSrgb);
            if let Some(color) = clear_color {
                viewport.set_clear_color(Box::new(color));
            }
            attach(&mut viewport, &window, &canvas).await;
            viewport.set_host_focus(window.has_focus());
            let lost = {
                let (host, window) = (Rc::downgrade(&host), window.clone());
                // The browser takes a while to come up with another device.
                move |_: &mut Viewport| {
                    let (host, window, canvas) = (host.clone(), window.clone(), canvas.clone());
                    spawn_local(async move {
                        let Some(host) = host.upgrade() else { return };
                        host.with_viewport_async(async |viewport| {
                            attach(viewport, &window, &canvas).await;
                        })
                        .await;
                        window.request_redraw();
                    });
                }
            };
            host.connect(viewport, lost);
            window.request_redraw();
        });
    }

    fn install_resize_listener(&mut self, window: Arc<Window>) {
        let Some(web_window) = web_sys::window() else {
            return;
        };
        let host = self.host.clone();
        let canvas = self.config.canvas.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move || {
            let (size, scale) = sync_canvas_size(&canvas, &window);
            host.with_viewport(|viewport| {
                viewport.set_scale_factor(scale);
                viewport.set_size(size.0, size.1);
            });
            window.request_redraw();
        }) as Box<dyn FnMut()>);
        let _ =
            web_window.add_event_listener_with_callback("resize", closure.as_ref().unchecked_ref());
        self.resize_listener = Some(closure);
    }

    fn install_dom_input_listeners(&mut self, canvas: &HtmlCanvasElement, window: &Arc<Window>) {
        self.install_touch_clock(canvas);
        self.install_key_listener(canvas);
        self.install_clipboard_listeners(canvas);
        let field = TextField::new(canvas, window).expect("add a text field to the page");
        self.install_field_listeners(&field, canvas);
        self.install_clipboard_listeners(field.element());
        self.install_composition_listeners(field.element());
        self.text_field = Some(field);
        for kind in ["dragenter", "dragover", "dragleave", "drop"] {
            self.install_drag_listener(canvas, kind);
        }
        self.install_leave_listener();
    }

    fn install_clipboard_listeners(&mut self, target: &EventTarget) {
        self.install_clipboard_listener(target, "copy");
        self.install_clipboard_listener(target, "cut");
        self.install_paste_listener(target);
    }

    fn install_drag_listener(&mut self, canvas: &HtmlCanvasElement, kind: &'static str) {
        let host = self.host.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
            let Ok(event) = event.dyn_into::<web_sys::DragEvent>() else {
                return;
            };
            let Some(native) = event.data_transfer() else {
                return;
            };
            // The browser would leave the page and show a file or a link.
            event.prevent_default();
            let position = (event.offset_x() as f32, event.offset_y() as f32);
            let data = drop::transfer(native.clone(), kind == "drop");
            let drag = match kind {
                "dragleave" => PlatformIncomingDrag::Leave,
                "drop" => PlatformIncomingDrag::Drop { position, data },
                _ => PlatformIncomingDrag::Over { position, data },
            };
            host.push(WindowInput::IncomingDrag(drag));
            native.set_drop_effect(drop::effect_name(host.drop_effect()));
        })
            as Box<dyn FnMut(web_sys::Event)>);
        let _ = canvas.add_event_listener_with_callback(kind, closure.as_ref().unchecked_ref());
        self.dom_input_listeners.push(closure);
    }

    /// The browser asks the user when the app wants to stay.
    fn install_leave_listener(&mut self) {
        let Some(page) = window() else { return };
        let host = self.host.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
            if host.with_viewport(Viewport::app_should_close) == Some(false) {
                event.prevent_default();
            }
        })
            as Box<dyn FnMut(web_sys::Event)>);
        let _ =
            page.add_event_listener_with_callback("beforeunload", closure.as_ref().unchecked_ref());
        self.dom_input_listeners.push(closure);
    }

    // winit delivers each coalesced position but drops the DOM timestamp.
    // Observe the batch in capture phase. Leave all input routing to winit.
    fn install_touch_clock(&mut self, canvas: &HtmlCanvasElement) {
        let Some(clock) = window().and_then(|w| w.performance()) else {
            return;
        };
        for (kind, phase) in [
            ("pointerdown", TouchPhase::Started),
            ("pointermove", TouchPhase::Moved),
            ("pointerup", TouchPhase::Ended),
            ("pointercancel", TouchPhase::Cancelled),
        ] {
            let stamp = self.touch_stamp.clone();
            let clock = clock.clone();
            let listener =
                wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
                    stamp.set(None);
                    let Some(pointer) = event.dyn_ref::<web_sys::PointerEvent>() else {
                        return;
                    };
                    if pointer.pointer_type() != "touch" {
                        return;
                    }
                    let age_ms = clock.now() - event.time_stamp();
                    if let Ok(age) = Duration::try_from_secs_f64(age_ms / 1000.)
                        && let Some(time) = Instant::now().checked_sub(age)
                    {
                        stamp.set(Some(TouchStamp {
                            pointer: pointer.pointer_id() as u64,
                            phase,
                            time,
                        }));
                    }
                })
                    as Box<dyn FnMut(web_sys::Event)>);
            canvas
                .add_event_listener_with_callback_and_bool(
                    kind,
                    listener.as_ref().unchecked_ref(),
                    true,
                )
                .expect("observe canvas touch timestamp");
            self.dom_input_listeners.push(listener);
        }
    }

    // Winit cancels every keydown before handing the key to the runner.
    // Route Tab and registered commands once, ahead of that listener.
    // Unmatched keys still take the winit path, including text entry.
    fn install_key_listener(&mut self, canvas: &HtmlCanvasElement) {
        // Do not deliver an orphaned release when the page owned keydown.
        let blocked = Rc::new(RefCell::new(std::collections::HashSet::<String>::new()));
        let released = blocked.clone();
        let up = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
            if let Some(key) = event.dyn_ref::<KeyboardEvent>()
                && released.borrow_mut().remove(&key.code())
            {
                event.stop_immediate_propagation();
            }
        }) as Box<dyn FnMut(web_sys::Event)>);
        canvas
            .add_event_listener_with_callback_and_bool("keyup", up.as_ref().unchecked_ref(), true)
            .expect("install canvas key release filter");
        self.dom_input_listeners.push(up);
        let host = self.host.clone();
        let listener =
            wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
                let Some(key) = event.dyn_ref::<KeyboardEvent>() else {
                    return;
                };
                if !key.repeat() {
                    blocked.borrow_mut().remove(&key.code());
                }
                if event.default_prevented() || blocked.borrow().contains(&key.code()) {
                    blocked.borrow_mut().insert(key.code());
                    event.stop_immediate_propagation();
                    return;
                }
                let tab = key.key() == "Tab";
                let physical = if tab {
                    Key::Tab
                } else {
                    physical_key_to_rf(
                        &winit::keyboard::PhysicalKey::from_key_code_attribute_value(&key.code()),
                    )
                };
                let modifiers = key_modifiers(key);
                let Some((has_focus, has_shortcut, is_composing)) =
                    host.with_viewport(|viewport| {
                        (
                            viewport.has_host_focus(),
                            viewport.has_shortcut(physical, modifiers),
                            viewport.is_ime_composing(),
                        )
                    })
                else {
                    return;
                };
                if tab && !has_focus {
                    blocked.borrow_mut().insert(key.code());
                    event.stop_immediate_propagation();
                    return;
                }
                if !has_focus || (!tab && !key.get_modifier_state("AltGraph") && !has_shortcut) {
                    return;
                }
                event.stop_immediate_propagation();
                host.push(WindowInput::Modifiers(modifiers));
                let is_composing = is_composing || key.is_composing();
                let input = PlatformKeyEvent {
                    key: physical,
                    characters: (!tab
                        && key.key().chars().count() == 1
                        && (!key.ctrl_key()
                            || !key.alt_key()
                            || key.get_modifier_state("AltGraph")))
                    .then(|| SmolStr::new(key.key())),
                    modifiers,
                    repeat: key.repeat(),
                    is_composing,
                    pressed: true,
                    timestamp: rfgui::time::Instant::now(),
                };
                let text =
                    crate::winit_keyboard::typed_text(&input, key.get_modifier_state("AltGraph"))
                        .map(SmolStr::new);
                let is_used = host.offer_key(|| {
                    host.push(WindowInput::Key { event: input, text });
                });
                if !tab || is_composing || is_used {
                    event.prevent_default();
                } else if tab
                    && !modifiers.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::META)
                {
                    leave_canvas(&host);
                }
            }) as Box<dyn FnMut(web_sys::Event)>);
        canvas
            .add_event_listener_with_callback_and_bool(
                "keydown",
                listener.as_ref().unchecked_ref(),
                true,
            )
            .expect("install canvas key handler");
        self.dom_input_listeners.push(listener);
    }

    /// The keyboard of the text field. A key that types leaves the text to the
    /// browser, which knows the layout and the suggestions of the keyboard.
    fn install_field_listeners(&mut self, field: &Rc<TextField>, canvas: &HtmlCanvasElement) {
        // A press that waits for its text.
        let typing = Rc::new(RefCell::new(None::<PlatformKeyEvent>));
        let mut listen = |kind: &str, call: Box<dyn FnMut(web_sys::Event)>| {
            let listener = wasm_bindgen::closure::Closure::wrap(call);
            field
                .element()
                .add_event_listener_with_callback(kind, listener.as_ref().unchecked_ref())
                .expect("listen to the text field");
            self.dom_input_listeners.push(listener);
        };
        {
            let (host, typing, canvas) = (self.host.clone(), typing.clone(), canvas.clone());
            let weak = Rc::downgrade(field);
            let prevents_default = self.config.prevent_default;
            listen(
                "keydown",
                Box::new(move |event| {
                    typing.take();
                    let Some(key) = event.dyn_ref::<KeyboardEvent>() else {
                        return;
                    };
                    if event.default_prevented() || belongs_to_keyboard(key) {
                        return;
                    }
                    let input = field_key(key, true);
                    let held = input.modifiers;
                    let (has_shortcut, uses_clipboard) = host
                        .with_viewport(|viewport| {
                            (
                                viewport.has_shortcut(input.key, held),
                                uses_clipboard(viewport.default_shortcut(), input.key, held),
                            )
                        })
                        .unwrap_or_default();
                    host.push(WindowInput::Modifiers(held));
                    if input.characters.is_some()
                        && !has_shortcut
                        && crate::winit_keyboard::types_text(
                            held,
                            key.get_modifier_state("AltGraph"),
                        )
                    {
                        typing.replace(Some(input));
                        return;
                    }
                    if let Some(field) = weak.upgrade() {
                        field.clear();
                    }
                    let is_tab = input.key == Key::Tab;
                    let is_named = input.characters.is_none();
                    let is_used = host.offer_key(|| {
                        host.push(WindowInput::Key {
                            event: input,
                            text: None,
                        });
                    });
                    if is_tab
                        && !is_used
                        && !held.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::META)
                    {
                        // The page goes on from the canvas, in either direction.
                        leave_canvas(&host);
                        let _ = canvas.focus();
                    } else if is_used || is_named || (prevents_default && !uses_clipboard) {
                        // The field itself has nothing to edit. The browser
                        // answers the keys of the clipboard with its events.
                        event.prevent_default();
                    }
                }),
            );
        }
        {
            let (host, typing) = (self.host.clone(), typing.clone());
            listen(
                "keyup",
                Box::new(move |event| {
                    // A press without a text, such as one that the keyboard kept.
                    if let Some(event) = typing.take() {
                        host.push(WindowInput::Key { event, text: None });
                    }
                    let Some(key) = event.dyn_ref::<KeyboardEvent>() else {
                        return;
                    };
                    if belongs_to_keyboard(key) {
                        return;
                    }
                    let event = field_key(key, false);
                    host.push(WindowInput::Modifiers(event.modifiers));
                    host.push(WindowInput::Key { event, text: None });
                }),
            );
        }
        let (host, weak) = (self.host.clone(), Rc::downgrade(field));
        listen(
            "beforeinput",
            Box::new(move |event| {
                let (Some(input), Some(field)) = (event.dyn_ref::<InputEvent>(), weak.upgrade())
                else {
                    return;
                };
                let kind = input.input_type();
                // The composition events report it.
                if input.is_composing() || kind.contains("Composition") {
                    typing.take();
                    return;
                }
                event.prevent_default();
                let text = input.data().or_else(|| {
                    let data = input.data_transfer()?;
                    data.get_data("text/plain").ok()
                });
                match (kind.as_str(), text) {
                    ("insertLineBreak" | "insertParagraph", _) => press(&host, Key::Enter),
                    ("insertText", Some(text)) if text == "\n" => press(&host, Key::Enter),
                    ("insertText" | "insertReplacementText", Some(text)) => {
                        for _ in 0..field.replaced() {
                            press(&host, Key::Backspace);
                        }
                        let Some(event) = typing.take() else {
                            field.clear();
                            host.with_viewport(|viewport| {
                                if let Some(session) = viewport.begin_ime_session() {
                                    viewport.finish_ime_session(&session, text);
                                }
                                viewport.flush_platform();
                            });
                            return;
                        };
                        field.hold(&text);
                        host.push(WindowInput::Key {
                            event,
                            text: Some(text.into()),
                        });
                    }
                    (kind, _) if kind.starts_with("delete") && kind.ends_with("Backward") => {
                        press(&host, Key::Backspace);
                    }
                    (kind, _) if kind.starts_with("delete") && kind.ends_with("Forward") => {
                        press(&host, Key::Delete);
                    }
                    _ => {}
                }
            }),
        );
    }

    fn install_clipboard_listener(&mut self, target: &EventTarget, event_name: &'static str) {
        let host = self.host.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
            let Ok(event) = event.dyn_into::<ClipboardEvent>() else {
                return;
            };
            let Some(data) = event.clipboard_data() else {
                return;
            };
            fn platform(viewport: &mut Viewport) -> &mut PlatformWeb {
                (viewport.platform_mut()).expect("the platform it was created with")
            }
            let copied = host.with_viewport(|viewport| {
                // Only what this very event writes may go into it.
                viewport.flush_platform();
                platform(viewport).lend_clipboard();
                let handled = match event_name {
                    "copy" => viewport.dispatch_copy_event(),
                    "cut" => viewport.dispatch_cut_event(),
                    _ => false,
                };
                viewport.flush_platform();
                (handled, platform(viewport).take_back_clipboard())
            });
            let Some((handled, items)) = copied else {
                return;
            };
            clipboard::fill(&data, &items);
            if handled || !items.is_empty() {
                event.prevent_default();
            }
        })
            as Box<dyn FnMut(web_sys::Event)>);
        let _ =
            target.add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref());
        self.dom_input_listeners.push(closure);
    }

    fn install_paste_listener(&mut self, target: &EventTarget) {
        let host = self.host.clone();
        let closure = wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
            let Ok(event) = event.dyn_into::<ClipboardEvent>() else {
                return;
            };
            let Some(data) = event.clipboard_data() else {
                return;
            };
            let (mut items, picture) = clipboard::pasted(&data);
            let host = host.clone();
            let paste = move |items: Vec<DragPayload>| {
                let handled = host.with_viewport(|viewport| {
                    let handled = !items.is_empty() && viewport.dispatch_paste_event(items);
                    viewport.flush_platform();
                    handled
                });
                handled.unwrap_or(false)
            };
            if let Some(picture) = picture {
                event.prevent_default();
                spawn_local(async move {
                    let picture = clipboard::read_picture(picture).await;
                    items.extend(picture.map(DragPayload::Image));
                    paste(items);
                });
            } else if paste(items) {
                event.prevent_default();
            }
        })
            as Box<dyn FnMut(web_sys::Event)>);
        let _ = target.add_event_listener_with_callback("paste", closure.as_ref().unchecked_ref());
        self.dom_input_listeners.push(closure);
    }

    fn install_composition_listeners(&mut self, target: &EventTarget) {
        let session = Rc::new(RefCell::new(None));
        for kind in ["compositionstart", "compositionupdate", "compositionend"] {
            let host = self.host.clone();
            let session = session.clone();
            let listener =
                wasm_bindgen::closure::Closure::wrap(Box::new(move |event: web_sys::Event| {
                    let Ok(event) = event.dyn_into::<CompositionEvent>() else {
                        return;
                    };
                    let text = event.data().unwrap_or_default();
                    host.with_viewport(|viewport| {
                        if kind == "compositionstart" {
                            *session.borrow_mut() = viewport.begin_ime_session();
                            if session.borrow().is_some() {
                                viewport.dispatch_ime_enabled_event();
                            }
                        }
                        if kind == "compositionend" {
                            if let Some(token) = session.borrow_mut().take() {
                                viewport.finish_ime_session(&token, text);
                            }
                        } else if let Some(token) = session.borrow().as_ref()
                            && (kind != "compositionstart" || !text.is_empty())
                        {
                            viewport.dispatch_ime_preedit_for_session(
                                token,
                                &PlatformImePreedit {
                                    text,
                                    cursor_start: None,
                                    cursor_end: None,
                                    selection_start: None,
                                    selection_end: None,
                                    attributes: Vec::new(),
                                },
                            );
                        }
                        viewport.flush_platform();
                    });
                })
                    as Box<dyn FnMut(web_sys::Event)>);
            target
                .add_event_listener_with_callback(kind, listener.as_ref().unchecked_ref())
                .expect("install composition listener");
            self.dom_input_listeners.push(listener);
        }
    }

    fn render(&mut self) {
        self.host.render();
        if self.host.needs_frame() {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        } else if !self.boot_overlay_hidden
            && self.host.with_viewport(|viewport| viewport.has_surface()) == Some(true)
        {
            hide_boot_overlay();
            self.boot_overlay_hidden = true;
        }
    }

    fn mouse(&self, kind: PlatformPointerEventKind) {
        self.host.push(PlatformPointerEvent::mouse(kind));
    }

    /// Ask the viewport. While there is none, the answer is the default.
    fn ask<R: Default>(&self, question: impl FnOnce(&Viewport) -> R) -> R {
        (self.host)
            .with_viewport(|viewport| question(viewport))
            .unwrap_or_default()
    }
}

impl ApplicationHandler for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let canvas = lookup_app_canvas(&self.config.canvas);
        let mut attrs = Window::default_attributes()
            .with_title(&self.config.app.title)
            .with_transparent(self.config.app.transparent);
        attrs = attrs
            .with_canvas(canvas.clone())
            .with_prevent_default(self.config.prevent_default);
        if canvas.is_none() {
            attrs = attrs.with_append(true);
        }
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create winit window"),
        );
        if let Some(canvas) = canvas.or_else(|| window.canvas()) {
            // Let the engine own direct manipulation only inside its canvas.
            let _ = canvas.style().set_property("touch-action", "none");
            self.install_dom_input_listeners(&canvas, &window);
        }
        self.window = Some(window.clone());
        self.create_viewport(window.clone());
        self.install_resize_listener(window);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let scale = window.scale_factor();
        match event {
            WindowEvent::CloseRequested => {
                self.windows.shutdown();
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.host.push(AppEvent::Resized {
                    width: size.width,
                    height: size.height,
                    scale: scale as f32,
                });
                let mode = crate::winit_window::mode(&window);
                self.host.push(AppEvent::WindowModeChanged(mode));
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.host.push(AppEvent::ScaleFactorChanged {
                    scale: scale_factor as f32,
                    suggested_size: None,
                });
            }
            WindowEvent::Touch(touch) => {
                let timestamp = (self.touch_stamp.get())
                    .filter(|s| s.pointer == touch.id && s.phase == touch.phase)
                    .map_or_else(Instant::now, |s| s.time);
                if let Some(contact) = self.touch.contact(touch, scale, timestamp) {
                    self.host.push(WindowInput::Contact(contact));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = position.to_logical::<f32>(scale).into();
                self.last_mouse_logical = Some((x, y));
                self.mouse(PlatformPointerEventKind::Move { x, y });
            }
            WindowEvent::CursorLeft { .. } => {
                self.last_mouse_logical = None;
                self.host.push(WindowInput::PointerLeft);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let Some(mapped) = winit_button_to_platform(button) else {
                    return;
                };
                self.mouse(match state {
                    ElementState::Pressed => PlatformPointerEventKind::Down(mapped),
                    ElementState::Released => PlatformPointerEventKind::Up(mapped),
                });
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if let Some(position) = self.last_mouse_logical {
                    let modifiers = self.ask(|viewport| viewport.modifiers());
                    let event = crate::winit_wheel::event(delta, phase, position, scale, modifiers);
                    self.host.push(WindowInput::Wheel(event));
                }
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.touch = Default::default();
                    self.touch_stamp.set(None);
                }
                self.host.push(AppEvent::HostFocus(focused));
            }
            WindowEvent::ModifiersChanged(mods) => {
                let modifiers = winit_modifiers_to_rf(mods.state());
                self.host.push(WindowInput::Modifiers(modifiers));
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let (modifiers, is_composing) =
                    self.ask(|viewport| (viewport.modifiers(), viewport.is_ime_composing()));
                let input = crate::winit_keyboard::input(event, modifiers, is_composing);
                self.host.push(input);
            }
            WindowEvent::Ime(ime) => self.host.push(crate::winit_ime::input(ime)),
            // The canvas is scrolled away, or the page is in the background.
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                self.host.push(AppEvent::Occluded(occluded));
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested if !self.occluded => self.render(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.windows.run_timers();
        // Browser event loops drive themselves via requestAnimationFrame
        // when the viewport requests another redraw, so we never hold the
        // loop in a tight `Poll`. winit's wasm backend treats `Wait` as
        // "yield to the JS scheduler"; the queued `RedrawRequested` will
        // dispatch on the next animation frame regardless of the
        // ControlFlow setting we choose here.
        match next_timer_deadline() {
            Some(deadline) => event_loop.set_control_flow(ControlFlow::WaitUntil(deadline)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Tab at the boundary of the canvas leaves the form. A later Shift+Tab should
/// enter from the opposite end.
fn leave_canvas(host: &WindowHost) {
    host.with_viewport(|viewport| {
        viewport.set_focused_node_id(None);
        viewport.flush_platform();
    });
}

fn key_modifiers(key: &KeyboardEvent) -> Modifiers {
    let mut modifiers = Modifiers::empty();
    modifiers.set(Modifiers::SHIFT, key.shift_key());
    modifiers.set(Modifiers::CTRL, key.ctrl_key());
    modifiers.set(Modifiers::ALT, key.alt_key());
    modifiers.set(Modifiers::META, key.meta_key());
    modifiers
}

fn uses_clipboard(keys: &DefaultShortcut, key: Key, held: Modifiers) -> bool {
    [&keys.copy, &keys.cut, &keys.paste]
        .into_iter()
        .flatten()
        .any(|shortcut| shortcut.matches(key, held, keys.primary))
}

/// An on-screen keyboard or an input method makes something else of the key and
/// reports only the outcome. 229 is what browsers send for such keys.
fn belongs_to_keyboard(key: &KeyboardEvent) -> bool {
    let name = key.key();
    key.is_composing()
        || key.key_code() == 229
        || matches!(name.as_str(), "Process" | "Unidentified" | "Dead")
}

fn field_key(key: &KeyboardEvent, pressed: bool) -> PlatformKeyEvent {
    use winit::keyboard::PhysicalKey;
    let name = key.key();
    // On-screen keyboards have no physical keys. Those that type nothing have
    // mostly the same names.
    let code = Some(key.code()).filter(|code| !code.is_empty() && code != "Unidentified");
    let code = code.unwrap_or_else(|| name.clone());
    PlatformKeyEvent {
        key: physical_key_to_rf(&PhysicalKey::from_key_code_attribute_value(&code)),
        characters: (name.chars().count() == 1).then(|| SmolStr::new(&name)),
        modifiers: key_modifiers(key),
        repeat: key.repeat(),
        is_composing: false,
        pressed,
        timestamp: Instant::now(),
    }
}

fn press(host: &WindowHost, key: Key) {
    for pressed in [true, false] {
        let event = PlatformKeyEvent {
            key,
            characters: None,
            modifiers: Modifiers::empty(),
            repeat: false,
            is_composing: false,
            pressed,
            timestamp: Instant::now(),
        };
        host.push(WindowInput::Key { event, text: None });
    }
}

async fn attach(viewport: &mut Viewport, window: &Arc<Window>, canvas: &str) {
    let resize = |viewport: &mut Viewport| {
        let (size, scale) = sync_canvas_size(canvas, window);
        viewport.set_scale_factor(scale);
        viewport.set_size(size.0, size.1);
    };
    resize(viewport);
    viewport.attach(window.clone()).await;
    // The page may have changed meanwhile.
    resize(viewport);
}

async fn load_declared_font_urls() -> usize {
    let Some(window) = web_sys::window() else {
        return 0;
    };
    let Ok(value) = js_sys::Reflect::get(&window, &"__RFGUI_FONT_URLS__".into()) else {
        return 0;
    };
    if value.is_null() || value.is_undefined() {
        return 0;
    }
    let urls = js_sys::Array::from(&value);
    let mut loaded = 0usize;
    for url in urls.iter() {
        let Some(url) = url.as_string() else {
            continue;
        };
        if matches!(load_web_font_from_url(&url).await, Ok(true)) {
            loaded += 1;
        }
    }
    loaded
}

fn lookup_app_canvas(id: &str) -> Option<HtmlCanvasElement> {
    use wasm_bindgen::JsCast;
    let document = window()?.document()?;
    let element = document.get_element_by_id(id)?;
    element.dyn_into::<HtmlCanvasElement>().ok()
}

/// Read the canvas's CSS box, multiply by the device pixel ratio, and write
/// the result back into `canvas.width` / `canvas.height` so the wgpu surface
/// is configured at the same physical resolution the browser is composing.
/// Returns `(physical_size, scale_factor)` for the caller to push into the
/// viewport.
fn sync_canvas_size(canvas: &str, window: &Window) -> ((u32, u32), f32) {
    let fallback_scale = window.scale_factor() as f32;
    let Some(canvas) = lookup_app_canvas(canvas) else {
        return ((1, 1), fallback_scale);
    };
    let dpr = web_sys::window()
        .map(|w| w.device_pixel_ratio() as f32)
        .filter(|v| *v > 0.0)
        .unwrap_or(fallback_scale);
    let client_w = canvas.client_width().max(1) as f32;
    let client_h = canvas.client_height().max(1) as f32;
    let physical_w = (client_w * dpr).round().max(1.0) as u32;
    let physical_h = (client_h * dpr).round().max(1.0) as u32;
    if canvas.width() != physical_w {
        canvas.set_width(physical_w);
    }
    if canvas.height() != physical_h {
        canvas.set_height(physical_h);
    }
    ((physical_w, physical_h), dpr)
}

fn hide_boot_overlay() {
    let Some(win) = window() else { return };
    let boot = match js_sys::Reflect::get(&win, &wasm_bindgen::JsValue::from_str("__RFGUI_BOOT__"))
    {
        Ok(v) if !v.is_undefined() && !v.is_null() => v,
        _ => return,
    };
    let func =
        match js_sys::Reflect::get(&boot, &wasm_bindgen::JsValue::from_str("hideBootOverlay")) {
            Ok(v) => v,
            Err(_) => return,
        };
    if let Ok(func) = func.dyn_into::<js_sys::Function>() {
        let _ = func.call0(&boot);
    }
}

fn winit_button_to_platform(button: WinitMouseButton) -> Option<PlatformPointerButton> {
    Some(match button {
        WinitMouseButton::Left => PlatformPointerButton::Left,
        WinitMouseButton::Right => PlatformPointerButton::Right,
        WinitMouseButton::Middle => PlatformPointerButton::Middle,
        WinitMouseButton::Back => PlatformPointerButton::Back,
        WinitMouseButton::Forward => PlatformPointerButton::Forward,
        WinitMouseButton::Other(code) => PlatformPointerButton::Other(code),
    })
}
