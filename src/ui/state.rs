#![allow(missing_docs)]

//! Stateful hooks and global state helpers used by typed RSX components.
use rustc_hash::{FxHashMap, FxHashSet};

use crate::time::{Duration, Instant};
use crate::ui::{
    EventMetaSnapshot, FromPropValue, GlobalKey, IntoPropValue, PointerButtons, PropValue, RsxKey,
    SharedPropValue, ViewportPointerDownEvent, ViewportPointerMoveEvent, ViewportPointerState,
    ViewportPointerUpEvent,
};
use std::any::{Any, TypeId};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::hash_map::DefaultHasher;

use std::fmt;
use std::hash::{Hash, Hasher};
use std::rc::{Rc, Weak};

mod channel;
pub(crate) use channel::deliver_channel_values;
pub use channel::{UiSender, ui_channel};
mod viewport_runtime;
use viewport_runtime::*;
pub(crate) use viewport_runtime::{
    RuntimeId, UndoSource, ViewportRuntime, current_asset_loader, defer_node_commands,
    drain_actions, has_queued_commands, now, providers, push_node_command, push_undo_request,
    take_node_commands, take_undo_requests,
};
mod dependencies;
use dependencies::{ChangedState, StateTargetId};
mod scheduler;
use scheduler::{PendingState, request_state_wakeup};
pub use scheduler::{batch_state_updates, flush_state_updates};
pub(crate) use scheduler::{begin_state_batch, begin_state_frame, current_event};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiDirtyState(u8);

impl Default for UiDirtyState {
    fn default() -> Self {
        Self::NONE
    }
}

impl UiDirtyState {
    pub const NONE: Self = Self(0);
    pub const REDRAW: Self = Self(1 << 0);
    pub const REBUILD: Self = Self(1 << 1);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn has_any(self) -> bool {
        self.0 != 0
    }

    pub const fn needs_redraw(self) -> bool {
        self.0 & (Self::REDRAW.0 | Self::REBUILD.0) != 0
    }

    pub const fn needs_rebuild(self) -> bool {
        self.0 & Self::REBUILD.0 != 0
    }

    pub const fn is_redraw_only(self) -> bool {
        self.needs_redraw() && !self.needs_rebuild()
    }
}

/// A shared update target. Handles share this allocation, while each render
/// retains its own immutable `Rc<T>` snapshot.
struct BindingPropPayload<T: 'static> {
    runtime: OnceCell<Weak<RuntimeData>>,
    // Other viewports only subscribe by reading this exact binding in a build.
    // A weak reference cannot extend the lifetime of a window.
    readers: RefCell<Vec<Weak<RuntimeData>>>,
    target: StateTargetId,
    value: RefCell<Rc<T>>,
    legacy_cell: Option<Rc<RefCell<T>>>,
    prop_view: RefCell<Weak<BindingPropView<T>>>,
    pending: RefCell<Vec<StateUpdate<T>>>,
    scheduled: Cell<bool>,
    alive: Rc<Cell<bool>>,
    dirty_state: UiDirtyState,
    owner_component: Option<ComponentKey>,
}

struct BindingPropView<T: 'static> {
    payload: Rc<BindingPropPayload<T>>,
    snapshot: Rc<T>,
}

enum StateUpdate<T> {
    Replace(T),
    Update(Box<dyn FnOnce(&mut T)>),
}

impl<T> BindingPropPayload<T> {
    // A host may construct a Binding before the viewport exists. Its first
    // viewport build becomes its owner. Ad hoc reads in an event or low-level
    // render_rsx must not capture a standalone host's binding.
    fn attach(&self) {
        if self.runtime.get().is_none()
            && let Some(owner) = active_owner()
            && current_build_depth() != 0
        {
            let _ = self.runtime.set(owner);
            if self.scheduled.get() {
                adopt_pending(self.target);
            }
        }
    }

    fn track(&self) {
        self.attach();
        if let Some(owner) = self.runtime.get()
            && current_build_depth() != 0
            && let Some(reader) = active_owner()
            && !reader.ptr_eq(owner)
        {
            let mut readers = self.readers.borrow_mut();
            readers.retain(|w| w.strong_count() != 0);
            if !readers.iter().any(|w| w.ptr_eq(&reader)) {
                readers.push(reader);
            }
        }
        record_state_dependency(self.target);
    }

    fn new(
        value: T,
        dirty_state: UiDirtyState,
        owner_component: Option<ComponentKey>,
        alive: Rc<Cell<bool>>,
    ) -> Self {
        Self {
            runtime: active_owner().map(OnceCell::from).unwrap_or_default(),
            readers: RefCell::new(Vec::new()),
            target: StateTargetId::new(),
            value: RefCell::new(Rc::new(value)),
            legacy_cell: None,
            prop_view: RefCell::new(Weak::new()),
            pending: RefCell::new(Vec::new()),
            scheduled: Cell::new(false),
            alive,
            dirty_state,
            owner_component,
        }
    }
}

impl<T: Clone + PartialEq + 'static> BindingPropPayload<T> {
    fn enqueue(self: &Rc<Self>, update: StateUpdate<T>) {
        if !self.alive.get() {
            return;
        }
        // A callback can fire outside dispatch or while another viewport is active.
        let _owner = if let Some(owner) = self.runtime.get() {
            let Some(runtime) = owner.upgrade().filter(|rt| !rt.closed.get()) else {
                return;
            };
            Some(runtime.enter())
        } else {
            None
        };
        // A replacement equal to committed state is only a no-op when no
        // earlier action is queued. set(1); set(0) must preserve the latter.
        if !FLUSHING_STATE.with(Cell::get)
            && self.pending.borrow().is_empty()
            && let StateUpdate::Replace(value) = &update
            && **self.value.borrow() == *value
        {
            return;
        }
        self.pending.borrow_mut().push(update);
        if !self.scheduled.replace(true) {
            PENDING_STATE.with(|queue| queue.borrow_mut().push(self.clone()));
        }
        request_state_wakeup();
    }
}

/// What components see of something kept outside of any state. The owner says
/// what it is now, and the renders that depend on it run again if it differs.
pub(crate) struct Watched<T: 'static>(Rc<BindingPropPayload<T>>);

impl<T: Clone + PartialEq + 'static> Watched<T> {
    pub(crate) fn new(value: T) -> Self {
        let alive = Rc::new(Cell::new(true));
        let payload = BindingPropPayload::new(value, UiDirtyState::REBUILD, None, alive);
        Self(Rc::new(payload))
    }

    /// Makes the running render depend on this.
    pub(crate) fn watch(&self) {
        self.0.track();
    }

    pub(crate) fn set(&self, value: T) {
        self.0.enqueue(StateUpdate::Replace(value));
    }
}

/// `get()` reads this handle's render snapshot, including inside an old
/// callback. `set` and `update` enqueue work against the shared target.
#[derive(Clone)]
pub struct Binding<T: 'static> {
    prop_payload: Rc<BindingPropPayload<T>>,
    snapshot: Rc<T>,
}

impl<T: 'static> Binding<T> {
    pub fn new(initial: T) -> Self {
        Self::new_with_dirty_state(initial, UiDirtyState::REBUILD)
    }

    pub fn new_with_dirty_state(initial: T, dirty_state: UiDirtyState) -> Self {
        Self::from_payload(Rc::new(BindingPropPayload::new(
            initial,
            dirty_state,
            None,
            Rc::new(Cell::new(true)),
        )))
    }

    fn from_payload(prop_payload: Rc<BindingPropPayload<T>>) -> Self {
        prop_payload.track();
        let snapshot = prop_payload.value.borrow().clone();
        Self {
            prop_payload,
            snapshot,
        }
    }

    /// Capture committed state for a new render. Cloning a handle preserves
    /// its old snapshot; refreshing is deliberately explicit.
    pub fn snapshot(&self) -> Self {
        Self::from_payload(self.prop_payload.clone())
    }
}

impl<T: Clone + PartialEq + 'static> Binding<T> {
    pub(crate) fn from_cell(cell: Rc<RefCell<T>>, dirty_state: UiDirtyState) -> Self {
        let mut payload = BindingPropPayload::new(
            cell.borrow().clone(),
            dirty_state,
            None,
            Rc::new(Cell::new(true)),
        );
        payload.legacy_cell = Some(cell);
        Self::from_payload(Rc::new(payload))
    }

    pub fn get(&self) -> T {
        self.prop_payload.track();
        (*self.snapshot).clone()
    }

    /// Imperative host bridge: read the last committed value, never pending
    /// actions. Use for native input sessions; render code should use `get`.
    pub fn get_committed(&self) -> T {
        self.prop_payload.track();
        (**self.prop_payload.value.borrow()).clone()
    }

    pub fn set(&self, value: T) {
        self.prop_payload.enqueue(StateUpdate::Replace(value));
    }

    /// Queue a pure updater. It receives the result of preceding actions;
    /// capture owned data (`move`) because execution is deferred.
    pub fn update(&self, updater: impl FnOnce(&mut T) + 'static) {
        self.prop_payload
            .enqueue(StateUpdate::Update(Box::new(updater)));
    }
}

impl<T: 'static> fmt::Debug for Binding<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Binding").finish()
    }
}

impl<T: 'static> PartialEq for Binding<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.prop_payload, &other.prop_payload)
            && Rc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

#[derive(Clone)]
pub struct State<T: 'static> {
    payload: Rc<BindingPropPayload<T>>,
    snapshot: Rc<T>,
}

impl<T: Clone + PartialEq + 'static> State<T> {
    pub fn get(&self) -> T {
        record_state_dependency(self.payload.target);
        (*self.snapshot).clone()
    }

    pub fn set(&self, value: T) {
        self.payload.enqueue(StateUpdate::Replace(value));
    }

    pub fn update(&self, updater: impl FnOnce(&mut T) + 'static) {
        self.payload.enqueue(StateUpdate::Update(Box::new(updater)));
    }

    pub fn binding(&self) -> Binding<T> {
        record_state_dependency(self.payload.target);
        Binding {
            prop_payload: self.payload.clone(),
            snapshot: self.snapshot.clone(),
        }
    }
}

impl<T: 'static> fmt::Debug for State<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State").finish()
    }
}

impl<T: 'static> PartialEq for State<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.payload, &other.payload) && Rc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

/// Every live set, memo entry and dependency index holds clones of these
/// keys, so the path is shared and hashed once, at creation.
#[derive(Clone, Eq)]
struct ComponentKey {
    type_id: TypeId,
    path: Rc<[usize]>,
    hash: u64,
}

impl ComponentKey {
    fn new(type_id: TypeId, path: Rc<[usize]>) -> Self {
        let mut hasher = rustc_hash::FxHasher::default();
        type_id.hash(&mut hasher);
        path.hash(&mut hasher);
        Self {
            type_id,
            path,
            hash: hasher.finish(),
        }
    }
}

impl PartialEq for ComponentKey {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && self.type_id == other.type_id
            && (Rc::ptr_eq(&self.path, &other.path) || self.path == other.path)
    }
}

impl Hash for ComponentKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

struct Frame {
    key: ComponentKey,
    child_cursor: usize,
    /// Counts the elements whose props hold components. Apart from
    /// `child_cursor`, so that these never shift the components around them.
    prop_host_cursor: usize,
    /// Monotonic index for keyed hooks (timers, mounts) whose identity is
    /// derived from `(component, hook_index)`. Does NOT track `use_state`
    /// slots — those use `state_cursor` instead so inserting a timer or
    /// mount hook between two `use_state` calls does not shift slot
    /// indices and corrupt the `StateStore::slots` vec.
    hook_cursor: usize,
    /// Monotonic index for `use_state` slots within this component frame.
    state_cursor: usize,
}

impl Frame {
    fn new(key: ComponentKey) -> Self {
        Self {
            key,
            child_cursor: 0,
            prop_host_cursor: 0,
            hook_cursor: 0,
            state_cursor: 0,
        }
    }
}

#[derive(Default)]
struct RenderContext {
    frames: Vec<Frame>,
    /// [`Frame::prop_host_cursor`] outside of any component.
    root_prop_host_cursor: usize,
}

#[derive(Default)]
struct StateStore {
    slots: FxHashMap<ComponentKey, Vec<Box<dyn Any>>>,
    lifetimes: FxHashMap<ComponentKey, Rc<Cell<bool>>>,
    build_depth: usize,
    root_cursor: usize,
    live_keys: FxHashSet<ComponentKey>,
    live_global_keys: FxHashSet<GlobalKey>,
    global_component_keys: FxHashMap<GlobalKey, ComponentKey>,
    active_build_global_keys: FxHashSet<GlobalKey>,
    components_rendered_in_build: bool,
    /// Component-memoization cache. Entries are keyed by `ComponentKey` and
    /// store the last props/output pair plus the keys that render registered,
    /// so we can keep its subtree alive on a memo hit without re-entering the
    /// render function.
    memo_cache: FxHashMap<ComponentKey, MemoEntry>,
    /// Reverse indexes to the memos whose render read a target or rendered a
    /// component directly (a memo also indexes itself). Their ancestors are
    /// reached through these, at invalidation.
    target_consumers: FxHashMap<StateTargetId, FxHashSet<ComponentKey>>,
    /// Few each: the component itself and the one that rendered it.
    component_memos: FxHashMap<ComponentKey, Vec<ComponentKey>>,
    /// Memos invalidated since their last successful render.
    /// A memo hit for a key in this set is forbidden — we must re-render.
    dirty_memo_components: FxHashSet<ComponentKey>,
}

/// A cached component render. `props` holds a type-erased clone of the last
/// props value, compared via the monomorphized `props_eq` function pointer.
///
/// The key and hook sets hold only what the render registered directly. The
/// memos among `live_keys` hold their own part of the cached subtree, so a
/// subtree is stored once, not again in every memo above it. Context
/// dependencies and `volatile` cover the whole subtree. They are lists as
/// long as they need to be: most are empty or hold one, for which a set
/// makes room for more.
struct MemoEntry {
    context_dependencies: super::context::ContextDependencies,
    volatile: bool,
    props: Box<dyn Any>,
    node: crate::ui::RsxNode,
    props_eq: fn(&dyn Any, &dyn Any) -> bool,
    live_keys: Box<[ComponentKey]>,
    live_global_keys: Box<[GlobalKey]>,
    live_timer_hooks: Box<[TimerHookKey]>,
    live_mount_hooks: Box<[MountHookKey]>,
    state_dependencies: Box<[StateTargetId]>,
    live_viewport_pointer_hooks: Box<[ViewportPointerHookKey]>,
}

/// A scope that captures which keys/hooks were registered during a render
/// inside a memoized component. Pushed by `render_memoized_component` and
/// popped once the render returns; the captured sets are stored in the
/// resulting [`MemoEntry`]. An error boundary pushes one too, with no `key`.
/// A frame captures what was registered directly inside it: a nested memo
/// leaves only its key, and [`expand_subtree`] recovers the rest.
#[derive(Default)]
struct MemoFrame {
    /// The memo rendering into this frame.
    key: Option<ComponentKey>,
    context_boundary: u64,
    context_dependencies: super::context::ContextDependencies,
    volatile: bool,
    live_keys: FxHashSet<ComponentKey>,
    live_global_keys: FxHashSet<GlobalKey>,
    live_timer_hooks: FxHashSet<TimerHookKey>,
    live_mount_hooks: FxHashSet<MountHookKey>,
    state_dependencies: FxHashSet<StateTargetId>,
    live_viewport_pointer_hooks: FxHashSet<ViewportPointerHookKey>,
}

fn memo_props_eq<P: PartialEq + 'static>(a: &dyn Any, b: &dyn Any) -> bool {
    match (a.downcast_ref::<P>(), b.downcast_ref::<P>()) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

#[derive(Clone, Eq)]
struct TimerHookKey {
    component: ComponentKey,
    hook_index: usize,
}

impl PartialEq for TimerHookKey {
    fn eq(&self, other: &Self) -> bool {
        self.component == other.component && self.hook_index == other.hook_index
    }
}

impl Hash for TimerHookKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.component.hash(state);
        self.hook_index.hash(state);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerMode {
    Timeout,
    Interval,
}

type TimerCallback = Rc<RefCell<dyn FnMut()>>;

struct TimerEntry {
    mode: TimerMode,
    /// As of the last render. A timeout that has fired is still enabled.
    enabled: bool,
    duration: Duration,
    timer: crate::time::timers::Timer,
    callback: Rc<RefCell<TimerCallback>>,
}

#[derive(Clone, Eq)]
struct MountHookKey {
    component: ComponentKey,
    hook_index: usize,
}

impl PartialEq for MountHookKey {
    fn eq(&self, other: &Self) -> bool {
        self.component == other.component && self.hook_index == other.hook_index
    }
}

impl Hash for MountHookKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.component.hash(state);
        self.hook_index.hash(state);
    }
}

struct MountEntry {
    cleanup: Option<Box<dyn FnOnce()>>,
}

impl Drop for MountEntry {
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            crate::ui::run_callback("a mount cleanup", cleanup);
        }
    }
}

/// Result type returned from a `use_mount` closure. Returning `()` means no
/// cleanup; returning an `FnOnce() + 'static` closure registers it as cleanup
/// to run on component unmount.
pub trait MountCleanup {
    fn into_cleanup(self) -> Option<Box<dyn FnOnce()>>;
}

impl MountCleanup for () {
    fn into_cleanup(self) -> Option<Box<dyn FnOnce()>> {
        None
    }
}

impl<F> MountCleanup for F
where
    F: FnOnce() + 'static,
{
    fn into_cleanup(self) -> Option<Box<dyn FnOnce()>> {
        Some(Box::new(self))
    }
}

#[derive(Clone, Eq)]
struct ViewportPointerHookKey {
    component: ComponentKey,
    hook_index: usize,
}

impl PartialEq for ViewportPointerHookKey {
    fn eq(&self, other: &Self) -> bool {
        self.component == other.component && self.hook_index == other.hook_index
    }
}

impl Hash for ViewportPointerHookKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.component.hash(state);
        self.hook_index.hash(state);
    }
}

type ViewportPointerDownCallback = Rc<RefCell<dyn FnMut(&ViewportPointerDownEvent)>>;
type ViewportPointerMoveCallback = Rc<RefCell<dyn FnMut(&ViewportPointerMoveEvent)>>;
type ViewportPointerUpCallback = Rc<RefCell<dyn FnMut(&ViewportPointerUpEvent)>>;

/// Reads inside a provider created by a memo belong to that memo's output,
/// not its external inputs. Record absence as well as present publications.
pub(crate) fn record_context_dependency(tid: TypeId, publication: Option<(&Rc<dyn Any>, u64)>) {
    MEMO_STACK.with(|stack| {
        for frame in stack.borrow_mut().iter_mut() {
            if publication.is_none_or(|(_, epoch)| epoch <= frame.context_boundary) {
                frame
                    .context_dependencies
                    .0
                    .insert(tid, publication.map(|(value, _)| value.clone()));
            }
        }
    });
}

pub(crate) fn record_volatile_render() {
    MEMO_STACK.with(|stack| {
        for frame in stack.borrow_mut().iter_mut() {
            frame.volatile = true;
        }
    });
}

fn record_state_dependency(target: StateTargetId) {
    MEMO_STACK.with(|stack| {
        if let Some(frame) = stack.borrow_mut().last_mut() {
            frame.state_dependencies.insert(target);
        }
    });
}

fn memo_stack_record_component_key(key: &ComponentKey) {
    MEMO_STACK.with(|s| {
        let mut stack = s.borrow_mut();
        if let Some(top) = stack.last_mut() {
            top.live_keys.insert(key.clone());
        }
    });
}

fn memo_stack_record_global_key(key: GlobalKey) {
    MEMO_STACK.with(|s| {
        let mut stack = s.borrow_mut();
        if let Some(top) = stack.last_mut() {
            top.live_global_keys.insert(key);
        }
    });
}

fn memo_stack_record_timer_hook(key: &TimerHookKey) {
    MEMO_STACK.with(|s| {
        let mut stack = s.borrow_mut();
        if let Some(top) = stack.last_mut() {
            top.live_timer_hooks.insert(key.clone());
        }
    });
}

fn memo_stack_record_viewport_pointer_hook(key: &ViewportPointerHookKey) {
    MEMO_STACK.with(|s| {
        let mut stack = s.borrow_mut();
        if let Some(top) = stack.last_mut() {
            top.live_viewport_pointer_hooks.insert(key.clone());
        }
    });
}

/// Global state uses the same queue and snapshot semantics as local state.
/// Reacquire via `use_global_state`, or `snapshot`, for the next render.
#[derive(Clone)]
pub struct GlobalState<T: 'static> {
    payload: Rc<BindingPropPayload<T>>,
    snapshot: Rc<T>,
}

impl<T: Clone + PartialEq + 'static> GlobalState<T> {
    fn from_payload(payload: Rc<BindingPropPayload<T>>) -> Self {
        record_state_dependency(payload.target);
        let snapshot = payload.value.borrow().clone();
        Self { payload, snapshot }
    }
    pub fn snapshot(&self) -> Self {
        Self::from_payload(self.payload.clone())
    }
    pub fn get(&self) -> T {
        record_state_dependency(self.payload.target);
        (*self.snapshot).clone()
    }
    pub fn set(&self, value: T) {
        self.payload.enqueue(StateUpdate::Replace(value));
    }
    pub fn update(&self, updater: impl FnOnce(&mut T) + 'static) {
        self.payload.enqueue(StateUpdate::Update(Box::new(updater)));
    }
    pub fn binding(&self) -> Binding<T> {
        record_state_dependency(self.payload.target);
        Binding {
            prop_payload: self.payload.clone(),
            snapshot: self.snapshot.clone(),
        }
    }
}

impl<T: 'static> fmt::Debug for GlobalState<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlobalState").finish()
    }
}

impl<T: 'static> PartialEq for GlobalState<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.payload, &other.payload) && Rc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

/// Current `build_depth` — the number of active `build_scope` frames.
/// Zero means no root render is running.
pub fn current_build_depth() -> usize {
    STORE.with(|store| store.borrow().build_depth)
}

fn shrink_map_if_sparse<K: Eq + Hash, V>(map: &mut FxHashMap<K, V>) {
    const MIN_CAPACITY_BEFORE_SHRINK: usize = 256;
    let target = map.len().saturating_mul(2).max(16);
    if map.capacity() > MIN_CAPACITY_BEFORE_SHRINK && map.capacity() > target.saturating_mul(2) {
        map.shrink_to(target);
    }
}

fn shrink_set_if_sparse<T: Eq + Hash>(set: &mut FxHashSet<T>) {
    const MIN_CAPACITY_BEFORE_SHRINK: usize = 256;
    let target = set.len().saturating_mul(2).max(16);
    if set.capacity() > MIN_CAPACITY_BEFORE_SHRINK && set.capacity() > target.saturating_mul(2) {
        set.shrink_to(target);
    }
}

/// The outermost scope is a root render: it resets live-key tracking on
/// entry and, if any component rendered, retires the state of every
/// component that did not. Nested scopes only add depth.
pub fn build_scope<R>(f: impl FnOnce() -> R) -> R {
    let _frame = begin_state_frame();
    struct UnwindGuard {
        depth: usize,
        contexts: usize,
        memos: usize,
    }
    impl Drop for UnwindGuard {
        fn drop(&mut self) {
            if std::thread::panicking() {
                STORE.with(|store| store.borrow_mut().build_depth = self.depth);
                CONTEXT.with(|context| context.borrow_mut().frames.truncate(self.contexts));
                MEMO_STACK.with(|stack| stack.borrow_mut().truncate(self.memos));
                PENDING_MOUNTS.with(|mounts| mounts.borrow_mut().clear());
            }
        }
    }
    let _unwind = UnwindGuard {
        depth: current_build_depth(),
        contexts: CONTEXT.with(|context| context.borrow().frames.len()),
        memos: MEMO_STACK.with(|stack| stack.borrow().len()),
    };
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        if store.build_depth == 0 {
            PENDING_REBUILD.set(false);
            store.root_cursor = 0;
            store.live_keys.clear();
            store.live_global_keys.clear();
            store.active_build_global_keys.clear();
            store.components_rendered_in_build = false;
            CONTEXT.with(|context| context.borrow_mut().root_prop_host_cursor = 0);
            LIVE_TIMER_HOOKS.with(|hooks| hooks.borrow_mut().clear());
            LIVE_MOUNT_HOOKS.with(|hooks| hooks.borrow_mut().clear());
            LIVE_VIEWPORT_POINTER_HOOKS.with(|hooks| hooks.borrow_mut().clear());
        }
        store.build_depth += 1;
    });

    let out = f();
    let mut retired_slots = Vec::new();
    let mut retired_mounts = Vec::new();
    let mut retired_memos = Vec::new();

    STORE.with(|store| {
        let mut store = store.borrow_mut();
        store.build_depth = store.build_depth.saturating_sub(1);
        if store.build_depth == 0 && store.components_rendered_in_build {
            let live = store.live_keys.clone();
            let live_global = store.live_global_keys.clone();
            store.lifetimes.retain(|key, alive| {
                let keep = live.contains(key);
                if !keep {
                    alive.set(false);
                }
                keep
            });
            let retired: Vec<_> = store
                .slots
                .keys()
                .filter(|key| !live.contains(*key))
                .cloned()
                .collect();
            for key in retired {
                if let Some(slots) = store.slots.remove(&key) {
                    retired_slots.extend(slots);
                }
            }
            store
                .global_component_keys
                .retain(|key, _| live_global.contains(key));
            // Prune memo cache of components that did not render this build.
            let retired: Vec<_> = store
                .memo_cache
                .keys()
                .filter(|key| !live.contains(*key))
                .cloned()
                .collect();
            for key in retired {
                if let Some(entry) = store.remove_memo(&key) {
                    retired_memos.push(entry);
                }
            }
            store.dirty_memo_components.retain(|key| live.contains(key));
            shrink_map_if_sparse(&mut store.target_consumers);
            shrink_map_if_sparse(&mut store.component_memos);
            shrink_set_if_sparse(&mut store.dirty_memo_components);
            shrink_map_if_sparse(&mut store.slots);
            shrink_map_if_sparse(&mut store.global_component_keys);
            shrink_map_if_sparse(&mut store.memo_cache);
            shrink_set_if_sparse(&mut store.live_keys);
            shrink_set_if_sparse(&mut store.live_global_keys);
            shrink_set_if_sparse(&mut store.active_build_global_keys);
            LIVE_TIMER_HOOKS.with(|hooks| {
                let live_hooks = hooks.borrow().clone();
                TIMER_STORE.with(|timers| {
                    let mut timers = timers.borrow_mut();
                    timers.retain(|key, _| live_hooks.contains(key));
                    shrink_map_if_sparse(&mut timers);
                });
            });
            // Prune mount entries for unmounted components first so their
            // cleanups (via MountEntry::Drop) run before the newly queued
            // mount callbacks for surviving components execute.
            LIVE_MOUNT_HOOKS.with(|hooks| {
                let live_hooks = hooks.borrow().clone();
                MOUNT_STORE.with(|mounts| {
                    let mut mounts = mounts.borrow_mut();
                    let retired: Vec<_> = mounts
                        .keys()
                        .filter(|key| !live_hooks.contains(*key))
                        .cloned()
                        .collect();
                    for key in retired {
                        if let Some(entry) = mounts.remove(&key) {
                            retired_mounts.push(entry);
                        }
                    }
                    shrink_map_if_sparse(&mut mounts);
                });
            });
            LIVE_VIEWPORT_POINTER_HOOKS.with(|hooks| {
                let live_hooks = hooks.borrow().clone();
                VIEWPORT_POINTER_DOWN_HOOKS.with(|store| {
                    let mut store = store.borrow_mut();
                    store.retain(|key, _| live_hooks.contains(key));
                    shrink_map_if_sparse(&mut store);
                });
                VIEWPORT_POINTER_MOVE_HOOKS.with(|store| {
                    let mut store = store.borrow_mut();
                    store.retain(|key, _| live_hooks.contains(key));
                    shrink_map_if_sparse(&mut store);
                });
                VIEWPORT_POINTER_UP_HOOKS.with(|store| {
                    let mut store = store.borrow_mut();
                    store.retain(|key, _| live_hooks.contains(key));
                    shrink_map_if_sparse(&mut store);
                });
                VIEWPORT_POINTER_STATE_HOOKS.with(|store| {
                    let mut store = store.borrow_mut();
                    store.retain(|key| live_hooks.contains(key));
                    shrink_set_if_sparse(&mut store);
                });
            });
        }
    });

    // User destructors and mount cleanups must run without a borrowed store.
    drop(retired_memos);
    drop(retired_slots);
    drop(retired_mounts);
    if current_build_depth() == 0 {
        drain_pending_mounts();
    }
    out
}

/// Merges a popped error boundary frame's captures into the enclosing one,
/// for which they were registered directly.
fn propagate_memo_frame(frame: &MemoFrame) {
    MEMO_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        if let Some(top) = stack.last_mut() {
            for k in &frame.live_keys {
                top.live_keys.insert(k.clone());
            }
            for k in &frame.live_global_keys {
                top.live_global_keys.insert(*k);
            }
            for k in &frame.live_timer_hooks {
                top.live_timer_hooks.insert(k.clone());
            }
            top.live_mount_hooks
                .extend(frame.live_mount_hooks.iter().cloned());
            top.state_dependencies
                .extend(frame.state_dependencies.iter().cloned());
            for k in &frame.live_viewport_pointer_hooks {
                top.live_viewport_pointer_hooks.insert(k.clone());
            }
        }
    });
}

/// Everything a subtree registered: what its frames captured directly and,
/// recursively, the cached registrations of the memos among their keys. A
/// memo whose frame is among `frames` was cut short, so its cached entry,
/// from an earlier render, is not part of the subtree.
fn expand_subtree(frames: Vec<MemoFrame>) -> MemoFrame {
    let cut_short: FxHashSet<ComponentKey> = frames
        .iter()
        .filter_map(|frame| frame.key.clone())
        .collect();
    let mut subtree = MemoFrame::default();
    for frame in frames {
        subtree.live_keys.extend(frame.live_keys);
        subtree.live_global_keys.extend(frame.live_global_keys);
        subtree.live_timer_hooks.extend(frame.live_timer_hooks);
        subtree.live_mount_hooks.extend(frame.live_mount_hooks);
        subtree.state_dependencies.extend(frame.state_dependencies);
        subtree
            .live_viewport_pointer_hooks
            .extend(frame.live_viewport_pointer_hooks);
    }
    STORE.with(|store| {
        let store = store.borrow();
        let mut pending: Vec<ComponentKey> = subtree.live_keys.iter().cloned().collect();
        while let Some(key) = pending.pop() {
            if cut_short.contains(&key) {
                continue;
            }
            let Some(entry) = store.memo_cache.get(&key) else {
                continue;
            };
            for child in &entry.live_keys {
                if subtree.live_keys.insert(child.clone()) {
                    pending.push(child.clone());
                }
            }
            subtree
                .live_global_keys
                .extend(entry.live_global_keys.iter().copied());
            subtree
                .live_timer_hooks
                .extend(entry.live_timer_hooks.iter().cloned());
            subtree
                .live_mount_hooks
                .extend(entry.live_mount_hooks.iter().cloned());
            subtree
                .state_dependencies
                .extend(entry.state_dependencies.iter().copied());
            subtree
                .live_viewport_pointer_hooks
                .extend(entry.live_viewport_pointer_hooks.iter().cloned());
        }
    });
    subtree
}

/// Marks a reused memo's cached subtree live for this build: what it
/// registered directly and, recursively, what the memos it rendered did.
fn replay_memo_subtree(key: &ComponentKey) {
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        let StateStore {
            memo_cache,
            live_keys,
            live_global_keys,
            ..
        } = &mut *store;
        let mut pending = vec![key];
        while let Some(key) = pending.pop() {
            let Some(entry) = memo_cache.get(key) else {
                continue;
            };
            for child in &entry.live_keys {
                if live_keys.insert(child.clone()) {
                    pending.push(child);
                }
            }
            live_global_keys.extend(entry.live_global_keys.iter().copied());
            LIVE_TIMER_HOOKS.with(|hooks| {
                hooks
                    .borrow_mut()
                    .extend(entry.live_timer_hooks.iter().cloned())
            });
            LIVE_MOUNT_HOOKS.with(|hooks| {
                hooks
                    .borrow_mut()
                    .extend(entry.live_mount_hooks.iter().cloned())
            });
            LIVE_VIEWPORT_POINTER_HOOKS.with(|hooks| {
                hooks
                    .borrow_mut()
                    .extend(entry.live_viewport_pointer_hooks.iter().cloned())
            });
        }
    });
}

/// An error boundary's subtree in one build, kept for the mounts queued
/// under it, which run after the walk.
struct BoundaryScope {
    parent: Option<Rc<BoundaryScope>>,
    on_error: ErrorHandler,
    /// The root boundary's subtree is the whole build, so it records none.
    whole_build: bool,
    /// What the subtree registered, once its walk has returned.
    subtree: RefCell<MemoFrame>,
}

impl BoundaryScope {
    fn subtree(&self) -> MemoFrame {
        if self.whole_build {
            live_build_frame()
        } else {
            expand_subtree(vec![self.subtree.take()])
        }
    }
}

/// Everything the current build registered so far.
fn live_build_frame() -> MemoFrame {
    let (live_keys, live_global_keys) = STORE.with(|store| {
        let store = store.borrow();
        (store.live_keys.clone(), store.live_global_keys.clone())
    });
    MemoFrame {
        live_keys,
        live_global_keys,
        live_timer_hooks: LIVE_TIMER_HOOKS.with(|hooks| hooks.borrow().clone()),
        live_mount_hooks: LIVE_MOUNT_HOOKS.with(|hooks| hooks.borrow().clone()),
        live_viewport_pointer_hooks: LIVE_VIEWPORT_POINTER_HOOKS
            .with(|hooks| hooks.borrow().clone()),
        ..Default::default()
    }
}

pub(crate) type ErrorHandler = Rc<dyn Fn(&crate::ui::RenderError) -> crate::ui::RsxNode>;

struct PendingMount {
    key: MountHookKey,
    boundary: Option<Rc<BoundaryScope>>,
    mount: Box<dyn FnOnce() -> Option<Box<dyn FnOnce()>>>,
}

/// Runs part of a root render as an error boundary. A panic inside it
/// leaves no trace in the build: the components, hooks and mounts it
/// registered drop out, so their state retires when the build ends, as on
/// unmount. The state it read stays recorded, so a change there renders
/// the caller again. A mount queued under it that panics later unmounts
/// the subtree and goes to `on_error`, whose result is then discarded.
pub(crate) fn catch_render<R>(
    on_error: ErrorHandler,
    walk: impl FnOnce() -> R,
) -> Result<R, crate::ui::RenderError> {
    catch(on_error, false, walk)
}

/// [`catch_render`] for a walk that is the whole build.
pub(crate) fn catch_root_render<R>(
    on_error: ErrorHandler,
    walk: impl FnOnce() -> R,
) -> Result<R, crate::ui::RenderError> {
    catch(on_error, true, walk)
}

fn catch<R>(
    on_error: ErrorHandler,
    whole_build: bool,
    walk: impl FnOnce() -> R,
) -> Result<R, crate::ui::RenderError> {
    let scope = Rc::new(BoundaryScope {
        parent: BOUNDARY_STACK.with(|stack| stack.borrow().last().cloned()),
        on_error,
        whole_build,
        subtree: RefCell::default(),
    });
    let boundaries = BOUNDARY_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        stack.push(scope.clone());
        stack.len() - 1
    });
    let contexts = CONTEXT.with(|context| context.borrow().frames.len());
    let mounts = PENDING_MOUNTS.with(|mounts| mounts.borrow().len());
    let global_keys = STORE.with(|store| store.borrow().active_build_global_keys.clone());
    // Everything the walk registers lands in this frame or in the frames
    // above it that the panic left behind.
    let memos = MEMO_STACK.with(|stack| stack.borrow().len());
    if !whole_build {
        MEMO_STACK.with(|stack| stack.borrow_mut().push(MemoFrame::default()));
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(walk));
    BOUNDARY_STACK.with(|stack| stack.borrow_mut().truncate(boundaries));
    let frames = MEMO_STACK.with(|stack| stack.borrow_mut().split_off(memos));
    let payload = match result {
        Ok(out) => {
            // A completed walk leaves only its own frame.
            if let Some(frame) = frames.into_iter().next() {
                propagate_memo_frame(&frame);
                *scope.subtree.borrow_mut() = frame;
            }
            return Ok(out);
        }
        Err(payload) => payload,
    };
    // The walk's frames hold what it registered directly; the memos it
    // completed hold the rest.
    let subtree = if whole_build {
        live_build_frame()
    } else {
        expand_subtree(frames)
    };
    CONTEXT.with(|context| context.borrow_mut().frames.truncate(contexts));
    PENDING_MOUNTS.with(|pending| pending.borrow_mut().truncate(mounts));
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        store.components_rendered_in_build = true;
        store.active_build_global_keys = global_keys;
        subtree
            .live_keys
            .iter()
            .for_each(|k| _ = store.live_keys.remove(k));
        subtree
            .live_global_keys
            .iter()
            .for_each(|k| _ = store.live_global_keys.remove(k));
    });
    LIVE_TIMER_HOOKS.with(|hooks| {
        let mut hooks = hooks.borrow_mut();
        subtree
            .live_timer_hooks
            .iter()
            .for_each(|k| _ = hooks.remove(k));
    });
    LIVE_MOUNT_HOOKS.with(|hooks| {
        let mut hooks = hooks.borrow_mut();
        subtree
            .live_mount_hooks
            .iter()
            .for_each(|k| _ = hooks.remove(k));
    });
    LIVE_VIEWPORT_POINTER_HOOKS.with(|hooks| {
        let mut hooks = hooks.borrow_mut();
        subtree
            .live_viewport_pointer_hooks
            .iter()
            .for_each(|k| _ = hooks.remove(k));
    });
    let reads = MemoFrame {
        state_dependencies: subtree.state_dependencies,
        ..Default::default()
    };
    propagate_memo_frame(&reads);
    Err(crate::ui::RenderError::from_panic(payload))
}

pub fn component_key_token<T: ?Sized + Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn classify_component_key<T: Hash + Any>(value: &T) -> RsxKey {
    let any = value as &dyn Any;
    if let Some(global_key) = any.downcast_ref::<GlobalKey>() {
        return RsxKey::Global(*global_key);
    }
    RsxKey::Local(component_key_token(value))
}

/// Rejects a `GlobalKey` reused within one root render. A description built
/// outside one (event handler, timer) belongs to no build yet.
pub fn register_global_key(global_key: GlobalKey) {
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        if store.build_depth == 0 {
            return;
        }
        if !store.active_build_global_keys.insert(global_key) {
            panic!("duplicate GlobalKey detected in the same build");
        }
    });
}

pub fn with_component_key<R>(key: Option<RsxKey>, f: impl FnOnce() -> R) -> R {
    struct StackGuard;
    impl Drop for StackGuard {
        fn drop(&mut self) {
            COMPONENT_KEY_STACK.with(|stack| {
                let _ = stack.borrow_mut().pop();
            });
        }
    }

    COMPONENT_KEY_STACK.with(|stack| {
        stack.borrow_mut().push(key);
    });
    let _guard = StackGuard;
    f()
}

fn current_rsx_key() -> Option<RsxKey> {
    COMPONENT_KEY_STACK.with(|stack| stack.borrow().last().cloned().flatten())
}

/// Compute a component key from the current parent/root cursor exactly once
/// per invocation, for both the typed API and the type-erased walker.
fn next_component_key_by_type_id(type_id: TypeId) -> ComponentKey {
    const KEYED_PATH_MARKER: usize = usize::MAX;
    const GLOBAL_KEYED_PATH_MARKER: usize = usize::MAX - 1;
    let path = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let component_key = current_rsx_key();
        if let Some(parent) = context.frames.last_mut() {
            let child_index = parent.child_cursor;
            parent.child_cursor += 1;
            if let Some(RsxKey::Global(global_key)) = component_key {
                Rc::<[usize]>::from([GLOBAL_KEYED_PATH_MARKER, global_key.id() as usize])
            } else {
                // One exact-size allocation for the parent path plus the step.
                let parent_path = parent.key.path.iter().copied();
                if let Some(RsxKey::Local(key)) = component_key {
                    parent_path
                        .chain([KEYED_PATH_MARKER, key as usize])
                        .collect()
                } else {
                    parent_path.chain([child_index]).collect()
                }
            }
        } else {
            STORE.with(|store| {
                let mut store = store.borrow_mut();
                let root_index = store.root_cursor;
                store.root_cursor += 1;
                if let Some(RsxKey::Global(global_key)) = component_key {
                    Rc::<[usize]>::from([GLOBAL_KEYED_PATH_MARKER, global_key.id() as usize])
                } else if let Some(RsxKey::Local(key)) = component_key {
                    Rc::<[usize]>::from([KEYED_PATH_MARKER, key as usize])
                } else {
                    Rc::<[usize]>::from([root_index])
                }
            })
        }
    });
    ComponentKey::new(type_id, path)
}

pub fn render_component<T: 'static, R>(f: impl FnOnce() -> R) -> R {
    render_component_by_type_id(TypeId::of::<T>(), f)
}

/// Type-id-driven variant of [`render_component`] for the React parity
/// walker (P2). The `unwrap_components` walker holds a type-erased
/// `ComponentNodeInner` — the concrete `T` is lost, so the frame / live
/// keys / context push machinery is parameterized by `TypeId`.
pub fn render_component_by_type_id<R>(type_id: TypeId, f: impl FnOnce() -> R) -> R {
    render_component_at(next_component_key_by_type_id(type_id), f)
}

const PROP_HOST_PATH_MARKER: usize = usize::MAX - 2;

/// Renders what the props of one element hold, in a frame of its own that may
/// keep state. Its place counts only such elements, so that a prop that comes
/// or goes leaves the state of the components around the element alone.
pub(crate) fn render_prop_host<R>(f: impl FnOnce() -> R) -> R {
    struct PropHost;
    let path = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let (parent, cursor): (&[usize], _) = match context.frames.last_mut() {
            Some(frame) => (&frame.key.path, &mut frame.prop_host_cursor),
            None => (&[], &mut context.root_prop_host_cursor),
        };
        let index = *cursor;
        *cursor += 1;
        parent
            .iter()
            .copied()
            .chain([PROP_HOST_PATH_MARKER, index])
            .collect()
    });
    let key = ComponentKey::new(TypeId::of::<PropHost>(), path);
    // The key of the component around it is not this one's.
    with_component_key(None, || render_component_at(key, f))
}

/// Renders the components in one prop, inside of [`render_prop_host`]. Each
/// prop is a place of its own.
pub(crate) fn render_prop<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let host = &context
            .frames
            .last()
            .expect("render_prop() must be called inside render_prop_host()")
            .key;
        let step = component_key_token(name) as usize;
        let path = host.path.iter().copied().chain([step]).collect();
        let frame = Frame::new(ComponentKey::new(host.type_id, path));
        context.frames.push(frame);
    });
    let out = f();
    CONTEXT.with(|context| {
        let _ = context.borrow_mut().frames.pop();
    });
    out
}

fn render_component_at<R>(key: ComponentKey, f: impl FnOnce() -> R) -> R {
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        store.components_rendered_in_build = true;
        store.live_keys.insert(key.clone());
        if let Some(RsxKey::Global(global_key)) = current_rsx_key() {
            store.live_global_keys.insert(global_key);
            store.global_component_keys.insert(global_key, key.clone());
        }
    });
    memo_stack_record_component_key(&key);
    if let Some(RsxKey::Global(global_key)) = current_rsx_key() {
        memo_stack_record_global_key(global_key);
    }

    CONTEXT.with(|context| {
        context.borrow_mut().frames.push(Frame::new(key.clone()));
    });

    let out = f();

    CONTEXT.with(|context| {
        let _ = context.borrow_mut().frames.pop();
    });

    out
}

/// Render a component with prop-based memoization.
///
/// Semantics (React `memo` equivalent):
/// 1. Compute the `ComponentKey` just like [`render_component`].
/// 2. If the component is NOT marked dirty (its own `use_state` slots are
///    unchanged since the last render) AND the cached props compare equal to
///    `props`, return a clone of the cached `RsxNode` and replay the set of
///    descendant component/global keys and timer hooks so the GC in
///    [`build_scope`] keeps them alive.
/// 3. Otherwise, push a `MemoFrame` and a component `Frame`, invoke `render`,
///    capture all keys registered underneath, store the new `MemoEntry` and
///    return the rendered node.
///
/// The caller is responsible for supplying a `Props` type that is
/// `PartialEq + Clone + 'static`. If two consecutive renders pass structurally
/// equal props, the render closure is skipped entirely and (combined with the
/// reconciler's `Rc::ptr_eq` bailout) the entire subtree is also bypassed
/// during diffing.
pub fn render_memoized_component<T, P>(
    props: P,
    render: impl FnOnce(&P) -> crate::ui::RsxNode,
) -> crate::ui::RsxNode
where
    T: 'static,
    P: PartialEq + Clone + 'static,
{
    render_memoized_component_by_type_id(TypeId::of::<T>(), props, |props| {
        crate::ui::unwrap_components(render(props))
    })
}

/// The walker supplies fully resolved output, including component identity.
pub(crate) fn render_memoized_component_by_type_id<P: PartialEq + 'static>(
    type_id: TypeId,
    props: P,
    render: impl FnOnce(&P) -> crate::ui::RsxNode,
) -> crate::ui::RsxNode {
    let key = next_component_key_by_type_id(type_id);
    let current_key = current_rsx_key();

    // Register this component as live regardless of memo hit / miss — it
    // executed during this build, so its slots must survive the GC sweep.
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        store.components_rendered_in_build = true;
        store.live_keys.insert(key.clone());
        if let Some(RsxKey::Global(global_key)) = current_key {
            store.live_global_keys.insert(global_key);
            store.global_component_keys.insert(global_key, key.clone());
        }
    });
    memo_stack_record_component_key(&key);
    if let Some(RsxKey::Global(global_key)) = current_key {
        memo_stack_record_global_key(global_key);
    }

    // Can we take the fast path? Only if: the component is NOT dirty AND the
    // cached props match the new props.
    let cached_hit = STORE.with(|store| {
        let store = store.borrow();
        if store.dirty_memo_components.contains(&key) {
            return None;
        }
        let entry = store.memo_cache.get(&key)?;
        if entry.volatile || !entry.context_dependencies.matches_current() {
            return None;
        }
        let eq = (entry.props_eq)(&*entry.props, &props as &dyn Any);
        if !eq {
            return None;
        }
        Some((entry.node.clone(), entry.context_dependencies.clone()))
    });

    if let Some((node, contexts)) = cached_hit {
        contexts.replay();
        crate::ui::work_profile::count(|p| p.memo_hits += 1);
        // The enclosing frame already holds this memo's key, which stands for
        // its subtree there; `build_scope` needs every key live.
        replay_memo_subtree(&key);
        return node;
    }

    // Keep a failed render dirty, including a props miss followed by a panic.
    // Only successful publication below can make this memo reusable again.
    STORE.with(|store| store.borrow_mut().dirty_memo_components.insert(key.clone()));

    // Miss — run the render closure under a fresh `MemoFrame` so we can
    // capture every key the render registers directly.
    MEMO_STACK.with(|stack| {
        stack.borrow_mut().push(MemoFrame {
            key: Some(key.clone()),
            context_boundary: super::context::current_epoch(),
            ..Default::default()
        });
    });
    CONTEXT.with(|context| {
        context.borrow_mut().frames.push(Frame::new(key.clone()));
    });

    // P2 (React parity): memo cache stores resolved trees (no
    // `RsxNode::Component` variants). If we cached lazy trees, the cache
    // hit would `Rc::clone` the Component node, sharing its `Rc` with the
    // cached copy — the walker later panics on `Rc::try_unwrap`. Unwrap
    // eagerly inside the memo frame so the component's render subtree
    // is fully flattened before caching and returning.
    let node = render(&props);

    CONTEXT.with(|context| {
        let _ = context.borrow_mut().frames.pop();
    });
    let frame = MEMO_STACK
        .with(|stack| stack.borrow_mut().pop())
        .unwrap_or_default();

    // Nothing propagates: the enclosing frame holds this memo's key, and the
    // entry below holds what it registered.
    let entry = MemoEntry {
        context_dependencies: frame.context_dependencies,
        volatile: frame.volatile,
        props: Box::new(props),
        node: node.clone(),
        props_eq: memo_props_eq::<P>,
        live_keys: frame.live_keys.iter().cloned().collect(),
        live_global_keys: frame.live_global_keys.into_iter().collect(),
        live_timer_hooks: frame.live_timer_hooks.into_iter().collect(),
        live_mount_hooks: frame.live_mount_hooks.into_iter().collect(),
        state_dependencies: frame.state_dependencies.iter().copied().collect(),
        live_viewport_pointer_hooks: frame.live_viewport_pointer_hooks.into_iter().collect(),
    };
    let retired = STORE.with(|store| {
        let mut store = store.borrow_mut();
        store.replace_memo(key, entry, frame.live_keys, frame.state_dependencies)
    });
    drop(retired);

    node
}

pub fn use_state<T: Clone + PartialEq + 'static>(init: impl FnOnce() -> T) -> State<T> {
    use_state_with_dirty_state(init, UiDirtyState::REBUILD)
}

pub fn use_state_with_dirty_state<T: Clone + PartialEq + 'static>(
    init: impl FnOnce() -> T,
    dirty_state: UiDirtyState,
) -> State<T> {
    let (key, slot_index) = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let frame = context
            .frames
            .last_mut()
            .expect("use_state() must be called inside #[component] render");
        let index = frame.state_cursor;
        frame.state_cursor += 1;
        (frame.key.clone(), index)
    });

    let owner_key = key.clone();
    // Run the initializer without holding the store borrow: initial state
    // may hold RSX, and a `GlobalKey` in it registers itself in the store.
    let needs_init = STORE.with(|store| {
        store
            .borrow()
            .slots
            .get(&key)
            .is_none_or(|slots| slots.len() <= slot_index)
    });
    let initial = needs_init.then(init);
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        let alive = store
            .lifetimes
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(true)))
            .clone();
        let slots = store.slots.entry(key).or_default();
        if let Some(value) = initial {
            assert_eq!(
                slots.len(),
                slot_index,
                "use_state initializer must not call hooks"
            );
            let payload = Rc::new(BindingPropPayload::new(
                value,
                dirty_state,
                Some(owner_key.clone()),
                alive,
            ));
            slots.push(Box::new(payload));
        }
        let payload = slots[slot_index]
            .downcast_ref::<Rc<BindingPropPayload<T>>>()
            .unwrap_or_else(|| panic!("use_state slot type mismatch at index {}", slot_index))
            .clone();
        let snapshot = payload.value.borrow().clone();
        State { payload, snapshot }
    })
}

/// A [`NodeRef`](crate::ui::NodeRef) that stays the same across renders.
///
/// Pass it to a host element as `node_ref`. Reading or binding it never
/// triggers a render, so it adds no state dependency.
pub fn use_node_ref() -> crate::ui::NodeRef {
    // The slot is never set; it only keeps the handle alive with the
    // component. `State::get` would record a dependency, the snapshot does not.
    (*use_state(crate::ui::NodeRef::new).snapshot).clone()
}

/// An [`UndoManager`](crate::ui::UndoManager) that stays the same across
/// renders. A component renders again when what it read from the manager, such
/// as [`can_undo`](crate::ui::UndoManager::can_undo), changes.
pub fn use_undo_manager() -> crate::ui::UndoManager {
    // Like the slot of `use_node_ref`, never set.
    (*use_state(crate::ui::UndoManager::new).snapshot).clone()
}

fn use_timer<F>(mode: TimerMode, enabled: bool, duration: Duration, callback: F)
where
    F: FnMut() + 'static,
{
    let (component, hook_index) = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let frame = context
            .frames
            .last_mut()
            .expect("timer hooks must be called inside #[component] render");
        let index = frame.hook_cursor;
        frame.hook_cursor += 1;
        (frame.key.clone(), index)
    });

    let key = TimerHookKey {
        component,
        hook_index,
    };
    LIVE_TIMER_HOOKS.with(|hooks| {
        hooks.borrow_mut().insert(key.clone());
    });
    memo_stack_record_timer_hook(&key);

    TIMER_STORE.with(|timers| {
        let mut timers = timers.borrow_mut();
        let now = now();
        let interval = (mode == TimerMode::Interval).then_some(duration);
        let callback: TimerCallback = Rc::new(RefCell::new(callback));
        match timers.get_mut(&key) {
            Some(entry) => {
                let should_reset =
                    entry.mode != mode || entry.duration != duration || !entry.enabled;
                entry.mode = mode;
                entry.enabled = enabled;
                entry.duration = duration;
                *entry.callback.borrow_mut() = callback;
                if !enabled {
                    entry.timer.cancel();
                } else if should_reset {
                    entry.timer.schedule(now + duration, interval);
                }
            }
            None => {
                let callback = Rc::new(RefCell::new(callback));
                let callback_for_timer = callback.clone();
                let timer = active().timers.register(move || {
                    let callback = callback_for_timer.borrow().clone();
                    let _batch = begin_state_batch();
                    crate::ui::run_callback("a timer", || (callback.borrow_mut())());
                });
                if enabled {
                    timer.schedule(now + duration, interval);
                }
                timers.insert(
                    key,
                    TimerEntry {
                        mode,
                        enabled,
                        duration,
                        timer,
                        callback,
                    },
                );
            }
        }
    });
}

/// Calls `callback` once, `delay` after a render first has `enabled` set.
///
/// Later renders neither restart the wait nor fire it again. It starts anew
/// when a render has another `delay`, or has `enabled` set after one that had
/// it off. Turning it off and on between two renders does not count.
pub fn use_timeout<F>(enabled: bool, delay: Duration, callback: F)
where
    F: FnMut() + 'static,
{
    use_timer(TimerMode::Timeout, enabled, delay, callback);
}

/// Calls `callback` every `interval` while `enabled`. The wait starts anew as
/// that of [`use_timeout`] does.
pub fn use_interval<F>(enabled: bool, interval: Duration, callback: F)
where
    F: FnMut() + 'static,
{
    use_timer(TimerMode::Interval, enabled, interval, callback);
}

fn next_viewport_pointer_hook_key(name: &str) -> ViewportPointerHookKey {
    let (component, hook_index) = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let frame = context
            .frames
            .last_mut()
            .unwrap_or_else(|| panic!("{name}() must be called inside #[component] render"));
        let index = frame.hook_cursor;
        frame.hook_cursor += 1;
        (frame.key.clone(), index)
    });

    let key = ViewportPointerHookKey {
        component,
        hook_index,
    };
    LIVE_VIEWPORT_POINTER_HOOKS.with(|hooks| {
        hooks.borrow_mut().insert(key.clone());
    });
    memo_stack_record_viewport_pointer_hook(&key);
    key
}

pub fn use_viewport_pointer_down<F>(handler: F)
where
    F: FnMut(&ViewportPointerDownEvent) + 'static,
{
    let key = next_viewport_pointer_hook_key("use_viewport_pointer_down");
    VIEWPORT_POINTER_DOWN_HOOKS.with(|store| {
        store
            .borrow_mut()
            .insert(key, Rc::new(RefCell::new(handler)));
    });
}

pub fn use_viewport_pointer_move<F>(handler: F)
where
    F: FnMut(&ViewportPointerMoveEvent) + 'static,
{
    let key = next_viewport_pointer_hook_key("use_viewport_pointer_move");
    VIEWPORT_POINTER_MOVE_HOOKS.with(|store| {
        store
            .borrow_mut()
            .insert(key, Rc::new(RefCell::new(handler)));
    });
}

pub fn use_viewport_pointer_up<F>(handler: F)
where
    F: FnMut(&ViewportPointerUpEvent) + 'static,
{
    let key = next_viewport_pointer_hook_key("use_viewport_pointer_up");
    VIEWPORT_POINTER_UP_HOOKS.with(|store| {
        store
            .borrow_mut()
            .insert(key, Rc::new(RefCell::new(handler)));
    });
}

pub fn use_viewport_pointer_state() -> ViewportPointerState {
    let key = next_viewport_pointer_hook_key("use_viewport_pointer_state");
    VIEWPORT_POINTER_STATE_HOOKS.with(|store| {
        store.borrow_mut().insert(key);
    });
    VIEWPORT_POINTER_STATE.with(|state| state.borrow().clone())
}

pub fn use_viewport_pointer_position() -> Option<(f32, f32)> {
    use_viewport_pointer_state().position
}

pub fn use_viewport_pointer_target() -> Option<EventMetaSnapshot> {
    use_viewport_pointer_state().target
}

pub fn use_viewport_pointer_buttons() -> PointerButtons {
    use_viewport_pointer_state().buttons
}

#[doc(hidden)]
pub fn has_viewport_pointer_hooks() -> bool {
    VIEWPORT_POINTER_DOWN_HOOKS.with(|down| {
        if !down.borrow().is_empty() {
            return true;
        }
        VIEWPORT_POINTER_MOVE_HOOKS.with(|move_hooks| {
            if !move_hooks.borrow().is_empty() {
                return true;
            }
            VIEWPORT_POINTER_UP_HOOKS.with(|up| !up.borrow().is_empty())
        })
    })
}

fn has_viewport_pointer_state_hooks() -> bool {
    VIEWPORT_POINTER_STATE_HOOKS.with(|hooks| !hooks.borrow().is_empty())
}

fn notify_viewport_pointer_state_changed() {
    if has_viewport_pointer_state_hooks() {
        STATE_DIRTY.with(|dirty| dirty.set(dirty.get().union(UiDirtyState::REBUILD)));
        let owners = VIEWPORT_POINTER_STATE_HOOKS.with(|hooks| {
            hooks
                .borrow()
                .iter()
                .map(|key| key.component.clone())
                .collect::<FxHashSet<_>>()
        });
        STORE.with(|store| {
            let mut store = store.borrow_mut();
            let mut affected = FxHashSet::default();
            for owner in owners {
                store.collect_owner_memos(&owner, &mut affected);
            }
            store.invalidate_memos(affected);
        });
        request_state_wakeup();
    }
}

#[doc(hidden)]
pub fn dispatch_viewport_pointer_down_hook(event: ViewportPointerDownEvent) {
    let _batch = begin_state_batch();
    let callbacks = VIEWPORT_POINTER_DOWN_HOOKS.with(|store| {
        store
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<ViewportPointerDownCallback>>()
    });
    VIEWPORT_POINTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.position = Some((event.pointer.viewport_x, event.pointer.viewport_y));
        state.buttons = event.pointer.buttons;
        state.target = Some(event.meta.clone());
        state.latest_down = Some(event.clone());
    });
    notify_viewport_pointer_state_changed();
    for callback in callbacks {
        crate::ui::run_callback("a viewport pointer hook", || {
            (callback.borrow_mut())(&event)
        });
    }
}

#[doc(hidden)]
pub fn dispatch_viewport_pointer_move_hook(event: ViewportPointerMoveEvent) {
    let _batch = begin_state_batch();
    let callbacks = VIEWPORT_POINTER_MOVE_HOOKS.with(|store| {
        store
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<ViewportPointerMoveCallback>>()
    });
    VIEWPORT_POINTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.position = Some((event.pointer.viewport_x, event.pointer.viewport_y));
        state.buttons = event.pointer.buttons;
        state.target = Some(event.meta.clone());
        state.latest_move = Some(event.clone());
    });
    notify_viewport_pointer_state_changed();
    for callback in callbacks {
        crate::ui::run_callback("a viewport pointer hook", || {
            (callback.borrow_mut())(&event)
        });
    }
}

#[doc(hidden)]
pub fn dispatch_viewport_pointer_up_hook(event: ViewportPointerUpEvent) {
    let _batch = begin_state_batch();
    let callbacks = VIEWPORT_POINTER_UP_HOOKS.with(|store| {
        store
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<ViewportPointerUpCallback>>()
    });
    VIEWPORT_POINTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.position = Some((event.pointer.viewport_x, event.pointer.viewport_y));
        state.buttons = event.pointer.buttons;
        state.target = Some(event.meta.clone());
        state.latest_up = Some(event.clone());
    });
    notify_viewport_pointer_state_changed();
    for callback in callbacks {
        crate::ui::run_callback("a viewport pointer hook", || {
            (callback.borrow_mut())(&event)
        });
    }
}

/// Run a mount callback exactly once when the component first renders. If
/// `mount` returns a closure, that closure is registered as cleanup and runs
/// when the component unmounts. Subsequent re-renders of the same component
/// are no-ops.
pub fn use_mount<F, R>(mount: F)
where
    F: FnOnce() -> R + 'static,
    R: MountCleanup + 'static,
{
    let (component, hook_index) = CONTEXT.with(|context| {
        let mut context = context.borrow_mut();
        let frame = context
            .frames
            .last_mut()
            .expect("use_mount() must be called inside #[component] render");
        let index = frame.hook_cursor;
        frame.hook_cursor += 1;
        (frame.key.clone(), index)
    });

    let key = MountHookKey {
        component,
        hook_index,
    };
    LIVE_MOUNT_HOOKS.with(|hooks| {
        hooks.borrow_mut().insert(key.clone());
    });
    MEMO_STACK.with(|stack| {
        if let Some(frame) = stack.borrow_mut().last_mut() {
            frame.live_mount_hooks.insert(key.clone());
        }
    });

    let is_first = MOUNT_STORE.with(|store| {
        let mut store = store.borrow_mut();
        if store.contains_key(&key) {
            false
        } else {
            store.insert(key.clone(), MountEntry { cleanup: None });
            true
        }
    });

    if !is_first {
        return;
    }

    let pending = PendingMount {
        key,
        boundary: BOUNDARY_STACK.with(|stack| stack.borrow().last().cloned()),
        mount: Box::new(move || mount().into_cleanup()),
    };
    PENDING_MOUNTS.with(|queue| queue.borrow_mut().push(pending));
}

fn drain_pending_mounts() {
    loop {
        let batch = PENDING_MOUNTS.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
        if batch.is_empty() {
            break;
        }
        for pending in batch {
            // A failed mount before this one may have unmounted it.
            if !MOUNT_STORE.with(|store| store.borrow().contains_key(&pending.key)) {
                continue;
            }
            let cleanup =
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(pending.mount)) {
                    Ok(cleanup) => cleanup,
                    Err(payload) => {
                        fail_mount(pending.boundary, payload);
                        continue;
                    }
                };
            MOUNT_STORE.with(|store| {
                let mut store = store.borrow_mut();
                if let Some(entry) = store.get_mut(&pending.key) {
                    entry.cleanup = cleanup;
                } else if let Some(cleanup) = cleanup {
                    // The mount itself unmounted the component; honor symmetry.
                    crate::ui::run_callback("a mount cleanup", cleanup);
                }
            });
        }
    }
}

/// A mount panicked after its walk: unmounts the subtree of the boundary
/// around it and reports to that boundary, which renders again next frame;
/// the root boundary's render ends with nothing, so it asks for no other.
/// A boundary whose handler panics passes the error to the one around it.
/// Without any boundary the panic continues.
fn fail_mount(boundary: Option<Rc<BoundaryScope>>, payload: Box<dyn Any + Send>) {
    let Some(mut scope) = boundary else {
        std::panic::resume_unwind(payload);
    };
    let mut error = crate::ui::RenderError::from_panic(payload);
    loop {
        retire_subtree(&scope.subtree());
        let report = std::panic::AssertUnwindSafe(|| drop((scope.on_error)(&error)));
        let Err(payload) = std::panic::catch_unwind(report) else {
            break;
        };
        let Some(parent) = scope.parent.clone() else {
            std::panic::resume_unwind(payload);
        };
        error = crate::ui::RenderError::from_panic(payload);
        scope = parent;
    }
    if !scope.whole_build {
        PENDING_REBUILD.set(true);
        request_state_wakeup();
    }
}

/// Unmounts what a walk registered, outside a build: its state, memos,
/// timers and hooks go, mount cleanups run, and the memos whose cached
/// output holds it render again.
fn retire_subtree(subtree: &MemoFrame) {
    let mut retired_slots = Vec::new();
    let mut retired_memos = Vec::new();
    STORE.with(|store| {
        let mut store = store.borrow_mut();
        let mut affected = FxHashSet::default();
        for key in &subtree.live_keys {
            store.collect_owner_memos(key, &mut affected);
            if let Some(alive) = store.lifetimes.remove(key) {
                alive.set(false);
            }
            if let Some(slots) = store.slots.remove(key) {
                retired_slots.extend(slots);
            }
            if let Some(entry) = store.remove_memo(key) {
                retired_memos.push(entry);
            }
        }
        for key in &subtree.live_global_keys {
            store.global_component_keys.remove(key);
        }
        affected.retain(|key| !subtree.live_keys.contains(key));
        store.invalidate_memos(affected);
    });
    let retired_mounts: Vec<_> = MOUNT_STORE.with(|mounts| {
        let mut mounts = mounts.borrow_mut();
        subtree
            .live_mount_hooks
            .iter()
            .filter_map(|key| mounts.remove(key))
            .collect()
    });
    TIMER_STORE.with(|timers| {
        let mut timers = timers.borrow_mut();
        subtree
            .live_timer_hooks
            .iter()
            .for_each(|key| _ = timers.remove(key));
    });
    let hooks = &subtree.live_viewport_pointer_hooks;
    VIEWPORT_POINTER_DOWN_HOOKS
        .with(|store| hooks.iter().for_each(|k| _ = store.borrow_mut().remove(k)));
    VIEWPORT_POINTER_MOVE_HOOKS
        .with(|store| hooks.iter().for_each(|k| _ = store.borrow_mut().remove(k)));
    VIEWPORT_POINTER_UP_HOOKS
        .with(|store| hooks.iter().for_each(|k| _ = store.borrow_mut().remove(k)));
    VIEWPORT_POINTER_STATE_HOOKS
        .with(|store| hooks.iter().for_each(|k| _ = store.borrow_mut().remove(k)));
    // User destructors and mount cleanups must run without a borrowed store.
    drop(retired_memos);
    drop(retired_slots);
    drop(retired_mounts);
}

/// Earliest component timer or retained viewport animation deadline on this
/// thread. Inside a viewport scope this only considers its own deadlines.
pub fn next_timer_deadline() -> Option<Instant> {
    let mut earliest = None;
    for_live_runtimes(|runtime| {
        // No waiting makes the time of a stopped clock come.
        let runs = runtime.stopped_clock.get().is_none();
        let deadline = runs.then(|| runtime.timers.next_deadline()).flatten();
        earliest = earliest.into_iter().chain(deadline).min();
    });
    earliest
}

/// Drive the active viewport, or all runtimes on this thread from a host loop.
/// Timers whose owners have unmounted or been dropped are canceled. What other
/// threads sent through a [`ui_channel`] arrives here as well, so call it each
/// time the loop wakes up. A viewport on which
/// [`advance`](crate::view::Viewport::advance) was called stays at its own time.
pub fn run_due_timers(now: Instant) {
    // A host-only binding may never be mounted. Its updates still need
    // a batch boundary in the host event loop, outside any window.
    flush_host_updates();
    for_live_runtimes(|runtime| {
        deliver_channel_values();
        // One whose clock stands still goes by that.
        runtime
            .timers
            .run_due(runtime.stopped_clock.get().unwrap_or(now));
    });
}

pub(crate) fn flush_host_updates() {
    if active_owner().is_none() && PENDING_STATE.with(|q| !q.borrow().is_empty()) {
        flush_state_updates();
    }
}

pub(crate) fn app_redraw_pending() -> bool {
    has_redraw_action()
}

pub(crate) fn request_timer_redraw() {
    request_state_wakeup();
}

fn global_payload_with_init<T: Clone + PartialEq + 'static>(
    init: impl FnOnce() -> T,
) -> Rc<BindingPropPayload<T>> {
    let mut init_opt = Some(init);
    GLOBAL_STORE.with(|store| {
        let mut store = store.borrow_mut();
        let type_id = TypeId::of::<T>();
        if !store.contains_key(&type_id) {
            let value = (init_opt
                .take()
                .expect("global_state initializer should only run once"))();
            let payload = Rc::new(BindingPropPayload::new(
                value,
                UiDirtyState::REBUILD,
                None,
                Rc::new(Cell::new(true)),
            ));
            store.insert(type_id, Box::new(payload));
        }
        store[&type_id]
            .downcast_ref::<Rc<BindingPropPayload<T>>>()
            .unwrap_or_else(|| panic!("global_state type mismatch for {:?}", type_id))
            .clone()
    })
}

fn global_payload<T: Clone + PartialEq + 'static>() -> Option<Rc<BindingPropPayload<T>>> {
    GLOBAL_STORE.with(|store| {
        let store = store.borrow();
        let type_id = TypeId::of::<T>();
        let value = store.get(&type_id)?;
        Some(
            value
                .downcast_ref::<Rc<BindingPropPayload<T>>>()
                .unwrap_or_else(|| panic!("global_state type mismatch for {:?}", type_id))
                .clone(),
        )
    })
}

/// Shared by components in the current viewport, keyed by type. Calls outside
/// a viewport use the standalone runtime. Hosts can select an owner with
/// [`Viewport::with_ui_runtime`](crate::view::Viewport::with_ui_runtime).
pub fn global_state<T: Clone + PartialEq + 'static>(init: impl FnOnce() -> T) -> GlobalState<T> {
    GlobalState::from_payload(global_payload_with_init(init))
}

#[allow(non_snake_case)]
pub fn globalState<T: Clone + PartialEq + 'static>(init: impl FnOnce() -> T) -> GlobalState<T> {
    global_state(init)
}

pub fn use_global_state<T: Clone + PartialEq + 'static>() -> GlobalState<T> {
    let payload = global_payload::<T>().unwrap_or_else(|| {
        panic!(
            "use_global_state::<{}>() called before global_state/globalState initialization",
            std::any::type_name::<T>()
        )
    });
    GlobalState::from_payload(payload)
}

#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod tests;

/// Register the wakeup for the current UI runtime.
pub(crate) fn set_redraw_callback<F>(callback: F)
where
    F: Fn() + 'static,
{
    REDRAW_CALLBACK.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(callback));
    });
    WAKE_REQUESTED.set(false);
    if peek_state_dirty().has_any() || has_frame_request() {
        request_state_wakeup();
    }
}

#[cfg(test)]
pub(crate) fn clear_redraw_callback() {
    REDRAW_CALLBACK.with(|slot| {
        *slot.borrow_mut() = None;
    });
    WAKE_REQUESTED.set(false);
}

/// True when any element queued a transition/animation request since the
/// last [`take_transition_requests_pending`]. The per-frame request
/// collection walks visit the whole tree; this flag lets idle frames skip
/// them entirely.
pub(crate) fn transition_requests_pending() -> bool {
    TRANSITION_REQUESTS_PENDING.with(|cell| cell.get())
}

pub(crate) fn take_transition_requests_pending() -> bool {
    TRANSITION_REQUESTS_PENDING.with(|cell| cell.replace(false))
}

pub(crate) fn mark_transition_requests_pending() {
    TRANSITION_REQUESTS_PENDING.with(|cell| cell.set(true));
}

pub fn peek_state_dirty() -> UiDirtyState {
    PENDING_STATE.with(|queue| {
        queue.borrow().iter().fold(
            with_pending_rebuild(STATE_DIRTY.with(Cell::get)),
            |dirty, state| dirty.union(state.dirty()),
        )
    })
}

pub fn take_state_dirty() -> UiDirtyState {
    with_pending_rebuild(STATE_DIRTY.with(|dirty| dirty.replace(UiDirtyState::NONE)))
}

/// `dirty` plus a rebuild a build asked for, which only a build clears.
fn with_pending_rebuild(dirty: UiDirtyState) -> UiDirtyState {
    if PENDING_REBUILD.get() {
        dirty.union(UiDirtyState::REBUILD)
    } else {
        dirty
    }
}

impl<T: Clone + PartialEq + 'static> IntoPropValue for Binding<T> {
    fn into_prop_value(self) -> PropValue {
        self.prop_payload.track();
        let cached = self.prop_payload.prop_view.borrow().upgrade();
        let view = cached
            .filter(|view| Rc::ptr_eq(&view.snapshot, &self.snapshot))
            .unwrap_or_else(|| {
                let view = Rc::new(BindingPropView {
                    payload: self.prop_payload.clone(),
                    snapshot: self.snapshot,
                });
                *self.prop_payload.prop_view.borrow_mut() = Rc::downgrade(&view);
                view
            });
        PropValue::Shared(SharedPropValue::new(view))
    }
}

impl<T: Clone + PartialEq + 'static> FromPropValue for Binding<T> {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        match value {
            PropValue::Shared(shared) => {
                let erased = shared.value();
                if let Ok(view) = Rc::downcast::<BindingPropView<T>>(erased.clone()) {
                    view.payload.track();
                    return Ok(Self {
                        prop_payload: view.payload.clone(),
                        snapshot: view.snapshot.clone(),
                    });
                }
                let cell = Rc::downcast::<RefCell<T>>(erased)
                    .map_err(|_| "expected Binding value with matching type".to_string())?;
                Ok(Self::from_cell(cell, UiDirtyState::REBUILD))
            }
            _ => Err("expected Binding value".to_string()),
        }
    }
}
