//! A loading asset can be shared by several viewports. Register while holding
//! the asset lock, then detach and notify its readers after publishing the result.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

// Host wakeup and frame admission are independently consumed. Draining platform
// requests before rendering must not discard the reason to draw the next frame.
const REQUEST: u8 = 1;
const DIRTY: u8 = 2;
type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Signal {
    frame: AtomicU64,
    pending: AtomicU8,
    wake: Mutex<Option<Wake>>,
}

impl Signal {
    fn notify(&self) {
        if self.pending.fetch_or(REQUEST | DIRTY, Ordering::AcqRel) & REQUEST == 0 {
            let callback = self.wake.lock().unwrap().clone();
            if let Some(wake) = callback {
                crate::ui::run_callback("resource redraw callback", || wake());
            }
        }
    }
}

thread_local! {
    // Only the synchronous freeze and paint preparation select a reader.
    // Worker threads use the weak references captured in the registry.
    static READER: RefCell<Option<Arc<Signal>>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub(super) struct ResourceRedraw(Arc<Signal>);

#[must_use]
pub(super) struct FrameReader(Option<Arc<Signal>>);

impl Drop for FrameReader {
    fn drop(&mut self) {
        READER.with(|reader| reader.replace(self.0.take()));
    }
}

impl ResourceRedraw {
    pub(super) fn set_callback(&self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Wake = Arc::new(wake);
        let previous = self.0.wake.lock().unwrap().replace(wake.clone());
        drop(previous);
        if self.requested() {
            wake();
        }
    }

    pub(super) fn requested(&self) -> bool {
        self.0.pending.load(Ordering::Acquire) & REQUEST != 0
    }

    pub(super) fn take_request(&self) -> bool {
        self.0.pending.fetch_and(!REQUEST, Ordering::AcqRel) & REQUEST != 0
    }

    pub(super) fn begin_frame(&self) -> (FrameReader, bool) {
        // Every registered host refreshes its snapshot before admission. An
        // asset removed from this scene no longer owns a wakeup after this point.
        self.0.frame.fetch_add(1, Ordering::AcqRel);
        let dirty = self.0.pending.swap(0, Ordering::AcqRel) & DIRTY != 0;
        let previous = READER.with(|reader| reader.replace(Some(self.0.clone())));
        (FrameReader(previous), dirty)
    }
}

#[derive(Debug, Default)]
pub(super) struct Readers(Vec<(Weak<Signal>, u64)>);

impl Readers {
    pub(super) fn subscribe(&mut self) {
        READER.with(|reader| {
            let reader = reader.borrow();
            let Some(signal) = reader.as_ref() else {
                return;
            };
            let weak = Arc::downgrade(signal);
            let frame = signal.frame.load(Ordering::Acquire);
            self.0.retain(|(owner, _)| owner.strong_count() != 0);
            if let Some((_, seen)) = self.0.iter_mut().find(|(owner, _)| owner.ptr_eq(&weak)) {
                *seen = frame;
            } else {
                self.0.push((weak, frame));
            }
        });
    }

    pub(super) fn notify(self) {
        for (owner, frame) in self.0 {
            if let Some(signal) = owner.upgrade()
                && signal.frame.load(Ordering::Acquire) == frame
            {
                signal.notify();
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn spawn_loader(load: impl FnOnce() + Send + 'static) {
    #[cfg(feature = "renderer-test-support")]
    let pause = NEXT_LOAD.take();
    std::thread::spawn(move || {
        #[cfg(feature = "renderer-test-support")]
        if let Some(receiver) = pause {
            let _ = receiver.recv();
        }
        load();
    });
}

#[cfg(all(feature = "renderer-test-support", not(target_arch = "wasm32")))]
thread_local! {
    static NEXT_LOAD: std::cell::Cell<Option<std::sync::mpsc::Receiver<()>>> = const { std::cell::Cell::new(None) };
}

/// Hold the next real image or SVG worker started on this thread until the
/// sender is dropped. This lets two consumers observe the same pending load.
#[cfg(all(feature = "renderer-test-support", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub fn hold_next_resource_load_for_test() -> std::sync::mpsc::Sender<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(
        NEXT_LOAD.replace(Some(rx)).is_none(),
        "unused resource hold"
    );
    tx
}

#[cfg(test)]
mod tests;
