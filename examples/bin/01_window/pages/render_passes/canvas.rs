//! The element that shows a `Game`, moves it on and hands it the pointer.

use super::passes::{GamePasses, View};
use super::rules::{FIELD, Game, Status};
use super::scene::{Camera, scene_of};
use crate::rfgui::time::Instant;
use crate::rfgui::ui::{
    Binding, FromPropValue, IntoPropValue, PointerButton, PointerDownEvent, PointerMoveEvent,
    PropValue, RsxElementNode, RsxNode, SharedPropValue, component,
};
use crate::rfgui::view::base_component::{
    AnimationFrameRequest, BoxModelSnapshot, DirtyFlags, ElementTrait, EventTarget,
    LayoutConstraints, LayoutPlacement, Layoutable, PaintResourcePreparationContext,
};
use crate::rfgui::view::gpu_paint::{GpuPaintSource, GpuPaintSourceId};
use crate::rfgui::view::viewport::ViewportControl;
use crate::rfgui::view::{
    ApplyContext, BuildCtx, ElementDescriptor, HostBuilder, NodeArena, NodeKey, PropApplyOutcome,
    host_builder_node,
};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

/// A game that the element and the component around it share.
#[derive(Clone)]
pub struct SharedGame(pub Rc<RefCell<Game>>);

impl SharedGame {
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(Game::new())))
    }
}

impl PartialEq for SharedGame {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Takes all the room its parent has.
pub struct GameCanvas {
    id: u64,
    parent_id: Option<u64>,
    game: Option<SharedGame>,
    status: Option<Binding<Status>>,
    animation_on: Option<Binding<bool>>,
    view: View,
    /// How far the pointer is across the picture, from -1 to 1.
    pointer: Option<f32>,
    /// How far the camera has moved to the side.
    lean: f32,
    offset: (f32, f32),
    position: (f32, f32),
    size: (f32, f32),
    dirty: DirtyFlags,
    /// When the game was last moved on, while it is running.
    advanced: Option<Instant>,
    needs_picture: bool,
    source_id: GpuPaintSourceId,
    source: Option<GpuPaintSource>,
    /// The extent and the scale that `source` was made for.
    drawn: Option<([u32; 2], f32)>,
    revision: u64,
}

impl GameCanvas {
    fn set(&mut self, name: &str, value: PropValue) -> Result<(), String> {
        match name {
            "game" => self.game = Some(shared(value)?),
            "view" => self.view = shared(value)?,
            "status" => self.status = Some(Binding::from_prop_value(value)?),
            "animation_on" => self.animation_on = Some(Binding::from_prop_value(value)?),
            _ => return Err(format!("unknown prop `{name}` on <GameCanvas>")),
        }
        self.needs_picture = true;
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.size.0 > 0.0 && self.size.1 > 0.0
    }

    fn is_running(&self) -> bool {
        let is_on = (self.animation_on.as_ref()).is_none_or(|it| it.get_committed());
        is_on && (self.game.as_ref()).is_some_and(|game| game.0.borrow().is_moving())
    }

    /// Changes the game and tells the component what came of it.
    fn change(&self, change: impl FnOnce(&mut Game)) {
        let Some(game) = &self.game else { return };
        let mut game = game.0.borrow_mut();
        let before = game.status;
        change(&mut game);
        if let Some(status) = &self.status
            && game.status != before
        {
            status.set(game.status);
        }
    }

    fn camera(&self) -> Camera {
        Camera::new(self.lean, self.size.0 / self.size.1.max(1.0))
    }

    fn follow(&mut self, local_x: f32) {
        if self.is_visible() {
            self.pointer = Some((local_x / self.size.0 * 2.0 - 1.0).clamp(-1.0, 1.0));
            self.move_paddle();
        }
    }

    /// Keeps the paddle under the pointer, also when the camera moves.
    fn move_paddle(&self) {
        if let Some(across) = self.pointer.filter(|_| self.is_running()) {
            let x = self.camera().paddle_at(across);
            self.change(|game| game.move_paddle(x));
        }
    }

    fn advance(&mut self, seconds: f32) {
        self.change(|game| game.advance(seconds));
        let paddle = (self.game.as_ref()).map_or(0.0, |game| game.0.borrow().paddle);
        // The camera takes its time to go after the paddle.
        let target = (paddle - FIELD.0 / 2.0) * 0.2;
        self.lean += (target - self.lean) * (1.0 - (-seconds * 5.0).exp());
        self.move_paddle();
    }
}

fn shared<T: Clone + 'static>(value: PropValue) -> Result<T, String> {
    let PropValue::Shared(value) = value else {
        return Err("expected a shared value".into());
    };
    let value = value.into_inner().downcast::<T>();
    value
        .map(|it| (*it).clone())
        .map_err(|_| "unexpected type".into())
}

impl Layoutable for GameCanvas {
    fn requires_paint_resource_preparation(&self) -> bool {
        true
    }

    fn prepare_paint_resources(&mut self, context: PaintResourcePreparationContext) {
        if self.is_running() {
            // After a pause it goes on from where it was.
            let last = self.advanced.replace(context.now).unwrap_or(context.now);
            let seconds = context.now.duration_since(last).as_secs_f32().min(0.05);
            self.advance(seconds);
            self.needs_picture = true;
        } else {
            self.advanced = None;
        }
        let Some(game) = self.game.as_ref().filter(|_| self.is_visible()) else {
            self.source = None;
            self.drawn = None;
            return;
        };
        let scale = context.device_scale;
        let extent = [
            (self.size.0 * scale).ceil() as u32,
            (self.size.1 * scale).ceil() as u32,
        ];
        if !self.needs_picture && self.drawn == Some((extent, scale)) {
            return;
        }
        // As fine on every display, so that the glow reaches equally far.
        let glow_size = extent.map(|n| (n as f32 / extent[1] as f32 * 240.0).ceil() as u32);
        let passes = GamePasses {
            scene: Arc::new(scene_of(&game.0.borrow(), &self.camera())),
            glow_size,
            view: self.view,
        };
        self.needs_picture = false;
        self.drawn = Some((extent, scale));
        self.revision += 1;
        self.source =
            GpuPaintSource::from_passes(self.source_id, self.revision, extent, scale, passes).ok();
        self.dirty = self.dirty.union(DirtyFlags::PAINT);
    }

    fn measure(&mut self, constraints: LayoutConstraints, _arena: &mut NodeArena) {
        self.size = (
            constraints.percent_base_width.unwrap_or(0.0),
            constraints.percent_base_height.unwrap_or(0.0),
        );
        self.dirty = self.dirty.without(DirtyFlags::LAYOUT);
    }

    fn place(&mut self, placement: LayoutPlacement, _arena: &mut NodeArena) {
        self.position = (placement.parent_x, placement.parent_y);
        self.dirty = self.dirty.without(
            DirtyFlags::PLACE
                .union(DirtyFlags::BOX_MODEL)
                .union(DirtyFlags::HIT_TEST),
        );
    }

    fn measured_size(&self) -> (f32, f32) {
        self.size
    }

    fn set_layout_width(&mut self, width: f32) {
        self.size.0 = width;
    }

    fn set_layout_height(&mut self, height: f32) {
        self.size.1 = height;
    }

    fn inline_relative_position(&self) -> (f32, f32) {
        self.offset
    }

    fn set_layout_offset(&mut self, x: f32, y: f32) {
        self.offset = (x, y);
    }
}

impl EventTarget for GameCanvas {
    fn animation_frame_request(&self, _now: Instant) -> AnimationFrameRequest {
        if self.is_visible() && self.is_running() {
            AnimationFrameRequest::NextFrame
        } else {
            AnimationFrameRequest::None
        }
    }

    fn dispatch_pointer_move(
        &mut self,
        event: &mut PointerMoveEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _key: NodeKey,
    ) {
        self.follow(event.pointer.local_x);
    }

    fn dispatch_pointer_down(
        &mut self,
        event: &mut PointerDownEvent,
        _control: &mut ViewportControl<'_>,
        _arena: &NodeArena,
        _key: NodeKey,
    ) {
        if event.pointer.button == Some(PointerButton::Left) {
            // A finger may leave the canvas and still move the paddle.
            event.meta.request_pointer_capture();
            self.follow(event.pointer.local_x);
            if self.is_running() {
                self.change(Game::launch);
            }
        }
    }
}

impl ElementTrait for GameCanvas {
    fn stable_id(&self) -> u64 {
        self.id
    }

    fn parent_id(&self) -> Option<u64> {
        self.parent_id
    }

    fn set_parent_id(&mut self, id: Option<u64>) {
        self.parent_id = id;
    }

    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: self.id,
            parent_id: self.parent_id,
            x: self.position.0,
            y: self.position.1,
            width: self.size.0,
            height: self.size.1,
            border_radius: 0.0,
            should_render: self.is_visible(),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn apply_prop(
        &mut self,
        _arena: &mut NodeArena,
        _key: NodeKey,
        _context: &ApplyContext<'_>,
        name: &'static str,
        value: PropValue,
    ) -> PropApplyOutcome {
        match self.set(name, value) {
            Ok(()) => PropApplyOutcome::Applied,
            Err(_) => PropApplyOutcome::DecodeFailed(name),
        }
    }

    fn prepared_gpu_paint_source(&self) -> Option<&GpuPaintSource> {
        self.source.as_ref()
    }

    fn retained_paint_signature(&self) -> u64 {
        self.source.as_ref().map_or(0, GpuPaintSource::revision)
    }

    fn retained_paint_signature_is_complete(&self) -> bool {
        self.source.is_some() || !self.is_visible()
    }

    fn supports_retained_command_replay(&self) -> bool {
        true
    }

    fn local_dirty_flags(&self) -> DirtyFlags {
        self.dirty
    }

    fn clear_local_dirty_flags(&mut self, flags: DirtyFlags) {
        self.dirty = self.dirty.without(flags);
    }
}

impl HostBuilder for GameCanvas {
    fn build_descriptor(
        node: &RsxElementNode,
        path: &[u64],
        _context: &BuildCtx,
    ) -> Result<ElementDescriptor, String> {
        let mut hasher = DefaultHasher::new();
        ("GameCanvas", path).hash(&mut hasher);
        let mut canvas = Self {
            id: hasher.finish(),
            parent_id: None,
            game: None,
            status: None,
            animation_on: None,
            view: View::Finished,
            pointer: None,
            lean: 0.0,
            offset: (0.0, 0.0),
            position: (0.0, 0.0),
            size: (0.0, 0.0),
            dirty: DirtyFlags::ALL,
            advanced: None,
            needs_picture: true,
            source_id: GpuPaintSourceId::new(),
            source: None,
            drawn: None,
            revision: 0,
        };
        for (name, value) in node.props.iter() {
            canvas.set(name, value.clone())?;
        }
        Ok(ElementDescriptor::leaf(Box::new(canvas)))
    }
}

/// A value that is the same prop as long as it is equal.
fn by_value<T: PartialEq + 'static>(value: T) -> PropValue {
    PropValue::Shared(SharedPropValue::with_value_eq(Rc::new(value), |a, b| {
        let a = a.downcast_ref::<T>();
        a.is_some() && a == b.downcast_ref()
    }))
}

/// The picture of `game`. `status` gets what the game has to say.
#[component]
pub fn GameView(
    game: &SharedGame,
    view: View,
    status: &Binding<Status>,
    animation_on: &Binding<bool>,
) -> RsxNode {
    host_builder_node::<GameCanvas>("GameCanvas")
        .with_prop("game", by_value(game.clone()))
        .with_prop("view", by_value(view))
        .with_prop("status", status.clone().into_prop_value())
        .with_prop("animation_on", animation_on.clone().into_prop_value())
}
