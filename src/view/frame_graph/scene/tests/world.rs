//! Hand-made scenes for the stages after resolving. Elements hand their
//! state down as recorded components do.

use glam::{Mat4, Vec2, Vec3};
use rustc_hash::{FxHashMap, FxHashSet};
use slotmap::SlotMap;

use crate::ui::Rect;
use crate::view::base_component::{
    Rect as LayoutRect, ScrollAxisSnapshot, ScrollbarInteractionWitness, ScrollbarOverlayWitness,
    ScrollbarPaintStateWitness, Size,
};
use crate::view::compositor::property_tree::{
    ClipBehavior, ClipGeometry, ClipNodeId, ClipNodeRole, ClipNodeSnapshot, EffectNodeId,
    EffectNodeSnapshot, LayoutPositionNodeId, LayoutPositionNodeSnapshot, ScrollNodeId,
    ScrollNodeSnapshot, SnapNode, SnapNodeId, SpatialPositionReference, TransformNodeId,
    TransformNodeSnapshot, VisualOffsetNodeId, VisualOffsetNodeSnapshot,
};
use crate::view::frame_graph::scene::child_clips::ChildClip;
use crate::view::frame_graph::scene::groups::{GroupRefs, SegmentFrame};
use crate::view::frame_graph::scene::isolate::{Isolation, LoneCommand};
use crate::view::frame_graph::scene::planner::{Properties, ScenePlanner};
use crate::view::frame_graph::scene::resolve::properties::PropertySource;
use crate::view::frame_graph::scene::targets::{Composite, Draw, Entry, Targets};
use crate::view::frame_graph::scene::view::View;
use crate::view::frame_graph::scene::{
    Command, CommandId, CommandTraits, OrderItem, Scene, SegmentId,
};
use crate::view::frame_graph::schedule::command::{ContentVersion, EffectSet, Permits};
use crate::view::node_arena::NodeKey;
use crate::view::paint::scene_recorder::recorded_frame::changed;

pub(in crate::view::frame_graph::scene) const VIEW: View = View {
    scale: 1.0,
    host_offset: [0.0; 2],
    incoming_scissor: None,
    target_size: [800, 600],
    max_texture_dimension: 8192,
};

/// A name, for telling commands apart.
type Name = &'static str;

#[derive(Default)]
pub(in crate::view::frame_graph::scene) struct World {
    pub scene: Scene<Name>,
    pub nodes: Nodes,
    keys: SlotMap<NodeKey, ()>,
    elements: FxHashMap<NodeKey, Element>,
    last_content: ContentVersion,
    planner: ScenePlanner,
    /// Those the planner saw last.
    planned: Option<Nodes>,
}

/// The property nodes. Take one away to break what refers to it.
#[derive(Clone, Default)]
pub(in crate::view::frame_graph::scene) struct Nodes {
    pub transforms: FxHashMap<TransformNodeId, TransformNodeSnapshot>,
    pub clips: FxHashMap<ClipNodeId, ClipNodeSnapshot>,
    pub effects: FxHashMap<EffectNodeId, EffectNodeSnapshot>,
    pub scrolls: FxHashMap<ScrollNodeId, ScrollNodeSnapshot>,
    pub positions: FxHashMap<LayoutPositionNodeId, LayoutPositionNodeSnapshot>,
    pub snaps: FxHashMap<SnapNodeId, SnapNode>,
    paint_clips: FxHashMap<NodeKey, Option<ClipNodeId>>,
}

#[derive(Clone, Copy)]
struct Element {
    paint: GroupRefs,
    contents: GroupRefs,
}

/// What an element does to itself and its contents.
#[derive(Clone, Copy, Default)]
pub(in crate::view::frame_graph::scene) struct Style {
    pub transform: Option<Mat4>,
    pub opacity: Option<f32>,
    /// Clips the element itself, instead of every clip around it.
    pub clip_to_viewport: Option<[u32; 4]>,
    pub clip_contents: Option<[u32; 4]>,
    pub scroll: Option<[f32; 2]>,
    /// Coordinates are relative to this point of another element's frame.
    pub anchor: Option<(NodeKey, [f32; 2])>,
}

pub(in crate::view::frame_graph::scene) fn moved_by(x: f32, y: f32) -> Style {
    Style {
        transform: Some(Mat4::from_translation(Vec3::new(x, y, 0.0))),
        ..Style::default()
    }
}

pub(in crate::view::frame_graph::scene) fn faded(opacity: f32) -> Style {
    Style {
        opacity: Some(opacity),
        ..Style::default()
    }
}

impl World {
    pub fn element(&mut self, parent: Option<NodeKey>, style: Style) -> NodeKey {
        let owner = self.keys.insert(());
        let snap = SnapNode {
            parent: parent.map(SnapNodeId),
            frame: None,
            points: [None; 2],
        };
        self.nodes.snaps.insert(SnapNodeId(owner), snap);
        let inherited =
            parent.map_or_else(GroupRefs::default, |parent| self.elements[&parent].contents);
        let mut paint = GroupRefs {
            snap: Some(SnapNodeId(owner)),
            ..inherited
        };
        self.nodes.add_position(owner, style.anchor);
        if style.anchor.is_some() {
            paint.frame = SegmentFrame::Layout;
            paint.layout_position = Some(LayoutPositionNodeId(owner));
        }
        if let Some(matrix) = style.transform {
            paint.transform = Some(self.nodes.add_transform(owner, inherited, matrix));
        }
        if let Some(opacity) = style.opacity {
            paint.effect = Some(self.nodes.add_effect(owner, inherited, opacity));
        }
        if let Some(scissor) = style.clip_to_viewport {
            let role = ClipNodeRole::SelfClip;
            paint.clip = Some(self.nodes.add_clip(owner, role, None, scissor));
        }
        let mut contents = paint;
        if let Some(scissor) = style.clip_contents {
            let role = ClipNodeRole::ContentsClip;
            contents.clip = Some(self.nodes.add_clip(owner, role, paint.clip, scissor));
        }
        if let Some(offset) = style.scroll {
            contents.scroll = Some(self.nodes.add_scroll(owner, inherited, offset));
        }
        self.nodes.paint_clips.insert(owner, paint.clip);
        self.elements.insert(owner, Element { paint, contents });
        owner
    }

    /// Paints a rectangle that may be culled and takes everything on itself.
    pub fn paint(&mut self, owner: NodeKey, name: Name, bounds: [f32; 4]) -> CommandId {
        let segment = self.segment(owner);
        self.add(segment, name, bounds)
    }

    /// Clips everything inside of `owner` to a rectangle whose corners have
    /// this radius.
    pub fn clip_children(&mut self, owner: NodeKey, bounds: [f32; 4], radius: f32) {
        let [x, y, width, height] = bounds;
        let clip = ChildClip {
            groups: self.elements[&owner].paint,
            rect: Rect::new(x, y, width, height),
            radii: [radius; 4],
        };
        self.scene.set_child_clip(owner, Some(clip));
    }

    /// Adds an empty segment to the end of the frame.
    pub fn segment(&mut self, owner: NodeKey) -> SegmentId {
        let last = self.last_of(self.scene.root());
        let groups = self.elements[&owner].paint;
        let root = self.scene.root();
        self.scene.insert_segment(root, last, groups).unwrap()
    }

    pub fn add(
        &mut self,
        segment: SegmentId,
        name: Name,
        [x, y, width, height]: [f32; 4],
    ) -> CommandId {
        self.last_content.0 += 1;
        let command = Command {
            traits: CommandTraits {
                bounds: Some(Rect::new(x, y, width, height)),
                permits: Permits::CULL | Permits::MERGE | Permits::ORDER_BY_RESOURCES,
                absorbs: EffectSet::all(),
                retargetable: true,
                draws_gpu_source: false,
            },
            content: self.last_content,
            params: name,
        };
        let last = self.last_of(segment);
        self.scene.insert_command(segment, last, command).unwrap()
    }

    fn last_of(&self, segment: SegmentId) -> Option<OrderItem> {
        let mut items: Vec<_> = self.scene.paint_order().collect();
        items.retain(|&item| self.scene.parent(item) == Some(segment));
        items.pop()
    }

    pub fn change(&mut self, command: CommandId, change: impl FnOnce(&mut CommandTraits)) {
        let mut changed = self.scene.command(command).unwrap().clone();
        change(&mut changed.traits);
        self.last_content.0 += 1;
        changed.content = self.last_content;
        self.scene.update_content(command, changed).unwrap();
    }

    pub fn isolation(&mut self, view: &View) -> Isolation {
        self.run(view).0
    }

    pub fn targets(&mut self, view: &View) -> Targets {
        self.run(view).1
    }

    /// Any command called "solid" fades exactly. Checks that planning on from
    /// the last run comes to the same as planning from scratch.
    pub fn run(&mut self, view: &View) -> (Isolation, Targets) {
        let written = self
            .planned
            .as_ref()
            .map(|planned| self.nodes.written_since(planned));
        let nodes = Properties {
            nodes: &self.nodes,
            written: written.as_ref(),
        };
        let deltas = self.scene.take_deltas();
        let fades = |lone: LoneCommand<'_, Name>| lone.command.params == "solid";
        self.planner.plan(&self.scene, &deltas, nodes, view, fades);

        let mut fresh = ScenePlanner::default();
        let nodes = Properties {
            nodes: &self.nodes,
            written: None,
        };
        fresh.plan(&self.scene, &[], nodes, view, fades);
        assert_eq!(self.planner.isolation(), fresh.isolation());
        assert_eq!(self.planner.targets(), fresh.targets());
        self.planned = Some(self.nodes.clone());
        let (isolation, targets) = (self.planner.isolation(), self.planner.targets());
        (isolation.clone(), targets.clone())
    }

    /// The commands in the order they are drawn. `[ ]` is a target, `( )` a
    /// round mask, and `< >` a layer for masks that did not fit.
    pub fn outline(&self, targets: &Targets) -> String {
        self.outline_of(targets, &targets.root)
    }

    fn outline_of(&self, targets: &Targets, entries: &[Entry]) -> String {
        let entries = entries.iter().map(|entry| match entry {
            Entry::Draw(draw) => self.scene.command(draw.command).unwrap().params.into(),
            Entry::PushMask(_) => "(".into(),
            Entry::PopMask(_) => ")".into(),
            Entry::Composite(composite) => {
                let mut all = targets.targets.iter();
                let target = all.find(|target| target.key == composite.target);
                let inside = self.outline_of(targets, &target.unwrap().entries);
                format!("[{inside}]")
            }
            Entry::Layer(layer) => format!("<{}>", self.outline_of(targets, &layer.entries)),
        });
        entries.collect::<Vec<_>>().join(" ")
    }
}

/// How `command` is drawn, wherever that is.
pub(in crate::view::frame_graph::scene) fn drawn(targets: &Targets, command: CommandId) -> Draw {
    let lists = targets.targets.iter().map(|target| &target.entries);
    let mut draws = lists.chain([&targets.root]).flat_map(|list| list.iter());
    let draw = draws.find_map(|entry| match entry {
        Entry::Draw(draw) if draw.command == command => Some(*draw),
        _ => None,
    });
    draw.unwrap()
}

pub(in crate::view::frame_graph::scene) fn composites(entries: &[Entry]) -> Vec<Composite> {
    let composites = entries.iter().filter_map(|entry| match entry {
        Entry::Composite(composite) => Some(*composite),
        _ => None,
    });
    composites.collect()
}

impl Nodes {
    fn written_since(&self, old: &Self) -> FxHashSet<NodeKey> {
        let changes = [
            changed(&self.transforms, &old.transforms, |id| id.0),
            changed(&self.clips, &old.clips, |id| id.owner),
            changed(&self.effects, &old.effects, |id| id.0),
            changed(&self.scrolls, &old.scrolls, |id| id.0),
            changed(&self.positions, &old.positions, |id| id.0),
            changed(&self.snaps, &old.snaps, |id| id.0),
            changed(&self.paint_clips, &old.paint_clips, |owner| *owner),
        ];
        changes.into_iter().flatten().collect()
    }

    fn add_position(&mut self, owner: NodeKey, anchor: Option<(NodeKey, [f32; 2])>) {
        let (reference, at) = match anchor {
            Some((anchor, at)) => (SpatialPositionReference::Anchor(anchor), at),
            None => (SpatialPositionReference::Viewport, [0.0; 2]),
        };
        self.positions.insert(
            LayoutPositionNodeId(owner),
            LayoutPositionNodeSnapshot {
                id: LayoutPositionNodeId(owner),
                owner,
                reference,
                reference_scroll: None,
                translation_at_scroll_zero: at.into(),
                child_reference_offset_at_scroll_zero: [0.0; 2].into(),
                generation: 1,
            },
        );
    }

    fn add_transform(
        &mut self,
        owner: NodeKey,
        inherited: GroupRefs,
        local_matrix: Mat4,
    ) -> TransformNodeId {
        let id = TransformNodeId(owner);
        self.transforms.insert(
            id,
            TransformNodeSnapshot {
                id,
                owner,
                parent: inherited.transform,
                local_matrix,
                local_origin: Vec3::ZERO,
                local_generation: 1,
                generation: 1,
            },
        );
        id
    }

    fn add_effect(&mut self, owner: NodeKey, inherited: GroupRefs, opacity: f32) -> EffectNodeId {
        let id = EffectNodeId(owner);
        self.effects.insert(
            id,
            EffectNodeSnapshot {
                id,
                owner,
                parent: inherited.effect,
                opacity,
                generation: 1,
            },
        );
        id
    }

    fn add_clip(
        &mut self,
        owner: NodeKey,
        role: ClipNodeRole,
        parent: Option<ClipNodeId>,
        scissor: [u32; 4],
    ) -> ClipNodeId {
        let id = ClipNodeId { owner, role };
        self.clips.insert(
            id,
            ClipNodeSnapshot {
                id,
                owner,
                parent,
                geometry: ClipGeometry::Viewport(scissor),
                behavior: match role {
                    ClipNodeRole::SelfClip => ClipBehavior::Replace,
                    ClipNodeRole::ContentsClip => ClipBehavior::Intersect,
                },
                mask_scope: None,
                generation: 1,
            },
        );
        id
    }

    fn add_scroll(
        &mut self,
        owner: NodeKey,
        inherited: GroupRefs,
        offset: [f32; 2],
    ) -> ScrollNodeId {
        let id = ScrollNodeId(owner);
        let empty = LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        self.scrolls.insert(
            id,
            ScrollNodeSnapshot {
                id,
                owner,
                parent: inherited.scroll,
                offset: Vec2::from(offset),
                configured_axis: ScrollAxisSnapshot::Both,
                viewport: empty,
                content_size: Size {
                    width: 0.0,
                    height: 0.0,
                },
                layout_content_bounds_at_zero: empty,
                scrollbar_overlay: ScrollbarOverlayWitness {
                    vertical_track: None,
                    vertical_thumb: None,
                    horizontal_track: None,
                    horizontal_thumb: None,
                    interaction: ScrollbarInteractionWitness {
                        hovered: false,
                        dragging_axis: None,
                        has_interaction_timestamp: false,
                    },
                    paint_state: ScrollbarPaintStateWitness::NotPaintable,
                    sampled_alpha: 0.0,
                    shadow_blur_radius: 0.0,
                },
                generation: 1,
            },
        );
        id
    }
}

impl PropertySource for Nodes {
    fn transform(&self, id: TransformNodeId) -> Option<TransformNodeSnapshot> {
        self.transforms.get(&id).copied()
    }

    fn clip(&self, id: ClipNodeId) -> Option<ClipNodeSnapshot> {
        self.clips.get(&id).copied()
    }

    fn effect(&self, id: EffectNodeId) -> Option<EffectNodeSnapshot> {
        self.effects.get(&id).copied()
    }

    fn scroll(&self, id: ScrollNodeId) -> Option<ScrollNodeSnapshot> {
        self.scrolls.get(&id).copied()
    }

    fn layout_position(&self, id: LayoutPositionNodeId) -> Option<LayoutPositionNodeSnapshot> {
        self.positions.get(&id).copied()
    }

    fn visual_offset(&self, id: VisualOffsetNodeId) -> Option<VisualOffsetNodeSnapshot> {
        Some(VisualOffsetNodeSnapshot {
            id,
            owner: id.0,
            parent: None,
            offset: Vec2::ZERO,
            generation: 1,
        })
    }

    fn snap(&self, id: SnapNodeId) -> Option<SnapNode> {
        self.snaps.get(&id).copied()
    }

    fn paint_clip(&self, owner: NodeKey) -> Option<Option<ClipNodeId>> {
        self.paint_clips.get(&owner).copied()
    }
}
