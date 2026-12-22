#![allow(missing_docs)]
use rustc_hash::{FxHashMap, FxHashSet};

pub(crate) mod allocation_errors;
#[cfg(test)]
mod artifact_style_pipeline_test_support;
#[cfg(test)]
pub(crate) use artifact_style_pipeline_test_support::{
    layout_artifact_style_scene_for_test, record_rendered_frame_for_test,
};
#[cfg(test)]
mod asset_loader_tests;
#[cfg(test)]
mod clipboard_tests;
mod composite_layer_geometry;
mod compositor_sync;
mod contacts;
mod gestures;
mod scroll_chain;
pub use gestures::GestureConfig;
mod debug;
pub(crate) mod dispatch;
mod dispatch_scope;
mod focus;
mod semantics;
pub use semantics::{
    SemanticAction, SemanticChanges, SemanticEditor, SemanticId, SemanticNode, SemanticTree,
};
mod text_input;
pub use text_input::TextInputSession;
mod activation;
#[cfg(test)]
mod host_focus_tests;
mod keyboard;
mod navigation;
pub(crate) use dispatch_scope::DispatchScene;
pub use navigation::{
    FocusBoundary, FocusDirection, FocusNavigationContext, FocusNavigator, TreeOrderNavigator,
};
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod focus_visual_tests;
mod frame;
mod frame_streams;
mod gpu_errors;
mod gpu_resources;
#[cfg(test)]
mod incremental_tests;
mod input;
#[cfg(test)]
mod interaction_tests;
mod lifecycle;
#[cfg(test)]
mod modal_tests;
mod rect_instances;
mod render;
mod scene_targets;
mod text_globals;
mod texture_composite_draws;
#[cfg(test)]
pub(crate) use render::{
    AutoArtifactSurfaceEmissionForTest, emit_retained_auto_artifact_surface_for_test,
};
#[cfg(test)]
mod runtime_isolation_tests;
pub(crate) mod scene_helpers;
mod scroll_transfer;
#[cfg(test)]
mod state_queue_tests;
#[cfg(any())]
mod tests;
pub(crate) mod transitions_tick;

use crate::style::{ColorLike, Cursor, HexColor, PropertyId, Style};
use crate::time::Instant;
use crate::transition::{
    AnimationPlugin, CHANNEL_LAYOUT_HEIGHT, CHANNEL_LAYOUT_WIDTH, CHANNEL_LAYOUT_X,
    CHANNEL_LAYOUT_Y, CHANNEL_SCROLL_X, CHANNEL_SCROLL_Y, CHANNEL_VISUAL_X, CHANNEL_VISUAL_Y,
    ChannelId, ClaimMode, LayoutTransitionPlugin, ScrollAxis, ScrollTransition,
    ScrollTransitionPlugin, StyleField, StyleTransitionPlugin, StyleValue, TrackKey, TrackTarget,
    Transition, TransitionFrame, TransitionHost, TransitionPluginId, VisualTransitionPlugin,
};
use crate::ui::{
    BlurEvent, ClickEvent, EventCommand, EventMeta, FocusEvent, ImePreeditEvent, KeyDownEvent,
    KeyEventData, KeyUpEvent, NodeId, Patch, PointerButtons as UiPointerButtons, PointerDownEvent,
    PointerEventData, PointerMoveEvent, PointerUpEvent, PropValue, RsxNode, TextInputEvent,
    peek_state_dirty, take_state_dirty,
};
use crate::view::ElementStylePropSchema;
use crate::view::frame_graph::scene::targets::retain::RetainedTargets;
use crate::view::frame_graph::texture_resource::TextureDesc;
use crate::view::frame_graph::{AllocationId, BufferDesc, FrameGraph};
use crate::view::render_pass::render_target::{OffscreenRenderTargetPool, RenderTargetBundle};

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use wgpu::util::StagingBelt;
use wgpu::{Instance, Queue, TextureUsages};

use self::debug::{
    PostLayoutTransitionResult, TraceRenderNode, build_compile_trace_nodes,
    build_debug_overlay_geometry, build_execute_detail_trace_nodes, build_layout_place_trace_nodes,
    build_text_measure_trace_nodes, format_trace_render_tree, style_field_requires_relayout,
};
pub use self::dispatch::{
    dispatch_click_from_hit_test, dispatch_pointer_down_from_hit_test,
    dispatch_pointer_move_from_hit_test, dispatch_pointer_up_from_hit_test,
    dispatch_scroll_from_hit_test, get_scroll_offset_by_id, nearest_viewport_clip_ancestor_id,
    set_scroll_offset_by_id,
};
use self::frame::{
    BeginFrameProfile, EndFrameProfile, FrameDisposition, FrameState, FrameStats, FrameTimings,
    LayoutPassResult,
};
pub use self::frame::{FrameParts, FrontendProfile};
use self::input::{DragState, InputState, PendingClick, is_valid_click_candidate};
pub use self::input::{PointerButton, ViewportDebugOptions};
use self::transitions_tick::active_channels_by_node;
use crate::app::App;
use crate::platform::{
    Modifiers, PlatformImePreedit, PlatformKeyEvent, PlatformPointerEvent,
    PlatformPointerEventKind, PlatformRequests, PlatformTextInput, PlatformWheelEvent, PointerType,
};

pub use crate::platform::WindowHandle;

pub type Window = Arc<dyn WindowHandle + Send + Sync>;

/// How the viewport should pick a surface format from the adapter's
/// capabilities. Native normally prefers sRGB; the browser surface on wasm
/// usually wants a non-sRGB format for correct color reproduction. The
/// preference is data — the viewport itself has no `cfg(wasm32)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceFormatPreference {
    PreferSrgb,
    PreferNonSrgb,
}

impl Default for SurfaceFormatPreference {
    fn default() -> Self {
        Self::PreferSrgb
    }
}

pub struct ViewportControl<'a> {
    viewport: &'a mut Viewport,
    dispatch_scene: Option<&'a DispatchScene>,
}

impl<'a> ViewportControl<'a> {
    pub fn new(viewport: &'a mut Viewport) -> Self {
        Self {
            viewport,
            dispatch_scene: None,
        }
    }

    fn for_dispatch(viewport: &'a mut Viewport, scene: &'a DispatchScene) -> Self {
        Self {
            viewport,
            dispatch_scene: Some(scene),
        }
    }

    pub fn request_redraw(&mut self) {
        self.viewport.request_redraw();
    }

    pub fn set_scroll_transition(&mut self, transition: ScrollTransition) {
        self.viewport.transitions.scroll_transition = transition;
    }

    pub fn set_selects(&mut self, selects: Vec<u64>) {
        self.viewport.set_selects(selects);
    }

    pub fn start_scroll_track(
        &mut self,
        target: TrackTarget,
        axis: ScrollAxis,
        from: f32,
        to: f32,
    ) -> bool {
        self.viewport.start_scroll_track(target, axis, from, to)
    }

    pub fn cancel_scroll_track(&mut self, target: TrackTarget, axis: ScrollAxis) {
        self.viewport.cancel_scroll_track(target, axis);
    }

    pub fn set_pointer_capture(&mut self, node_id: crate::view::node_arena::NodeKey) {
        if let Some(scene) = self.dispatch_scene {
            if self.viewport.has_host_focus() && scene.arena().interactive(node_id) {
                self.viewport.input_state.pointer_capture_node_id = Some(node_id);
            }
        } else {
            self.viewport.set_pointer_capture_node_id(Some(node_id));
        }
    }

    pub fn release_pointer_capture(&mut self, node_id: crate::view::node_arena::NodeKey) {
        if self.viewport.pointer_capture_node_id() == Some(node_id) {
            self.viewport.set_pointer_capture_node_id(None);
        }
    }

    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        self.viewport.set_clipboard_text(text);
    }

    pub fn clipboard_text(&mut self) -> Option<String> {
        self.viewport.clipboard_text()
    }

    pub fn set_debug_options(&mut self, options: ViewportDebugOptions) {
        self.viewport.set_debug_options(options);
    }

    pub fn set_msaa_sample_count(&mut self, sample_count: u32) {
        self.viewport.set_msaa_sample_count(sample_count);
    }

    pub fn release_render_resource_caches(&mut self) {
        self.viewport.release_render_resource_caches();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFrameResult {
    Ok,
    NeedsRetry,
}

pub struct Viewport {
    runtime: crate::ui::ViewportRuntime,
    resource_redraw: super::resource_redraw::ResourceRedraw,
    style: Style,
    clear_color: Box<dyn ColorLike>,
    scale_factor: f32,
    logical_width: f32,
    logical_height: f32,
    gpu: GpuContext,
    frame: FrameRuntime,
    pending_size: Option<(u32, u32)>,
    needs_reconfigure: bool,
    redraw_requested: bool,
    debug_options: ViewportDebugOptions,
    compositor: CompositorState,
    input_state: InputState,
    gesture_config: GestureConfig,
    wheel_config: crate::app::WheelConfig,
    clipboard_fallback: Option<String>,
    focus: focus::FocusManager,
    scene: SceneState,
    transitions: TransitionRuntime,
    cursor_override: Option<Cursor>,
    last_recorded_cursor: Option<Cursor>,
    pending_platform_requests: PlatformRequests,
    /// Set inside `render_rsx` whenever any transition or
    /// animation plugin reports `keep_running`. Cleared at the start of
    /// every render. Hosts query this via `is_animating()` to decide
    /// whether to pump another frame immediately or idle.
    is_animating: bool,
    animation_timer: Option<crate::time::timers::Timer>,
    /// Final request observed after the preceding frame's layout/resources.
    scheduled_animation_request: super::base_component::AnimationFrameRequest,
    animation_redraw_pending: std::rc::Rc<std::cell::Cell<bool>>,
    app: Option<Box<dyn App>>,
    cached_rsx: Option<RsxNode>,
    needs_rebuild: bool,
    ready_dispatched: bool,
}

impl Drop for Viewport {
    fn drop(&mut self) {
        crate::view::render_pass::release_scoped_resources(self.render_resource_scope_id());
        // Only release the process-wide cache entries owned by this Viewport.
        // Calling `release_render_resource_caches` here would incorrectly clear
        // unrelated global pass caches still used by other Viewports.
        crate::view::render_pass::texture_composite_pass::clear_texture_composite_resources_cache(
            self.render_resource_scope_id(),
        );
    }
}

/// Phase-7 extraction. The retained scene tree and the per-node state
/// layered on top of it: the concrete `ElementTrait` roots produced by the
/// last reconcile pass, ad-hoc scroll offsets, element-side snapshot
/// blobs, and the last `RsxNode` seen from the caller. Non-pub.
struct SceneState {
    /// Arena-backed retained UI tree. Replaced `ui_roots` in the
    /// Approach-C migration; all layout/render/dispatch walks go through
    /// this arena via [`SceneState::ui_root_keys`].
    node_arena: super::node_arena::NodeArena,
    ui_root_keys: Vec<super::node_arena::NodeKey>,
    /// Interaction-ordered stack of viewport-clip absolute nodes. Single
    /// source of truth for both deferred render order and pointer
    /// hit-test priority. See [`crate::view::popup_stack::PopupStack`].
    popup_stack: super::popup_stack::PopupStack,
    scroll_offsets: FxHashMap<u64, (f32, f32)>,
    last_rsx_root: Option<RsxNode>,
    /// Incremental Fiber-commit (`FiberWork`) switch. It is enabled by
    /// default; `render_rsx` attempts the incremental path for eligible
    /// updates and falls back to the full rebuild pipeline whenever
    /// translation or application is not safe.
    use_incremental_commit: bool,
}

impl SceneState {
    fn new() -> Self {
        Self {
            node_arena: super::node_arena::NodeArena::new(),
            ui_root_keys: Vec::new(),
            popup_stack: super::popup_stack::PopupStack::new(),
            scroll_offsets: FxHashMap::default(),
            last_rsx_root: None,
            // M5: flag-on by default. Every failure mode in the
            // incremental path (non-committable work, translation
            // None, descriptor build error) is caught in
            // `render_rsx` and falls through to the legacy
            // full-rebuild pipeline, so the default-true setting
            // trades no correctness for reduced per-frame work on
            // the happy path. Setters (`set_use_incremental_commit`)
            // still let call sites flip it off for A/B testing or
            // regression bisection.
            use_incremental_commit: true,
        }
    }

    fn refresh_roots_for_cold_rebuild_after_incremental_failure(&mut self) {
        let mut cleanup_roots = self.node_arena.roots().to_vec();
        for stale_root in &self.ui_root_keys {
            if self.node_arena.contains_key(*stale_root) && !cleanup_roots.contains(stale_root) {
                cleanup_roots.push(*stale_root);
            }
        }
        self.ui_root_keys = cleanup_roots;
    }
}

/// Phase-7 extraction. Everything scoped to a single render frame: the
/// per-frame state, pooled GPU allocations, frame-graph cache, and debug
/// overlay geometry buffers. Non-pub; the viewport re-exposes whatever the
/// outside world needs through existing accessor methods.
struct FrameRuntime {
    #[cfg(feature = "frame-profiling")]
    phase_observer: Option<fn(&'static str)>,
    #[cfg(feature = "renderer-test-support")]
    offscreen_redraw_target: Option<render::downstream_test_support::OffscreenRedrawTarget>,
    #[cfg(feature = "renderer-test-support")]
    fail_next_surface_acquisition: bool,
    /// A/B switch: leave the surface undescribed, so the compiler never
    /// renders into the surface in place of the root target.
    #[cfg(any(test, feature = "renderer-test-support", feature = "frame-profiling"))]
    surface_forwarding_disabled: bool,
    #[cfg(feature = "renderer-test-support")]
    diagnostics_enabled: bool,
    #[cfg(feature = "renderer-test-support")]
    last_diagnostics: Option<render::downstream_test_support::RendererTestDiagnostics>,
    gpu_paint_sources: FxHashMap<u64, gpu_paint::CachedSource>,
    /// Shadow templates and whether a submitted frame wrote them.
    shadow_templates: FxHashMap<
        crate::view::render_pass::shadow_module::ShadowTemplateKey,
        gpu_paint::ShadowTemplateResidency,
    >,
    scene_targets: RetainedTargets<Option<crate::view::gpu_paint::GpuPaintSource>>,
    surface_diagnostics: Vec<gpu_paint::SurfaceDiagnostic>,
    /// The nodes the last frame left out of its paint, already warned about.
    left_out_paint: FxHashSet<crate::view::node_arena::NodeKey>,
    /// Render passes the frame graph left out, already reported.
    skipped_render_passes: FxHashSet<String>,
    left_out_count: u64,
    /// The open frame leaves something out that is worth another try.
    misses_work: bool,
    /// Submitted frames in a row that did.
    missing_work_retries: u32,
    /// F9 asked for a text report of the next RetainedAuto frame.
    retained_auto_report_pending: bool,
    frame_state: Option<FrameState>,
    offscreen_render_target_pool: OffscreenRenderTargetPool,
    sampled_texture_cache:
        FxHashMap<crate::view::sampled_texture::SampledTextureId, SampledTextureEntry>,
    sampled_texture_upload_count: u64,
    /// Each usage has an independent sequence of reusable slots.
    frame_buffer_pool: FxHashMap<(BufferPoolSlot, wgpu::BufferUsages), FrameBufferEntry>,
    next_buffer_generation: u64,
    rect_instances: rect_instances::RectInstanceFrame,
    composite_layer_geometry: composite_layer_geometry::CompositeLayerGeometryFrame,
    text_globals: text_globals::TextGlobalsFrame,
    texture_composite_draws: texture_composite_draws::TextureCompositeDrawFrame,
    frame_stats: FrameStats,
    frame_presented: bool,
    /// Layout moved content under the pointer after this frame's style
    /// transitions ran; hover is hit-tested again after the frame.
    pointer_hover_resync_pending: bool,
    /// A viewport change or failed frame still needs a successful submission.
    render_required: bool,
    /// Frames aborted, or submitted with a GPU error, since the last good
    /// submission. Retries back off while it is non-zero, so an unavailable
    /// surface does not spin the host.
    consecutive_aborts: u32,
    #[cfg(any(test, feature = "renderer-test-support"))]
    completion_counts: FrameCompletionCounts,
    #[cfg(any(test, feature = "renderer-test-support"))]
    last_cpu_phases: [f64; 10],
    #[cfg(any(test, feature = "renderer-test-support"))]
    last_completion_phases: [f64; 6],
    last_frame_graph: Option<FrameGraph>,
    compile_cache: Option<CachedCompiledGraph>,
    /// Holds no GPU objects, so releasing the GPU caches leaves it alone.
    scheduled_cache: crate::view::frame_graph::ScheduledCache,
    debug_overlay_vertices: Vec<super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
    debug_overlay_indices: Vec<u32>,
    last_retained_auto_debug: Option<crate::view::debug::DebugRetainedAutoCaptureInput>,
    /// Front-end observations for the latest render attempt.
    frontend: FrontendProfile,
    frame_number: u64,
}

#[cfg(any(test, feature = "renderer-test-support"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FrameCompletionCounts {
    acquires: u64,
    submits: u64,
    presents: u64,
    aborts: u64,
}

impl FrameRuntime {
    fn new(trace_fps: bool) -> Self {
        Self {
            #[cfg(feature = "renderer-test-support")]
            offscreen_redraw_target: None,
            #[cfg(feature = "frame-profiling")]
            phase_observer: None,
            #[cfg(feature = "renderer-test-support")]
            fail_next_surface_acquisition: false,
            #[cfg(any(test, feature = "renderer-test-support", feature = "frame-profiling"))]
            surface_forwarding_disabled: false,
            #[cfg(feature = "renderer-test-support")]
            diagnostics_enabled: false,
            #[cfg(feature = "renderer-test-support")]
            last_diagnostics: None,
            frame_state: None,
            offscreen_render_target_pool: OffscreenRenderTargetPool::new(),
            sampled_texture_cache: FxHashMap::default(),
            sampled_texture_upload_count: 0,
            gpu_paint_sources: FxHashMap::default(),
            shadow_templates: FxHashMap::default(),
            scene_targets: RetainedTargets::default(),
            surface_diagnostics: Vec::new(),
            left_out_paint: FxHashSet::default(),
            skipped_render_passes: FxHashSet::default(),
            left_out_count: 0,
            misses_work: false,
            missing_work_retries: 0,
            retained_auto_report_pending: false,
            frame_buffer_pool: FxHashMap::default(),
            next_buffer_generation: 0,
            rect_instances: rect_instances::RectInstanceFrame::default(),
            composite_layer_geometry:
                composite_layer_geometry::CompositeLayerGeometryFrame::default(),
            text_globals: text_globals::TextGlobalsFrame::default(),
            texture_composite_draws: texture_composite_draws::TextureCompositeDrawFrame::default(),
            frame_stats: FrameStats::new(trace_fps),
            frame_presented: false,
            pointer_hover_resync_pending: false,
            render_required: true,
            consecutive_aborts: 0,
            #[cfg(any(test, feature = "renderer-test-support"))]
            completion_counts: FrameCompletionCounts::default(),
            #[cfg(any(test, feature = "renderer-test-support"))]
            last_cpu_phases: [0.; 10],
            #[cfg(any(test, feature = "renderer-test-support"))]
            last_completion_phases: [0.; 6],
            last_frame_graph: None,
            compile_cache: None,
            scheduled_cache: crate::view::frame_graph::ScheduledCache::default(),
            debug_overlay_vertices: Vec::new(),
            debug_overlay_indices: Vec::new(),
            last_retained_auto_debug: None,
            frontend: FrontendProfile::default(),
            frame_number: 0,
        }
    }
}

/// Phase-7 extraction. Owns every transition and animation plugin plus the
/// shared channel / claim bookkeeping they all consume. The
/// `TransitionHostAdapter` built on every tick borrows `transition_channels`
/// immutably and `transition_claims` mutably from here, so field names are
/// preserved verbatim to keep the adapter sites mechanical.
struct TransitionRuntime {
    transition_channels: FxHashSet<ChannelId>,
    transition_claims: FxHashMap<TrackKey<TrackTarget>, TransitionPluginId>,
    /// Whether `transition_claims` was empty at the previous runtime-state
    /// reconcile; lets idle frames skip the whole-tree reconcile walk.
    claims_were_empty: bool,
    scroll_transition_plugin: ScrollTransitionPlugin,
    layout_transition_plugin: LayoutTransitionPlugin,
    visual_transition_plugin: VisualTransitionPlugin,
    style_transition_plugin: StyleTransitionPlugin,
    animation_plugin: AnimationPlugin,
    scroll_transition: ScrollTransition,
    last_transition_tick: Option<Instant>,
    transition_epoch: Option<Instant>,
}

impl TransitionRuntime {
    fn new() -> Self {
        Self {
            transition_channels: [
                CHANNEL_SCROLL_X,
                CHANNEL_SCROLL_Y,
                CHANNEL_LAYOUT_X,
                CHANNEL_LAYOUT_Y,
                CHANNEL_LAYOUT_WIDTH,
                CHANNEL_LAYOUT_HEIGHT,
                CHANNEL_VISUAL_X,
                CHANNEL_VISUAL_Y,
            ]
            .into_iter()
            .chain(StyleField::ALL.map(StyleField::channel_id))
            .collect(),
            transition_claims: FxHashMap::default(),
            claims_were_empty: false,
            scroll_transition_plugin: ScrollTransitionPlugin::new(),
            layout_transition_plugin: LayoutTransitionPlugin::new(),
            visual_transition_plugin: VisualTransitionPlugin::new(),
            style_transition_plugin: StyleTransitionPlugin::new(),
            animation_plugin: AnimationPlugin::new(),
            scroll_transition: ScrollTransition::new(250).ease_out(),
            last_transition_tick: None,
            transition_epoch: None,
        }
    }
}

/// How whatever consumes a presented frame reads its color channels. The
/// root target always holds premultiplied color; the present step converts
/// it to this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceAlpha {
    /// Color is already multiplied by alpha. Also right where alpha is
    /// ignored: the frame then shows its content composited over black.
    Premultiplied,
    /// The consumer multiplies color by alpha itself.
    Straight,
}

impl SurfaceAlpha {
    fn of_surface(alpha_mode: wgpu::CompositeAlphaMode, backend: wgpu::Backend) -> Self {
        match alpha_mode {
            // Core Animation composites a non-opaque `CAMetalLayer` as
            // premultiplied, which wgpu 30 reports as `PostMultiplied`.
            wgpu::CompositeAlphaMode::PostMultiplied if backend != wgpu::Backend::Metal => {
                Self::Straight
            }
            _ => Self::Premultiplied,
        }
    }

    fn present_conversion(self) -> crate::view::frame_graph::CopyConversion {
        match self {
            Self::Premultiplied => crate::view::frame_graph::CopyConversion::Identity,
            Self::Straight => crate::view::frame_graph::CopyConversion::Unpremultiply,
        }
    }
}

/// Phase-7 extraction. Groups the wgpu surface / device / queue / attachments
/// plus their configuration knobs. Everything the renderer needs to talk to
/// the GPU lives here. No public API depends on the struct — accessor methods
/// on `Viewport` still return `&wgpu::Device` and friends.
struct GpuContext {
    render_resource_scope_id: u64,
    surface: Option<wgpu::Surface<'static>>,
    surface_config: wgpu::SurfaceConfiguration,
    surface_alpha: SurfaceAlpha,
    /// Format pipelines writing to the surface compile against and that the
    /// per-frame surface view is created with. Equals `surface_config.format`
    /// when the adapter advertises an sRGB format directly (native path); on
    /// WebGPU the canvas storage is a non-sRGB format so this points at the
    /// sRGB view variant (e.g. `Bgra8UnormSrgb`) listed in `view_formats`,
    /// giving the GPU linear→sRGB encoding on store.
    surface_target_format: wgpu::TextureFormat,
    device: Option<wgpu::Device>,
    errors: gpu_errors::GpuErrors,
    instance: Option<Instance>,
    window: Option<Window>,
    surface_format_preference: SurfaceFormatPreference,
    queue: Option<Queue>,
    msaa_sample_count: u32,
    depth_texture: Option<wgpu::Texture>,
    depth_view: Option<wgpu::TextureView>,
    upload_staging_belt: Option<StagingBelt>,
    #[cfg(not(target_arch = "wasm32"))]
    in_flight_submissions: std::collections::VecDeque<wgpu::SubmissionIndex>,
}

fn allocate_render_resource_scope_id(counter: &AtomicU64) -> u64 {
    let scope_id = counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .expect("render resource scope ID space exhausted");
    assert_ne!(scope_id, 0, "render resource scope allocator emitted zero");
    scope_id
}

fn next_render_resource_scope_id() -> u64 {
    static NEXT_RENDER_RESOURCE_SCOPE_ID: AtomicU64 = AtomicU64::new(1);
    allocate_render_resource_scope_id(&NEXT_RENDER_RESOURCE_SCOPE_ID)
}

#[cfg(test)]
mod render_resource_scope_id_tests;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RetainedSurfaceResidentState {
    entries: FxHashMap<
        crate::view::paint::RetainedSurfaceResidentKey,
        crate::view::paint::RetainedSurfaceRasterStamp,
    >,
}

impl RetainedSurfaceResidentState {
    #[cfg(test)]
    fn compile_action(
        &self,
        stamp: &crate::view::paint::RetainedSurfaceRasterStamp,
        key: crate::view::frame_graph::PersistentTextureKey,
        pair_compatible: bool,
    ) -> crate::view::paint::RetainedSurfaceCompileAction {
        let resident_key = stamp.identity.resident_key();
        if pair_compatible
            && stamp
                .target
                .has_canonical_descriptor_pair_for(stamp.identity)
            && key == stamp.identity.color_key
            && self.entries.get(&resident_key) == Some(stamp)
        {
            crate::view::paint::RetainedSurfaceCompileAction::Reuse
        } else {
            crate::view::paint::RetainedSurfaceCompileAction::Reraster
        }
    }
}

#[cfg(test)]
pub(crate) fn retained_surface_compile_action_against_resident_for_test(
    resident: crate::view::paint::RetainedSurfaceRasterStamp,
    candidate: &crate::view::paint::RetainedSurfaceRasterStamp,
) -> crate::view::paint::RetainedSurfaceCompileAction {
    let mut state = RetainedSurfaceResidentState::default();
    state
        .entries
        .insert(resident.identity.resident_key(), resident);
    state.compile_action(candidate, candidate.identity.color_key, true)
}

/// Opaque per-frame ownership proof for the shared retained staging slot.
/// The generation is private so a renderer can only finish the transaction
/// reserved by its matching `begin_retained_surface_frame_stage` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetainedSurfaceFrameStageOwner {
    generation: u64,
}

struct CompositorState {
    planning_cache: crate::view::paint::PlanningCache,
    recording_cache: crate::view::paint::RecordingCache,
    property_trees: crate::view::compositor::PropertyTrees,
    paint_generations: crate::view::compositor::PaintGenerationTracker,
    frame_box_models: std::cell::OnceCell<Vec<super::base_component::BoxModelSnapshot>>,
    frame_box_model_cache: std::cell::RefCell<
        FxHashMap<crate::view::node_arena::NodeKey, Vec<super::base_component::BoxModelSnapshot>>,
    >,
    retained_surfaces: RetainedSurfaceResidentState,
    /// Compiler-sealed residents staged by this frame, committed once its
    /// graph executes.
    pending_retained_surfaces: Option<crate::view::paint::SealedArtifactSurfaceResidentSet>,
    pending_retained_surface_owner: Option<u64>,
    active_retained_surface_frame_owner: Option<u64>,
    next_retained_surface_owner: u64,
    #[cfg(test)]
    retained_surface_release_log: Vec<crate::view::frame_graph::PersistentTextureKey>,
    /// Test-only stand-in for the GPU pool's resident pair after a forced
    /// graph has been declared successful. It is produced only by
    /// `finish_retained_surface_transaction(true)` and is cleared by every
    /// production invalidation path.
    #[cfg(test)]
    retained_surface_pair_witnesses: FxHashSet<crate::view::frame_graph::PersistentTextureKey>,
    #[cfg(test)]
    box_model_refresh_stats: std::cell::Cell<BoxModelRefreshStats>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BoxModelRefreshStats {
    collected_roots: usize,
    reused_roots: usize,
    collected_snapshots: usize,
    reused_snapshots: usize,
}

impl CompositorState {
    fn new() -> Self {
        Self {
            planning_cache: Default::default(),
            recording_cache: Default::default(),
            property_trees: crate::view::compositor::PropertyTrees::default(),
            paint_generations: crate::view::compositor::PaintGenerationTracker::default(),
            frame_box_models: Default::default(),
            frame_box_model_cache: Default::default(),
            retained_surfaces: RetainedSurfaceResidentState::default(),
            pending_retained_surfaces: None,
            pending_retained_surface_owner: None,
            active_retained_surface_frame_owner: None,
            next_retained_surface_owner: 1,
            #[cfg(test)]
            retained_surface_release_log: Vec::new(),
            #[cfg(test)]
            retained_surface_pair_witnesses: FxHashSet::default(),
            #[cfg(test)]
            box_model_refresh_stats: Default::default(),
        }
    }
}

struct CachedCompiledGraph {
    topology_key: crate::view::frame_graph::TopologyCacheKey,
    graph: super::frame_graph::CompiledGraph,
}

/// Keep custom resource contexts separate from compiled graph slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BufferPoolSlot {
    Compiled(u32),
    External(AllocationId),
}

#[derive(Clone)]
pub(super) struct FrameBufferEntry {
    pub(super) buffer: wgpu::Buffer,
    pub(super) size: u64,
    pub(super) last_used_frame: u64,
    /// Unlike the pool key, never used for another buffer.
    pub(super) generation: u64,
    /// Lets tests find one user's buffer now that sizes no longer tell.
    #[cfg(test)]
    pub(super) label: Option<&'static str>,
}

pub(super) struct SampledTextureEntry {
    pub(super) texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) format: wgpu::TextureFormat,
    pub(super) alpha_mode: crate::view::sampled_texture::SampledTextureAlphaMode,
    pub(super) generation: u64,
    pub(super) byte_size: u64,
    pub(super) last_used_frame: u64,
}

impl Viewport {
    const DEFAULT_MSAA_SAMPLE_COUNT: u32 = 4;
    /// Skia GrResourceCache default: 96 MB.
    const SAMPLED_TEXTURE_PRESSURE_BYTES: u64 = 96 * 1024 * 1024;
    const SAMPLED_TEXTURE_EVICT_TO_BYTES: u64 = 72 * 1024 * 1024;
    /// Evict textures that have not actually been sampled for this many frames.
    const SAMPLED_TEXTURE_STALE_FRAMES: u64 = 300;
    /// A pooled frame buffer unused this long is released: its allocation id
    /// and usage pair no longer comes up, for example after a page closed.
    const FRAME_BUFFER_STALE_FRAMES: u64 = 300;

    fn normalize_msaa_sample_count(sample_count: u32) -> u32 {
        match sample_count {
            1 | 2 | 4 | 8 | 16 => sample_count,
            0 => 1,
            _ => Self::DEFAULT_MSAA_SAMPLE_COUNT,
        }
    }

    pub fn new() -> Self {
        Self::with_asset_loader(Default::default())
    }

    /// Install the host's byte transport before mounting any nodes.
    /// Clone the same loader for viewports that intentionally share assets.
    pub fn with_asset_loader(loader: crate::platform::AssetLoader) -> Self {
        let debug_options = ViewportDebugOptions::from_env();
        Viewport {
            runtime: crate::ui::ViewportRuntime::new(loader),
            resource_redraw: Default::default(),
            style: Style::new(),
            clear_color: Box::new(HexColor::new("#000000")),
            scale_factor: 1.0,
            logical_width: 1.0,
            logical_height: 1.0,
            gpu: GpuContext {
                render_resource_scope_id: next_render_resource_scope_id(),
                surface: None,
                surface_config: wgpu::SurfaceConfiguration {
                    usage: {
                        #[cfg(any(test, feature = "renderer-test-support"))]
                        {
                            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC
                        }
                        #[cfg(not(any(test, feature = "renderer-test-support")))]
                        {
                            TextureUsages::RENDER_ATTACHMENT
                        }
                    },
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    width: 1,
                    height: 1,
                    present_mode: Self::present_mode_from_env(),
                    desired_maximum_frame_latency: 2,
                    alpha_mode: wgpu::CompositeAlphaMode::Auto,
                    view_formats: vec![],
                    color_space: wgpu::SurfaceColorSpace::Auto,
                },
                // Until a surface is attached, frames are read back rather
                // than composited, as straight alpha.
                surface_alpha: SurfaceAlpha::Straight,
                surface_target_format: wgpu::TextureFormat::Bgra8Unorm,
                device: None,
                errors: Default::default(),
                instance: None,
                window: None,
                surface_format_preference: SurfaceFormatPreference::default(),
                queue: None,
                msaa_sample_count: Self::DEFAULT_MSAA_SAMPLE_COUNT,
                depth_texture: None,
                depth_view: None,
                upload_staging_belt: None,
                #[cfg(not(target_arch = "wasm32"))]
                in_flight_submissions: std::collections::VecDeque::new(),
            },
            frame: FrameRuntime::new(debug_options.trace_fps),
            pending_size: None,
            needs_reconfigure: false,
            redraw_requested: false,
            debug_options,
            compositor: CompositorState::new(),
            input_state: InputState::default(),
            gesture_config: GestureConfig::default(),
            wheel_config: Default::default(),
            clipboard_fallback: None,
            focus: focus::FocusManager::default(),
            scene: SceneState::new(),
            transitions: TransitionRuntime::new(),
            cursor_override: None,
            last_recorded_cursor: None,
            pending_platform_requests: PlatformRequests::default(),
            is_animating: false,
            animation_timer: None,
            scheduled_animation_request: super::base_component::AnimationFrameRequest::None,
            animation_redraw_pending: Default::default(),
            app: None,
            cached_rsx: None,
            needs_rebuild: true,
            ready_dispatched: false,
        }
    }

    /// Toggle the incremental Fiber commit path. When enabled,
    /// `render_rsx` supports eligible Create/Delete/Move/Replace/Update/
    /// SetText work and falls back to a full rebuild when a patch cannot
    /// be translated or applied safely.
    pub fn set_use_incremental_commit(&mut self, on: bool) {
        self.scene.use_incremental_commit = on;
    }

    /// Read the current setting of
    /// [`Self::set_use_incremental_commit`].
    pub fn use_incremental_commit(&self) -> bool {
        self.scene.use_incremental_commit
    }

    /// Run synchronous host work in this viewport's UI runtime. App callbacks,
    /// input dispatch and frame rendering enter it automatically. For manual
    /// trees use `viewport.with_ui_runtime(|| ui::render_root(build))`.
    pub fn with_ui_runtime<R>(&self, f: impl FnOnce() -> R) -> R {
        let _scope = self.runtime.enter();
        f()
    }

    pub fn set_app(&mut self, app: Box<dyn App>) {
        self.app = Some(app);
        self.cached_rsx = None;
        self.needs_rebuild = true;
        self.ready_dispatched = false;
    }

    pub fn debug_options(&self) -> ViewportDebugOptions {
        self.debug_options
    }

    pub fn capture_debug(
        &self,
        options: crate::view::debug::DebugCaptureOptions,
    ) -> crate::view::debug::DebugCapture {
        let retained_auto = options
            .include_retained_auto
            .then(|| self.frame.last_retained_auto_debug.clone())
            .flatten();
        crate::view::debug::DebugCapture::from_arena_with_retained_auto(
            options,
            &self.scene.node_arena,
            &self.scene.ui_root_keys,
            crate::view::debug::DebugViewportCaptureInput {
                logical_size: self.logical_size(),
                scale_factor: self.scale_factor(),
                focused_node: self.focused_node_id(),
                hovered_node: self.hovered_node_id(),
                pointer_capture_node: self.pointer_capture_node_id(),
                keyboard_capture_node: self.keyboard_capture_node_id(),
                pointer_position: self.pointer_position_viewport(),
                pressed_pointer_buttons: self.pressed_pointer_buttons().collect(),
            },
            retained_auto,
        )
    }

    pub fn msaa_sample_count(&self) -> u32 {
        self.gpu.msaa_sample_count
    }

    pub fn set_msaa_sample_count(&mut self, sample_count: u32) {
        let normalized = Self::normalize_msaa_sample_count(sample_count);
        if self.gpu.msaa_sample_count == normalized {
            return;
        }
        self.gpu.msaa_sample_count = normalized;
        self.needs_reconfigure = true;
        if self.gpu.surface.is_some() && self.gpu.device.is_some() {
            self.create_frame_attachments();
        }
        self.request_redraw();
    }

    pub fn set_debug_options(&mut self, options: ViewportDebugOptions) {
        if self.debug_options != options {
            self.frame.render_required = true;
        }
        self.debug_options = options;
        self.frame.frame_stats.set_enabled(options.trace_fps);
    }

    pub(crate) fn debug_overlay_enabled(&self) -> bool {
        self.debug_options.geometry_overlay || self.debug_options.retained_auto_overlay
    }

    pub(crate) fn clear_debug_overlay_geometry(&mut self) {
        self.frame.debug_overlay_vertices.clear();
        self.frame.debug_overlay_indices.clear();
    }

    pub(crate) fn push_debug_overlay_geometry(
        &mut self,
        vertices: &[super::render_pass::debug_overlay_pass::DebugOverlayVertex],
        indices: &[u32],
    ) {
        if vertices.is_empty() || indices.is_empty() {
            return;
        }
        let base = self.frame.debug_overlay_vertices.len() as u32;
        self.frame
            .debug_overlay_vertices
            .extend_from_slice(vertices);
        self.frame
            .debug_overlay_indices
            .extend(indices.iter().map(|index| base + *index));
    }

    pub(crate) fn take_debug_overlay_geometry(
        &mut self,
    ) -> (
        Vec<super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
        Vec<u32>,
    ) {
        (
            std::mem::take(&mut self.frame.debug_overlay_vertices),
            std::mem::take(&mut self.frame.debug_overlay_indices),
        )
    }

    pub fn frame_parts(&mut self) -> Option<FrameParts<'_>> {
        let frame = self.frame.frame_state.as_mut()?;
        Some(FrameParts {
            encoder: &mut frame.encoder,
            view: frame.view.as_ref(),
            resolve_view: frame.resolve_view.as_ref(),
            depth_view: frame.depth_view.as_ref(),
        })
    }

    pub fn device(&self) -> Option<&wgpu::Device> {
        self.gpu.device.as_ref()
    }

    /// The longest texture side the device allows; wgpu's default limit
    /// before a device exists.
    pub(crate) fn max_texture_dimension_2d(&self) -> u32 {
        self.device().map_or_else(
            || wgpu::Limits::default().max_texture_dimension_2d,
            |device| device.limits().max_texture_dimension_2d,
        )
    }

    pub(crate) fn render_resource_scope_id(&self) -> u64 {
        self.gpu.render_resource_scope_id
    }

    pub fn queue(&self) -> Option<&Queue> {
        self.gpu.queue.as_ref()
    }

    /// Format pipelines writing to the surface compile against. Equals the
    /// sRGB variant when the compositor wants linear→sRGB encoding, even if
    /// the underlying canvas storage (`surface_config.format`) is non-sRGB.
    pub fn surface_format(&self) -> wgpu::TextureFormat {
        self.gpu.surface_target_format
    }

    /// Format for intermediate/offscreen render targets. Matches the surface
    /// (sRGB-suffixed when the surface is sRGB) so 8-bit storage keeps dark
    /// precision. HW auto-decodes sampled values to linear and auto-encodes
    /// stored values, so blending math still runs in linear space.
    pub fn offscreen_format(&self) -> wgpu::TextureFormat {
        self.gpu.surface_target_format
    }

    pub fn surface_size(&self) -> (u32, u32) {
        (
            self.gpu.surface_config.width,
            self.gpu.surface_config.height,
        )
    }

    fn update_logical_size(&mut self, physical_width: u32, physical_height: u32) {
        let width = (physical_width as f32 / self.scale_factor).max(1.0);
        let height = (physical_height as f32 / self.scale_factor).max(1.0);
        self.frame.render_required |= (width, height) != self.logical_size();
        self.logical_width = width;
        self.logical_height = height;
    }

    pub fn frame_box_models(&self) -> &[super::base_component::BoxModelSnapshot] {
        self.compositor
            .frame_box_models
            .get_or_init(|| self.collect_frame_box_models())
    }

    #[cfg(test)]
    fn box_model_refresh_stats(&self) -> BoxModelRefreshStats {
        self.compositor.box_model_refresh_stats.get()
    }

    /// Only keys use capture and the root fallback. Text and clipboard
    /// events require an active focus owner.
    pub fn keyboard_dispatch_target(&self) -> Option<crate::view::node_arena::NodeKey> {
        let arena = &self.scene.node_arena;
        if !self.has_host_focus() {
            return None;
        }
        let live = |key: &crate::view::node_arena::NodeKey| arena.interactive(*key);
        self.keyboard_capture_node_id()
            .filter(live)
            .or(self.focused_node_id().filter(live))
            .or_else(|| {
                if let Some(root) = arena.active_modal() {
                    return arena.keyboard_fallback(root).then_some(root);
                }
                self.scene
                    .ui_root_keys
                    .iter()
                    .copied()
                    .find(|&key| arena.keyboard_fallback(key))
            })
    }

    pub fn set_pointer_capture_node_id(
        &mut self,
        node_id: Option<crate::view::node_arena::NodeKey>,
    ) {
        if self.has_host_focus() && node_id.is_none_or(|key| self.scene.node_arena.interactive(key))
        {
            self.input_state.pointer_capture_node_id = node_id;
        }
    }

    pub fn pointer_capture_node_id(&self) -> Option<crate::view::node_arena::NodeKey> {
        self.input_state.pointer_capture_node_id
    }

    /// Node the pointer is currently hovering, if any.
    pub fn hovered_node_id(&self) -> Option<crate::view::node_arena::NodeKey> {
        self.input_state.hovered_node_id
    }

    /// Shared read access to the node arena.
    pub fn node_arena(&self) -> &crate::view::node_arena::NodeArena {
        &self.scene.node_arena
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use render::SingleViewportFrameObservation;

#[cfg(feature = "renderer-test-support")]
#[doc(hidden)]
pub use render::downstream_test_support::{RendererTestDiagnostics, RendererTestFrame};

mod gpu_paint;
pub(crate) use gpu_paint::SurfaceDiagnostic;
