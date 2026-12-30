//! Each viewport owns its UI state. The thread only selects the current owner
//! while executing a synchronous callback. No TLS borrow spans user code.
use super::*;
use crate::time::timers::Timers;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

thread_local! {
    // Standalone ui::render_root and hooks keep working without a host.
    static STANDALONE: Rc<RuntimeData> = Rc::default();
    static ACTIVE: RefCell<Rc<RuntimeData>> = RefCell::new(STANDALONE.with(Rc::clone));
    static NEXT_ID: Cell<u64> = const { Cell::new(0) };
    // Non-owning index for Copy handles and hosts that pump all timers at once.
    static LIVE: RefCell<BTreeMap<u64, Weak<RuntimeData>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) struct ViewportRuntime(Rc<RuntimeData>);

/// IDs are thread-local and never reused. A handle cannot move to another thread.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RuntimeId(u64, PhantomData<Rc<()>>);

impl RuntimeId {
    pub(crate) fn current() -> Self {
        ACTIVE.with(|slot| slot.borrow().id)
    }

    fn runtime(self) -> Option<Rc<RuntimeData>> {
        let current = active();
        if current.id.0 == self.0 {
            Some(current)
        } else if self.0 == 0 {
            Some(STANDALONE.with(Rc::clone))
        } else {
            LIVE.with(|live| live.borrow().get(&self.0)?.upgrade())
        }
    }

    /// What the window and system of this viewport are like. Once it is gone,
    /// as for a new one.
    pub(crate) fn host_state<R>(self, read: impl FnOnce(&crate::ui::HostState) -> R) -> R {
        match self.runtime() {
            Some(runtime) => read(runtime.host_state()),
            None => read(&crate::ui::HostState::default()),
        }
    }

    pub(crate) fn push(self, action: crate::ui::ViewportAction) {
        let Some(target) = self.runtime() else {
            return;
        };
        if !target.closed.get() {
            target.actions.borrow_mut().push(action);
            if matches!(action, crate::ui::ViewportAction::RequestRedraw) {
                let _scope = target.enter();
                request_state_wakeup();
            }
        }
    }

    /// Ask something of the window, also from another one.
    pub(crate) fn push_window_command(self, command: crate::platform::WindowCommand) {
        let Some(target) = self.runtime() else {
            return;
        };
        if self.0 != 0 && !target.closed.get() {
            target.window_commands.borrow_mut().push(command);
            // Its host may just have looked, so that this always has to wake it.
            target.mailbox.wake();
        }
    }
}

pub(super) fn has_redraw_action() -> bool {
    active()
        .actions
        .borrow()
        .contains(&crate::ui::ViewportAction::RequestRedraw)
}

/// Queues an operation on a node of the running viewport. A thread without
/// one has no node to act on.
pub(crate) fn push_node_command(command: crate::ui::NodeCommand) {
    let runtime = active();
    if runtime.id.0 != 0 && !runtime.closed.get() {
        if let crate::ui::NodeAction::Undo(direction) = command.action {
            let request = (UndoSource::Node(command.target), direction);
            runtime.undo_requests.borrow_mut().push(request);
        } else {
            runtime.node_commands.borrow_mut().push(command);
        }
        request_state_wakeup();
    }
}

pub(crate) fn take_node_commands() -> Vec<crate::ui::NodeCommand> {
    active().node_commands.take()
}

/// Puts back commands that wait for the next layout, ahead of newer ones.
pub(crate) fn defer_node_commands(mut commands: Vec<crate::ui::NodeCommand>) {
    let runtime = active();
    let mut queue = runtime.node_commands.borrow_mut();
    commands.append(&mut queue);
    *queue = commands;
}

/// Whose steps an undo or redo asks for.
pub(crate) enum UndoSource {
    History(crate::ui::UndoHistory),
    /// The history the keys use on this node.
    Node(crate::ui::CommandTarget),
}

pub(crate) type UndoRequest = (UndoSource, crate::ui::UndoDirection);

/// Queues an undo or redo with the viewport that carries the history, or the
/// running one before any does.
pub(crate) fn push_undo_request(
    history: &crate::ui::UndoHistory,
    direction: crate::ui::UndoDirection,
) {
    let owner = history.owner();
    let runtime = if owner.0 == 0 {
        Some(active())
    } else {
        owner.runtime()
    };
    if let Some(runtime) = runtime.filter(|runtime| runtime.id.0 != 0 && !runtime.closed.get()) {
        let request = (UndoSource::History(history.clone()), direction);
        runtime.undo_requests.borrow_mut().push(request);
        let _scope = runtime.enter();
        request_state_wakeup();
    }
}

pub(crate) fn take_undo_requests() -> Vec<UndoRequest> {
    active().undo_requests.take()
}

/// Whether an operation on a node, an undo or a redo waits to be carried out.
pub(crate) fn has_queued_commands() -> bool {
    let runtime = active();
    !runtime.node_commands.borrow().is_empty() || !runtime.undo_requests.borrow().is_empty()
}

/// Whether anything queued needs a frame, besides changed state.
pub(super) fn has_frame_request() -> bool {
    has_redraw_action() || has_queued_commands()
}

pub(crate) fn drain_actions() -> Vec<crate::ui::ViewportAction> {
    active().actions.take()
}

/// The time in the running viewport.
pub(crate) fn now() -> Instant {
    active().now()
}

pub(super) fn active() -> Rc<RuntimeData> {
    ACTIVE.with(|slot| slot.borrow().clone())
}

#[must_use]
pub(crate) struct RuntimeScope(Option<Rc<RuntimeData>>);

impl Drop for RuntimeScope {
    fn drop(&mut self) {
        if let Some(previous) = self.0.take() {
            ACTIVE.with(|slot| slot.replace(previous));
        }
    }
}

impl RuntimeData {
    fn now(&self) -> Instant {
        self.stopped_clock.get().unwrap_or_else(Instant::now)
    }

    fn host_state(self: &Rc<Self>) -> &crate::ui::HostState {
        // It belongs to the runtime that is active when it is made.
        self.host.get_or_init(|| {
            let _scope = self.enter();
            crate::ui::HostState::default()
        })
    }

    pub(super) fn enter(self: &Rc<Self>) -> RuntimeScope {
        ACTIVE.with(|slot| {
            if Rc::ptr_eq(&slot.borrow(), self) {
                RuntimeScope(None)
            } else {
                RuntimeScope(Some(slot.replace(self.clone())))
            }
        })
    }
}

pub(crate) fn current_asset_loader() -> crate::platform::AssetLoader {
    active().asset_loader.clone()
}

impl ViewportRuntime {
    pub(crate) fn new(asset_loader: crate::platform::AssetLoader) -> Self {
        let id = NEXT_ID.with(|next| {
            let id = next
                .get()
                .checked_add(1)
                .expect("viewport runtime id exhausted");
            next.set(id);
            RuntimeId(id, PhantomData)
        });
        let data = Rc::new(RuntimeData {
            id,
            asset_loader,
            ..Default::default()
        });
        LIVE.with(|live| live.borrow_mut().insert(id.0, Rc::downgrade(&data)));
        Self(data)
    }

    pub(crate) fn enter(&self) -> RuntimeScope {
        self.0.enter()
    }

    pub(crate) fn host_state(&self) -> &crate::ui::HostState {
        self.0.host_state()
    }

    pub(crate) fn begin_batch(&self) -> (scheduler::StateBatch, RuntimeScope) {
        let scope = self.enter();
        // Tuple fields drop in order: publish pending changes before restoring the caller.
        (begin_state_batch(), scope)
    }

    pub(crate) fn timer(&self, callback: impl FnMut() + 'static) -> crate::time::timers::Timer {
        self.0.timers.register(callback)
    }

    pub(crate) fn now(&self) -> Instant {
        self.0.now()
    }

    /// Sets the time, which then stands still.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stop_clock_at(&self, now: Instant) {
        self.0.stopped_clock.set(Some(now));
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn next_timer(&self) -> Option<Instant> {
        self.0.timers.next_deadline()
    }

    /// Whether changed state waits for a frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn wants_frame(&self) -> bool {
        self.0.wake_requested.get()
    }

    pub(crate) fn take_window_commands(&self) -> Vec<crate::platform::WindowCommand> {
        self.0.window_commands.take()
    }

    /// Lets other threads tell the host that a value waits.
    pub(crate) fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        self.0.mailbox.set_wake(waker);
    }
}

impl Drop for ViewportRuntime {
    fn drop(&mut self) {
        let _ = LIVE.try_with(|live| live.borrow_mut().remove(&self.0.id.0));
        self.0.closed.set(true);
        self.0.mailbox.close();
        if ACTIVE.try_with(|_| ()).is_err() {
            return;
        }
        let _scope = self.enter();
        // Cleanup closures must observe their original globals and cannot wake another window.
        drop(self.0.redraw_callback.take());
        drop(self.0.receivers.take());
        drop(self.0.timer_store.take());
        drop(self.0.mount_store.take());
    }
}

/// Inside a viewport, visit only that. Outside, keep the thread-wide host API.
/// Snapshot weak references so a callback may destroy a later viewport.
pub(super) fn for_live_runtimes(mut visit: impl FnMut(&RuntimeData)) {
    let current = active();
    if current.id.0 != 0 {
        visit(&current);
        return;
    }
    let owners: Vec<_> = LIVE.with(|live| live.borrow().values().cloned().collect());
    visit(&current);
    for owner in owners {
        if let Some(owner) = owner.upgrade().filter(|owner| !owner.closed.get()) {
            let _scope = owner.enter();
            visit(&owner);
        }
    }
}

// Typed projections let existing hook implementations borrow individual stores
// independently, even during nested A -> B -> A calls.
pub(super) struct Field<T>(fn(&RuntimeData) -> &T);

impl<T> Field<T> {
    pub(super) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f((self.0)(&active()))
    }
}

impl<T: Copy> Field<Cell<T>> {
    pub(super) fn get(&self) -> T {
        self.with(Cell::get)
    }
    pub(super) fn set(&self, value: T) {
        self.with(|cell| cell.set(value))
    }
    pub(super) fn replace(&self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }
}

macro_rules! runtime_fields {
    ($($(#[$attr:meta])* $key:ident => $name:ident: $ty:ty,)*) => {
        #[derive(Default)]
        pub(super) struct RuntimeData {
            id: RuntimeId,
            asset_loader: crate::platform::AssetLoader,
            pub(super) closed: Cell<bool>,
            pub(super) timers: Timers,
            /// The time, once the viewport no longer goes by the real one.
            pub(super) stopped_clock: Cell<Option<Instant>>,
            pub(super) mailbox: Arc<super::channel::Mailbox>,
            pub(super) receivers: super::channel::Receivers,
            pub(super) next_channel: Cell<u64>,
            actions: RefCell<Vec<crate::ui::ViewportAction>>,
            window_commands: RefCell<Vec<crate::platform::WindowCommand>>,
            node_commands: RefCell<Vec<crate::ui::NodeCommand>>,
            undo_requests: RefCell<Vec<UndoRequest>>,
            pub(crate) providers: Rc<crate::ui::context::Providers>,
            host: OnceCell<crate::ui::HostState>,
            $($(#[$attr])* $name: $ty,)*
        }
        $(pub(super) const $key: Field<$ty> = Field(|data| &data.$name);)*
    };
}

runtime_fields! {
    PENDING_STATE => pending_state: RefCell<Vec<Rc<dyn PendingState>>>,
    BATCH_DEPTH => batch_depth: Cell<usize>,
    EVENT => event: Cell<u64>,
    FRAME_DEPTH => frame_depth: Cell<usize>,
    FLUSHING_STATE => flushing_state: Cell<bool>,
    WAKE_REQUESTED => wake_requested: Cell<bool>,
    NOTIFYING_STATE => notifying_state: Cell<bool>,
    STORE => store: RefCell<StateStore>,
    GLOBAL_STORE => global_store: RefCell<FxHashMap<TypeId, Box<dyn Any>>>,
    CONTEXT => context: RefCell<RenderContext>,
    COMPONENT_KEY_STACK => component_key_stack: RefCell<Vec<Option<RsxKey>>>,
    REDRAW_CALLBACK => redraw_callback: RefCell<Option<Rc<dyn Fn()>>>,
    STATE_DIRTY => state_dirty: Cell<UiDirtyState>,
    TRANSITION_REQUESTS_PENDING => transition_requests_pending: Cell<bool>,
    /// A build asked for another, after the frame that ran it took its dirty
    /// state; the next build consumes it.
    PENDING_REBUILD => pending_rebuild: Cell<bool>,
    TIMER_STORE => timer_store: RefCell<FxHashMap<TimerHookKey, TimerEntry>>,
    LIVE_TIMER_HOOKS => live_timer_hooks: RefCell<FxHashSet<TimerHookKey>>,
    MOUNT_STORE => mount_store: RefCell<FxHashMap<MountHookKey, MountEntry>>,
    LIVE_MOUNT_HOOKS => live_mount_hooks: RefCell<FxHashSet<MountHookKey>>,
    VIEWPORT_POINTER_DOWN_HOOKS => viewport_pointer_down_hooks: RefCell<FxHashMap<ViewportPointerHookKey, ViewportPointerDownCallback>>,
    VIEWPORT_POINTER_MOVE_HOOKS => viewport_pointer_move_hooks: RefCell<FxHashMap<ViewportPointerHookKey, ViewportPointerMoveCallback>>,
    VIEWPORT_POINTER_UP_HOOKS => viewport_pointer_up_hooks: RefCell<FxHashMap<ViewportPointerHookKey, ViewportPointerUpCallback>>,
    VIEWPORT_POINTER_STATE_HOOKS => viewport_pointer_state_hooks: RefCell<FxHashSet<ViewportPointerHookKey>>,
    LIVE_VIEWPORT_POINTER_HOOKS => live_viewport_pointer_hooks: RefCell<FxHashSet<ViewportPointerHookKey>>,
    VIEWPORT_POINTER_STATE => viewport_pointer_state: RefCell<ViewportPointerState>,
    PENDING_MOUNTS => pending_mounts: RefCell<Vec<PendingMount>>,
    /// Error boundaries around the walk in progress, innermost last.
    BOUNDARY_STACK => boundary_stack: RefCell<Vec<Rc<BoundaryScope>>>,
    /// Stack of in-progress memoized-component renders. Every registration of
    /// a `ComponentKey`, `GlobalKey`, or timer hook while this stack is
    /// non-empty is also recorded on the innermost frame so it can be
    /// reattached on a future memo hit.
    MEMO_STACK => memo_stack: RefCell<Vec<MemoFrame>>,
}

/// Standalone bindings may attach when a viewport first builds with them.
pub(super) fn active_owner() -> Option<Weak<RuntimeData>> {
    let runtime = active();
    (runtime.id.0 != 0).then(|| Rc::downgrade(&runtime))
}

pub(crate) fn providers() -> Rc<crate::ui::context::Providers> {
    active().providers.clone()
}

// Preserve pre-mount writes without flushing unrelated host work or committing
// inside a render. They settle at the new owner's next batch boundary.
pub(super) fn adopt_pending(target: StateTargetId) {
    let pending = STANDALONE.with(|host| {
        let mut queue = host.pending_state.borrow_mut();
        let index = queue.iter().position(|item| item.target() == target)?;
        Some(queue.remove(index))
    });
    if let Some(pending) = pending {
        PENDING_STATE.with(|queue| queue.borrow_mut().push(pending));
        request_state_wakeup();
    }
}
