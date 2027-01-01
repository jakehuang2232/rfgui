//! Keeps the screen on, with the Screen Wake Lock API.
use js_sys::{Function, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};

/// The browser ends the lock when the page is hidden, so this asks again when it
/// shows.
pub(crate) struct ScreenRequest {
    state: Rc<State>,
    shown: Closure<dyn FnMut()>,
}

#[derive(Default)]
struct State {
    dropped: Cell<bool>,
    lock: RefCell<Option<JsValue>>,
}

const SHOWN: &str = "visibilitychange";

/// `web-sys` has these types only behind a compiler flag.
fn call(object: &JsValue, method: &str, argument: &str) -> Option<Promise> {
    let method = Reflect::get(object, &method.into()).ok()?;
    let method = method.dyn_into::<Function>().ok()?;
    method.call1(object, &argument.into()).ok()?.dyn_into().ok()
}

fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

impl State {
    /// The answer may come after the request was dropped.
    fn ask(self: Rc<Self>) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(locks) = Reflect::get(&window.navigator(), &"wakeLock".into()) else {
            return;
        };
        let Some(answer) = call(&locks, "request", "screen") else {
            return;
        };
        spawn_local(async move {
            let Ok(lock) = JsFuture::from(answer).await else {
                return;
            };
            self.lock.replace(Some(lock)).as_ref().map(release);
            if self.dropped.get() {
                self.end();
            }
        });
    }

    fn end(&self) {
        self.lock.take().as_ref().map(release);
    }
}

fn release(lock: &JsValue) {
    let _ = call(lock, "release", "");
}

impl ScreenRequest {
    pub(crate) fn new() -> Self {
        let state = Rc::new(State::default());
        let shown = {
            let state = state.clone();
            Closure::wrap(Box::new(move || {
                if document().is_some_and(|document| !document.hidden()) {
                    state.clone().ask();
                }
            }) as Box<dyn FnMut()>)
        };
        if let Some(document) = document() {
            let listener = shown.as_ref().unchecked_ref();
            let _ = document.add_event_listener_with_callback(SHOWN, listener);
        }
        state.clone().ask();
        Self { state, shown }
    }
}

impl Drop for ScreenRequest {
    fn drop(&mut self) {
        if let Some(document) = document() {
            let listener = self.shown.as_ref().unchecked_ref();
            let _ = document.remove_event_listener_with_callback(SHOWN, listener);
        }
        self.state.dropped.set(true);
        self.state.end();
    }
}
