//! Values from other threads, handed to a function on the UI thread.
use super::*;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

type Value = Box<dyn Any + Send>;
type Wake = Arc<dyn Fn() + Send + Sync>;
pub(super) type Receivers = RefCell<FxHashMap<u64, Box<dyn FnMut(Value)>>>;

enum Letter {
    Value(u64, Value),
    /// The last sender is gone.
    End(u64),
}

/// What waits for one viewport. Senders share it with the UI thread.
#[derive(Default)]
pub(super) struct Mailbox {
    waiting: Mutex<Waiting>,
    wake: OnceLock<Wake>,
}

#[derive(Default)]
struct Waiting {
    letters: Vec<Letter>,
    /// The host was told, and has not come for the letters yet.
    announced: bool,
    closed: bool,
}

impl Mailbox {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        // Nothing of the user runs while this is held.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn post(&self, letter: Letter) {
        let mut waiting = self.waiting();
        if waiting.closed {
            // A value may do anything as it is dropped.
            drop(waiting);
            return;
        }
        let is_value = matches!(letter, Letter::Value(..));
        waiting.letters.push(letter);
        let announce = is_value && !std::mem::replace(&mut waiting.announced, true);
        drop(waiting);
        if announce && let Some(wake) = self.wake.get() {
            wake();
        }
    }

    fn take(&self) -> Vec<Letter> {
        let mut waiting = self.waiting();
        waiting.announced = false;
        std::mem::take(&mut waiting.letters)
    }

    pub(super) fn set_wake(&self, wake: Wake) {
        let _ = self.wake.set(wake);
    }

    /// Have the host look after this viewport, and draw a frame.
    pub(super) fn wake(&self) {
        if let Some(wake) = self.wake.get() {
            wake();
        }
    }

    pub(super) fn close(&self) {
        self.waiting().closed = true;
        drop(self.take());
    }
}

struct Address {
    mailbox: Arc<Mailbox>,
    id: u64,
}

impl Drop for Address {
    fn drop(&mut self) {
        self.mailbox.post(Letter::End(self.id));
    }
}

/// Sends values from any thread to the function given to [`ui_channel`].
pub struct UiSender<T> {
    address: Arc<Address>,
    value: std::marker::PhantomData<fn(T)>,
}

impl<T: Send + 'static> UiSender<T> {
    /// Values arrive in the order they were sent. Once the viewport is gone,
    /// they are dropped.
    pub fn send(&self, value: T) {
        let value = Letter::Value(self.address.id, Box::new(value));
        self.address.mailbox.post(value);
    }

    /// Whether the viewport is gone, so that long work can stop.
    pub fn is_closed(&self) -> bool {
        self.address.mailbox.waiting().closed
    }
}

impl<T> Clone for UiSender<T> {
    fn clone(&self) -> Self {
        Self {
            address: self.address.clone(),
            value: self.value,
        }
    }
}

impl<T> std::fmt::Debug for UiSender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiSender").finish_non_exhaustive()
    }
}

/// Brings the results of other threads back to the UI. State cannot leave the
/// UI thread, so `receive` stays there and the sender goes where the work is:
///
/// ```ignore
/// let rows = use_state(Vec::new);
/// let load = move |_: &mut ClickEvent| {
///     let rows = rows.clone();
///     let sender = ui_channel(move |loaded| rows.set(loaded));
///     std::thread::spawn(move || sender.send(read_rows()));
/// };
/// ```
///
/// Call it from an event handler, a timer or `App`. It is no hook: each call
/// makes another channel, which lasts until its senders are gone or the
/// viewport is. `receive` runs between events, also while the window is
/// hidden, and what it changes in state is one update for all that waited.
pub fn ui_channel<T: Send + 'static>(mut receive: impl FnMut(T) + 'static) -> UiSender<T> {
    let runtime = active();
    let id = runtime.next_channel.get();
    runtime.next_channel.set(id + 1);
    let receive = move |value: Value| {
        if let Ok(value) = value.downcast() {
            receive(*value);
        }
    };
    let receivers = &runtime.receivers;
    receivers.borrow_mut().insert(id, Box::new(receive));
    UiSender {
        address: Arc::new(Address {
            mailbox: runtime.mailbox.clone(),
            id,
        }),
        value: std::marker::PhantomData,
    }
}

/// Hands over what waits for the active viewport.
pub(crate) fn deliver_channel_values() {
    let runtime = active();
    let letters = runtime.mailbox.take();
    if letters.is_empty() {
        return;
    }
    let _batch = begin_state_batch();
    for letter in letters {
        // The function may open channels, so it runs with nothing borrowed.
        match letter {
            Letter::Value(id, value) => {
                let receiver = runtime.receivers.borrow_mut().remove(&id);
                if let Some(mut receive) = receiver {
                    crate::ui::run_callback("a channel receiver", || receive(value));
                    runtime.receivers.borrow_mut().insert(id, receive);
                }
            }
            Letter::End(id) => {
                let receiver = runtime.receivers.borrow_mut().remove(&id);
                drop(receiver);
            }
        }
    }
}
