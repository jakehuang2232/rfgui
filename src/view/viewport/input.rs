use super::*;
use crate::platform::WheelPhase;
use crate::time::Duration;
use crate::view::node_arena::NodeArena;

pub use crate::platform::input::PlatformPointerButton as PointerButton;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewportDebugOptions {
    pub trace_fps: bool,
    pub trace_render_time: bool,
    pub trace_layout_detail: bool,
    pub trace_compile_detail: bool,
    pub trace_execute_detail: bool,
    pub geometry_overlay: bool,
    /// Outline every kept texture, colored by what this frame did with it.
    pub retained_auto_overlay: bool,
    /// Which surface actions the overlay shows.
    pub retained_auto_show_reuse: bool,
    pub retained_auto_show_reraster: bool,
    pub retained_auto_show_transient: bool,
}

impl Default for ViewportDebugOptions {
    fn default() -> Self {
        Self {
            trace_fps: false,
            trace_render_time: false,
            trace_layout_detail: false,
            trace_compile_detail: false,
            trace_execute_detail: false,
            geometry_overlay: false,
            retained_auto_overlay: false,
            retained_auto_show_reuse: true,
            retained_auto_show_reraster: true,
            retained_auto_show_transient: true,
        }
    }
}

impl ViewportDebugOptions {
    pub(super) fn from_env() -> Self {
        Self {
            trace_fps: std::env::var("RFGUI_TRACE_FPS").is_ok(),
            trace_render_time: std::env::var("RFGUI_TRACE_RENDER_TIME").is_ok(),
            trace_layout_detail: std::env::var("RFGUI_TRACE_LAYOUT_DETAIL").is_ok(),
            trace_compile_detail: std::env::var("RFGUI_TRACE_COMPILE_DETAIL").is_ok(),
            trace_execute_detail: std::env::var("RFGUI_TRACE_EXECUTE_DETAIL").is_ok(),
            geometry_overlay: std::env::var("RFGUI_DEBUG_GEOMETRY_OVERLAY").is_ok(),
            retained_auto_overlay: std::env::var("RFGUI_DEBUG_RETAINED_AUTO").is_ok(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct InputState {
    pub wheel: WheelRun,
    pub selects: Vec<u64>,
    pub gestures: super::gestures::GestureState,
    pub contacts: Vec<super::contacts::ActiveContact>,
    pub pointer_capture_node_id: Option<crate::view::node_arena::NodeKey>,
    pub hovered_node_id: Option<crate::view::node_arena::NodeKey>,
    pub pointer_position_viewport: Option<(f32, f32)>,
    pub pointer: PointerSample,
    // The compatibility stream has one owner until its last button is released.
    pub pointer_owner: Option<(PointerType, u64)>,
    pub cancelled_mouse_buttons: FxHashSet<(u64, PointerButton)>,
    pub click_moved: bool,
    pub pending_click: Option<PendingClick>,
    pub keyboard_press: Option<super::activation::KeyboardPress>,
    /// Alt went down, and nothing else since.
    pub menu_key: bool,
    /// Last fired click, kept to compute `click_count` for consecutive
    /// clicks. Reset once the double-click window closes or the pointer
    /// drifts beyond the slop radius.
    pub last_click: Option<LastClick>,
    pub pressed_pointer_buttons: FxHashSet<PointerButton>,
    pub shortcut_keys: rustc_hash::FxHashMap<
        crate::platform::Key,
        (Option<crate::ui::NodeId>, crate::platform::Modifiers),
    >,
    pub pressed_keys: FxHashSet<String>,
    pub modifiers: crate::platform::Modifiers,
    /// Active drag operation, `Some` from the moment
    /// [`crate::ui::EventViewport::start_drag`] is applied until the
    /// pointer_up that releases the drag. Normal pointer_move /
    /// pointer_up dispatch paths check this and route to drag events
    /// instead.
    pub drag_state: Option<DragState>,
    /// Dragged in from another app, and the nodes under it as in
    /// [`DragState::over`].
    pub incoming_drag: Option<(crate::ui::DataTransfer, Vec<NodeId>)>,
    /// Elements whose hover change moved a field their descendants inherit;
    /// [`Viewport::recascade_hover_text`](super::Viewport) recascades their
    /// text.
    pub hover_text_recascade: Vec<crate::view::node_arena::NodeKey>,
}

/// Without wheel events for this long, the next one starts a new run.
const WHEEL_PAUSE: Duration = Duration::from_millis(500);
/// So does one this far from where the run started, in logical pixels.
const WHEEL_REACH: f32 = 10.;

/// Wheel events that belong together, such as those of one swipe and the
/// momentum after it. Most platforms do not tell when either starts, so what
/// counts is the same for all: the time between events, and the place.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct WheelRun {
    /// The root and the element that get the events.
    pub target: Option<(NodeId, NodeId)>,
    /// What scrolls on each axis, x first, once something did.
    pub containers: [Option<NodeId>; 2],
    start: (f32, f32),
    last: Option<Instant>,
}

impl WheelRun {
    /// Takes in an event, which may be the first of a new run.
    pub fn advance(
        &mut self,
        arena: &NodeArena,
        phase: WheelPhase,
        (x, y): (f32, f32),
        now: Instant,
    ) {
        let goes_on = match phase {
            WheelPhase::Began => false,
            // It belongs to the swipe before it, wherever the pointer is now.
            WheelPhase::Momentum => true,
            WheelPhase::Changed | WheelPhase::Ended => {
                // Such as after a change of the page, which can scroll at once.
                let is_lost = |key: &NodeId| !arena.interactive(*key);
                !self.containers.iter().flatten().any(is_lost)
                    && (x - self.start.0).hypot(y - self.start.1) < WHEEL_REACH
                    && (self.last)
                        .is_some_and(|last| now.saturating_duration_since(last) < WHEEL_PAUSE)
            }
        };
        if !goes_on {
            *self = Self {
                start: (x, y),
                ..Self::default()
            };
        }
        self.last = Some(now);
    }
}

/// Who moves a drag along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragCarrier {
    #[default]
    Viewport,
    /// Outside the window, but the platform did not take it.
    Refused,
    /// The host reports with `dispatch_app_drag`, instead of the pointer.
    System,
}

/// Per-drag engine state. Lives inside [`InputState`] for the lifetime
/// of one drag gesture. Pointer_move / pointer_up paths consult this
/// to route `DragOver` / `DragLeave` / `Drop` / `DragEnd` instead of
/// their normal dispatchers.
#[derive(Debug, Clone)]
pub struct DragState {
    pub source_id: crate::view::node_arena::NodeKey,
    pub data: crate::ui::DataTransfer,
    pub carrier: DragCarrier,
    /// The node under the drag and its ancestors, from the inside out. Kept
    /// whole, as the innermost may be gone by the time the drag leaves.
    pub over: Vec<crate::view::node_arena::NodeKey>,
    /// Drop effect chosen by the last handler (or `None` if no target
    /// accepted). Fed into `DropEvent` / `DragEndEvent.effect`.
    pub last_drop_effect: Option<crate::ui::DragEffect>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PointerSample {
    pub id: u64,
    pub kind: PointerType,
    pub timestamp: Option<Instant>,
    pub pressure: f32,
}

impl Default for PointerSample {
    fn default() -> Self {
        Self {
            id: 0,
            kind: PointerType::Mouse,
            timestamp: None,
            pressure: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PendingClick {
    pub pointer_id: u64,
    pub pointer_type: PointerType,
    pub button: PointerButton,
    pub target_id: crate::view::node_arena::NodeKey,
    pub viewport_x: f32,
    pub viewport_y: f32,
    pub count: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct LastClick {
    pub pointer_id: u64,
    pub pointer_type: PointerType,
    pub button: PointerButton,
    pub target_id: crate::view::node_arena::NodeKey,
    pub viewport_x: f32,
    pub viewport_y: f32,
    pub timestamp: crate::time::Instant,
    pub count: u32,
}

/// Multi-click interval. Matches the common desktop default (Windows/macOS
/// both use ~500ms). Two clicks closer than this on the same target and
/// within [`CLICK_COUNT_MAX_TRAVEL_SQ`] increment the click count.
pub(super) const CLICK_COUNT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
/// Max squared pointer travel (logical px²) between consecutive clicks to
/// still count as a multi-click. Same slop radius as the down/up click
/// validity check.
pub(super) const CLICK_COUNT_MAX_TRAVEL_SQ: f32 = 25.0;

/// Compute the next `click_count` given the previously recorded click (if
/// any) and the new click's metadata. Resets to `1` when the time or
/// distance threshold is exceeded, or when the button/target changes.
pub(super) fn compute_click_count(
    previous: Option<LastClick>,
    button: PointerButton,
    target_id: crate::view::node_arena::NodeKey,
    viewport_x: f32,
    viewport_y: f32,
    now: crate::time::Instant,
) -> u32 {
    let Some(prev) = previous else { return 1 };
    if prev.button != button || prev.target_id != target_id {
        return 1;
    }
    if now.duration_since(prev.timestamp) > CLICK_COUNT_INTERVAL {
        return 1;
    }
    if distance_sq(viewport_x, viewport_y, prev.viewport_x, prev.viewport_y)
        > CLICK_COUNT_MAX_TRAVEL_SQ
    {
        return 1;
    }
    prev.count.saturating_add(1)
}

pub(super) fn is_valid_click_candidate(
    pending_click: PendingClick,
    button: PointerButton,
    hit_target: Option<crate::view::node_arena::NodeKey>,
    up_x: f32,
    up_y: f32,
) -> bool {
    if pending_click.button != button {
        return false;
    }
    if hit_target != Some(pending_click.target_id) {
        return false;
    }
    const CLICK_MAX_TRAVEL_SQ: f32 = 25.0;
    distance_sq(
        up_x,
        up_y,
        pending_click.viewport_x,
        pending_click.viewport_y,
    ) <= CLICK_MAX_TRAVEL_SQ
}

fn distance_sq(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x1 - x2;
    let dy = y1 - y2;
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests;
