//! The groups around a segment.

use std::cmp::Reverse;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::{ExcludeReason, LayerGroup, Masks, SectionEffect};
use crate::view::compositor::property_tree::{
    ClipNodeId, EffectNodeId, SnapNodeId, TransformNodeId,
};
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::child_clips::ChildClips;
use crate::view::frame_graph::scene::groups::GroupRefs;
use crate::view::frame_graph::scene::resolve::Resolver;
use crate::view::frame_graph::scene::resolve::error::{ResolveError, Resolved};
use crate::view::frame_graph::scene::resolve::properties::{self, PropertySource};
use crate::view::node_arena::NodeKey;

/// The owners around something whose child clips do not apply to it.
pub(super) type Escaped = Rc<[NodeKey]>;

/// A group with everything a section of it needs, already checked.
#[derive(Clone)]
pub(super) struct Layer {
    pub group: LayerGroup,
    pub effect: SectionEffect,
    /// The clip the group's owner paints under.
    pub clip: Option<ClipNodeId>,
    /// The clip that decides over that one and everything above it, if one
    /// replaces what is above it.
    pub nearest_replace: Option<ClipNodeId>,
    pub escaped: Escaped,
    pub host_delta: [f32; 2],
    /// How many owners the group's is above the segment's.
    height: usize,
}

/// An owner and everything around it, innermost first.
struct Line {
    owner: Option<NodeKey>,
    /// Shared by everything directly inside the same owner.
    around: Rc<[NodeKey]>,
}

impl Line {
    fn iter(&self) -> impl Iterator<Item = NodeKey> {
        self.owner.into_iter().chain(self.around.iter().copied())
    }
}

type Place = (
    Option<SnapNodeId>,
    Option<TransformNodeId>,
    Option<EffectNodeId>,
);

pub(super) struct Paths<'a, P> {
    properties: &'a P,
    child_clips: &'a ChildClips,
    host_offset: [f32; 2],
    /// The owner and the ones around it, by owner. Only of those that have
    /// something inside.
    lines: FxHashMap<SnapNodeId, Rc<[NodeKey]>>,
    paths: FxHashMap<Place, Result<Rc<[Layer]>, ExcludeReason>>,
    escaped: FxHashMap<ClipNodeId, Resolved<Escaped>>,
    masks: FxHashMap<MaskPlace, Masks>,
    nothing: Escaped,
    /// Of what no group applies to.
    no_path: Rc<[Layer]>,
}

/// What is masked, by its innermost parent, the owner of the section it is
/// in, and the memory of what it escapes.
type MaskPlace = (SnapNodeId, Option<NodeKey>, *const NodeKey);

impl<'a, P: PropertySource> Paths<'a, P> {
    pub(super) fn new<C>(scene: &'a Scene<C>, properties: &'a P, host_offset: [f32; 2]) -> Self {
        Self {
            properties,
            child_clips: scene.child_clips(),
            host_offset,
            lines: FxHashMap::default(),
            paths: FxHashMap::default(),
            escaped: FxHashMap::default(),
            masks: FxHashMap::default(),
            nothing: Rc::new([]),
            no_path: Rc::new([]),
        }
    }

    /// Makes room for the paths of about `count` more segments.
    pub(super) fn reserve(&mut self, count: usize) {
        self.paths.reserve(count);
    }

    /// The groups that apply to a segment, outermost first. An outer owner's
    /// come first; one owner's transform is outside its effect.
    pub(super) fn path(
        &mut self,
        resolver: &mut Resolver<'_, P>,
        groups: &GroupRefs,
    ) -> Result<Rc<[Layer]>, ExcludeReason> {
        if groups.transform.is_none() && groups.effect.is_none() {
            return Ok(Rc::clone(&self.no_path));
        }
        let place = (groups.snap, groups.transform, groups.effect);
        if let Some(path) = self.paths.get(&place) {
            return path.clone();
        }
        let path = self.trace(resolver, groups);
        self.paths.insert(place, path.clone());
        path
    }

    /// Whether `inner` is strictly inside `outer`, on the way up from `snap`.
    pub(super) fn is_inside(
        &mut self,
        snap: Option<SnapNodeId>,
        inner: NodeKey,
        outer: NodeKey,
    ) -> bool {
        let Ok(line) = self.line(snap) else {
            return false;
        };
        let at = |owner| line.iter().position(|other| other == owner);
        matches!((at(inner), at(outer)), (Some(inner), Some(outer)) if inner < outer)
    }

    /// The owners around `snap` whose child clips apply to it but for the
    /// `escaped` ones, up to and with `within`, or all the way.
    pub(super) fn masks(
        &mut self,
        snap: Option<SnapNodeId>,
        within: Option<NodeKey>,
        escaped: &Escaped,
    ) -> Resolved<Masks> {
        let Some(snap) = snap.filter(|snap| Some(snap.0) != within) else {
            return Ok(Rc::clone(&self.nothing));
        };
        let node = properties::snap(self.properties, snap)?;
        let Some(parent) = node.parent else {
            return Ok(Rc::clone(&self.nothing));
        };
        let place = (parent, within, escaped.as_ptr());
        if let Some(masks) = self.masks.get(&place) {
            return Ok(Rc::clone(masks));
        }
        let line = self.line(Some(parent))?;
        let applies =
            |owner: &NodeKey| self.child_clips.get(*owner).is_some() && !escaped.contains(owner);
        let mut masks = Vec::new();
        for owner in line.iter() {
            masks.extend(Some(owner).filter(applies));
            if Some(owner) == within {
                break;
            }
        }
        masks.reverse();
        let masks = if masks.is_empty() {
            Rc::clone(&self.nothing)
        } else {
            masks.into()
        };
        self.masks.insert(place, Rc::clone(&masks));
        Ok(masks)
    }

    /// The owners whose child clips do not apply to what is right under
    /// `replace`, the nearest clip that replaces what is above it.
    pub(super) fn escaped(
        &mut self,
        resolver: &Resolver<'_, P>,
        replace: Option<ClipNodeId>,
    ) -> Resolved<Escaped> {
        let Some(replace) = replace else {
            return Ok(Rc::clone(&self.nothing));
        };
        if let Some(escaped) = self.escaped.get(&replace) {
            return escaped.clone();
        }
        let escaped = self.trace_escaped(resolver, replace);
        self.escaped.insert(replace, escaped.clone());
        escaped
    }

    fn trace_escaped(
        &mut self,
        resolver: &Resolver<'_, P>,
        replace: ClipNodeId,
    ) -> Resolved<Escaped> {
        let line: Vec<_> = self.line(Some(SnapNodeId(replace.owner)))?.iter().collect();
        let mut escaped = Vec::new();
        let mut above = &line[..];
        while let Some((&owner, rest)) = above.split_first() {
            above = rest;
            if let Some(scope) = resolver.replaced_mask_scope(owner) {
                let end = above.iter().position(|&other| Some(other) == scope);
                let (between, rest) = above.split_at(end.unwrap_or(above.len()));
                escaped.extend(between);
                above = rest;
            }
        }
        Ok(escaped.into())
    }

    fn trace(
        &mut self,
        resolver: &mut Resolver<'_, P>,
        groups: &GroupRefs,
    ) -> Result<Rc<[Layer]>, ExcludeReason> {
        let line = self.line(groups.snap)?;
        let mut layers = Vec::new();

        let mut cursor = groups.transform;
        let mut below = None;
        while let Some(id) = cursor {
            let transform = resolver.transform(id)?;
            let effect = SectionEffect::Transform {
                matrix: transform.matrix,
                class: transform.class,
            };
            let group = LayerGroup::Transform(id);
            let height = climb(&line, group, &mut below)?;
            layers.push(self.layer(resolver, group, effect, height)?);
            cursor = resolver.transform_above(id)?;
        }

        let mut cursor = groups.effect;
        let mut below = None;
        while let Some(id) = cursor {
            let opacity = resolver.opacity(id)?;
            let group = LayerGroup::Effect(id);
            let height = climb(&line, group, &mut below)?;
            if opacity != 1.0 {
                let effect = SectionEffect::Opacity(opacity);
                layers.push(self.layer(resolver, group, effect, height)?);
            }
            cursor = resolver.effect_above(id)?;
        }

        let is_effect = |layer: &Layer| matches!(layer.group, LayerGroup::Effect(_));
        layers.sort_by_key(|layer| (Reverse(layer.height), is_effect(layer)));
        Ok(layers.into())
    }

    fn layer(
        &mut self,
        resolver: &mut Resolver<'_, P>,
        group: LayerGroup,
        effect: SectionEffect,
        height: usize,
    ) -> Resolved<Layer> {
        let clip = resolver.paint_clip(group.into())?;
        resolver.folded_clip(clip)?;
        let snap = Some(SnapNodeId(group.owner()));
        let nearest_replace = resolver.nearest_replace(clip)?;
        Ok(Layer {
            group,
            effect,
            clip,
            nearest_replace,
            escaped: self.escaped(resolver, nearest_replace)?,
            host_delta: resolver.host_delta(snap, self.host_offset)?,
            height,
        })
    }

    fn line(&mut self, snap: Option<SnapNodeId>) -> Resolved<Line> {
        let parent = match snap {
            Some(snap) => properties::snap(self.properties, snap)?.parent,
            None => None,
        };
        let around = match parent {
            None => Rc::clone(&self.nothing),
            Some(parent) => match self.lines.get(&parent) {
                Some(line) => Rc::clone(line),
                None => {
                    let line = self.climb_from(parent)?;
                    self.lines.insert(parent, Rc::clone(&line));
                    line
                }
            },
        };
        Ok(Line {
            owner: snap.map(|snap| snap.0),
            around,
        })
    }

    fn climb_from(&self, leaf: SnapNodeId) -> Resolved<Rc<[NodeKey]>> {
        let mut line = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cursor = Some(leaf);
        while let Some(id) = cursor {
            if !seen.insert(id) {
                return Err(ResolveError::Cyclic(id.into()));
            }
            cursor = properties::snap(self.properties, id)?.parent;
            line.push(id.0);
        }
        Ok(line.into())
    }
}

/// Where the group's owner is on `line`. It has to be above the last one,
/// which also ends every circle.
fn climb(
    line: &Line,
    group: LayerGroup,
    below: &mut Option<usize>,
) -> Result<usize, ExcludeReason> {
    let height = line.iter().position(|owner| owner == group.owner());
    let height = height.filter(|height| below.is_none_or(|below| below < *height));
    *below = height;
    height.ok_or(ExcludeReason::Misplaced(group.into()))
}
