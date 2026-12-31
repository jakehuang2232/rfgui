use crate::style::ClipMode;
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::popup_stack::PopupStack;

use super::{BoxModelSnapshot, Element, ElementTrait, Rect, Text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitTestSource {
    PopupStack,
    ViewportRoot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HitTestTarget {
    pub root_key: NodeKey,
    pub target_key: NodeKey,
    pub source: HitTestSource,
}

/// The viewport point a hit test looks at, on its way down to a node: where
/// that is in the space of the node's parent's children, and whether it is
/// in every clip on the way there. Each clip tests the point in the space
/// the clip is in, since a transform may turn or tilt one against another.
#[derive(Clone, Copy)]
struct HitTestPoint {
    x: f32,
    y: f32,
    viewport_x: f32,
    viewport_y: f32,
    is_in_clips: bool,
    /// Whether it is in those around the innermost transformed ancestor,
    /// which also cut what is anchored outside the clips in between.
    is_in_transform_clips: bool,
}

impl HitTestPoint {
    /// Where the viewport point arrives at `key`, through its ancestors;
    /// `None` if one of them draws nothing there or lets it pass through.
    fn at_node(arena: &NodeArena, key: NodeKey, viewport_x: f32, viewport_y: f32) -> Option<Self> {
        let mut path = vec![key];
        while let Some(parent) = path.last().and_then(|&key| arena.parent_of(key)) {
            if path.len() > arena.len() {
                break;
            }
            path.push(parent);
        }
        let mut point = Self {
            x: viewport_x,
            y: viewport_y,
            viewport_x,
            viewport_y,
            is_in_clips: true,
            is_in_transform_clips: true,
        };
        if let Some(root) = path.last().and_then(|&root| arena.get(root)) {
            point.is_in_clips = super::host_element(root.element.as_ref())
                .and_then(Element::root_hit_test_clip_rect)
                .is_none_or(|clip| clip.contains(viewport_x, viewport_y));
        }
        for &ancestor in path[1..].iter().rev() {
            if let Some(node) = arena.get(ancestor) {
                point = HitTestSpaces::of(arena, node.element.as_ref(), point)?.children;
            }
        }
        Some(point)
    }
}

/// A hit test's point in the spaces of one node.
struct HitTestSpaces {
    /// In its own layout space, before its transform; `is_in_clips` says
    /// whether a hit on the node itself is.
    own: HitTestPoint,
    /// As it arrives at the node's children.
    children: HitTestPoint,
}

impl HitTestSpaces {
    /// `None` if the pointer passes through `host` and all below it, or if
    /// its transform shows none of it at `point`.
    fn of(arena: &NodeArena, host: &dyn ElementTrait, point: HitTestPoint) -> Option<Self> {
        if host.ignores_pointer() {
            return None;
        }
        let mut own = point;
        (own.x, own.y) = host_point_before_transform(host, point.x, point.y)?;
        let mut children = own;
        match super::host_element(host) {
            // A span its formatting context's root installs is never placed
            // on its own: it clips neither itself nor its children.
            Some(element) if !element.is_inline_ifc_owned() => {
                own.is_in_clips = match element.replaced_hit_clip() {
                    None => point.is_in_clips,
                    // The viewport stays put, however the ancestors transform.
                    Some((ClipMode::Viewport, clip)) => Rect {
                        x: 0.0,
                        y: 0.0,
                        ..clip
                    }
                    .contains(point.viewport_x, point.viewport_y),
                    Some((_, clip)) => {
                        point.is_in_transform_clips && clip.contains(point.x, point.y)
                    }
                };
                if element.is_transformed() {
                    children.is_in_transform_clips = own.is_in_clips;
                }
                // Children that fit are not clipped, so a transform can show
                // one outside.
                children.is_in_clips = own.is_in_clips
                    && (element.inner_clip_rect().contains(own.x, own.y)
                        || !element.clips_children(arena));
                let (dx, dy) = element.children_space_offset();
                children.x += dx;
                children.y += dy;
            }
            _ => own.is_in_clips = true,
        }
        // Of a node that is not drawn only what escapes it is.
        let is_drawn = host.box_model_snapshot().should_render;
        own.is_in_clips &= is_drawn;
        children.is_in_clips &= is_drawn;
        Some(Self { own, children })
    }
}

pub(crate) fn hit_test_pointer_target(
    arena: &NodeArena,
    popup_stack: &PopupStack,
    root_keys: &[NodeKey],
    viewport_x: f32,
    viewport_y: f32,
) -> Option<HitTestTarget> {
    hit_test_popup_stack(arena, popup_stack, viewport_x, viewport_y)
        .or_else(|| hit_test_viewport_roots(arena, root_keys, viewport_x, viewport_y))
}

pub fn hit_test(
    arena: &NodeArena,
    root_key: NodeKey,
    viewport_x: f32,
    viewport_y: f32,
) -> Option<NodeKey> {
    hit_test_subtree(
        arena,
        root_key,
        HitTestPoint::at_node(arena, root_key, viewport_x, viewport_y)?,
        ParentGate::Open,
    )
    .filter(|key| arena.interactive(*key))
}

#[cfg(test)]
pub(crate) fn hit_test_stacked(
    arena: &NodeArena,
    popup_stack: &PopupStack,
    viewport_x: f32,
    viewport_y: f32,
) -> Option<(NodeKey, NodeKey)> {
    hit_test_popup_stack(arena, popup_stack, viewport_x, viewport_y)
        .filter(|target| arena.interactive(target.target_key))
        .map(|target| (target.root_key, target.target_key))
}

pub fn hit_test_roots(
    arena: &NodeArena,
    root_keys: &[NodeKey],
    viewport_x: f32,
    viewport_y: f32,
) -> Option<(usize, NodeKey)> {
    root_keys
        .iter()
        .enumerate()
        .rev()
        .find_map(|(root_index, &root_key)| {
            let point = HitTestPoint::at_node(arena, root_key, viewport_x, viewport_y)?;
            hit_test_subtree(arena, root_key, point, ParentGate::Open)
                .map(|target_key| (root_index, target_key))
        })
        .filter(|(_, key)| arena.interactive(*key))
}

fn hit_test_popup_stack(
    arena: &NodeArena,
    popup_stack: &PopupStack,
    viewport_x: f32,
    viewport_y: f32,
) -> Option<HitTestTarget> {
    for stable_id in popup_stack.iter_top_down() {
        let Some(popup_key) = arena.find_by_stable_id(stable_id) else {
            continue;
        };
        if arena.is_untouchable(popup_key) {
            continue;
        }
        let point = HitTestPoint::at_node(arena, popup_key, viewport_x, viewport_y);
        let Some(target_key) =
            point.and_then(|point| hit_test_subtree(arena, popup_key, point, ParentGate::Open))
        else {
            continue;
        };
        return Some(HitTestTarget {
            root_key: arena.root_for(popup_key),
            target_key,
            source: HitTestSource::PopupStack,
        });
    }
    None
}

fn hit_test_viewport_roots(
    arena: &NodeArena,
    root_keys: &[NodeKey],
    viewport_x: f32,
    viewport_y: f32,
) -> Option<HitTestTarget> {
    let roots = root_keys.iter().rev().copied();
    let mut touchable = roots.filter(|&key| !arena.is_untouchable(key));
    touchable.find_map(|root_key| {
        let point = HitTestPoint::at_node(arena, root_key, viewport_x, viewport_y)?;
        hit_test_subtree(arena, root_key, point, ParentGate::Open).map(|target_key| HitTestTarget {
            root_key,
            target_key,
            source: HitTestSource::ViewportRoot,
        })
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParentGate {
    Open,
    OutsideParentSelf,
}

fn hit_test_subtree(
    arena: &NodeArena,
    key: NodeKey,
    point: HitTestPoint,
    parent_gate: ParentGate,
) -> Option<NodeKey> {
    let node = arena.get(key)?;
    let element = node.element.as_ref();
    if parent_gate == ParentGate::OutsideParentSelf && !element_can_escape_parent_hit_gate(element)
    {
        return None;
    }
    if element.is_backface_culled() {
        return None;
    }

    let snapshot = element.box_model_snapshot();
    let lets_overflow_out = lets_overflow_out(element);
    let has_escape_descendant =
        lets_overflow_out || element_has_parent_hit_gate_escape_descendant(element);
    if !snapshot.should_render && !has_escape_descendant {
        return None;
    }

    let spaces = HitTestSpaces::of(arena, element, point)?;
    let (hit_x, hit_y) = (spaces.own.x, spaces.own.y);
    let in_self = spaces.own.is_in_clips
        && point_in_box_model(&snapshot, hit_x, hit_y)
        && element.hit_test_visible_at(hit_x, hit_y);
    if !in_self && !has_escape_descendant {
        return None;
    }

    // A background parent can still contain the active modal. Traverse
    // its children with the usual transform and clip, but never return it.
    let hit_self = in_self && arena.in_active_scope(key);
    if hit_self && element.intercepts_pointer_at(hit_x, hit_y) {
        return Some(key);
    }

    let child_gate = if in_self || lets_overflow_out {
        ParentGate::Open
    } else {
        ParentGate::OutsideParentSelf
    };
    let children = element
        .as_any()
        .downcast_ref::<Element>()
        .and_then(Element::hit_test_children)
        .unwrap_or_else(|| node.children.to_vec());
    drop(node);

    for child_key in children.iter().rev() {
        if let Some(target_key) = hit_test_subtree(arena, *child_key, spaces.children, child_gate) {
            return Some(target_key);
        }
    }

    if hit_self { Some(key) } else { None }
}

/// Where `host` draws the point `(x, y)` of its parent's children, before its
/// transform; `None` if it draws nothing there.
pub(crate) fn host_point_before_transform(
    host: &dyn ElementTrait,
    x: f32,
    y: f32,
) -> Option<(f32, f32)> {
    if let Some(element) = super::host_element(host) {
        element.point_before_transform(x, y)
    } else if let Some(text) = host.as_any().downcast_ref::<Text>() {
        text.point_before_transform(x, y)
    } else {
        Some((x, y))
    }
}

/// Whether what is below `node` can be hit outside of it.
fn lets_overflow_out(node: &dyn ElementTrait) -> bool {
    super::host_element(node).is_some_and(Element::lets_overflow_out)
}

fn element_has_parent_hit_gate_escape_descendant(node: &dyn ElementTrait) -> bool {
    node.as_any()
        .downcast_ref::<Element>()
        .is_some_and(|element| {
            element.has_absolute_descendant_for_hit_test() || element.shows_moved_descendant()
        })
}

fn element_can_escape_parent_hit_gate(node: &dyn ElementTrait) -> bool {
    if node.has_retained_transform_surface() {
        return true;
    }
    let Some(element) = node.as_any().downcast_ref::<Element>() else {
        return false;
    };
    if element.has_absolute_descendant_for_hit_test() || element.shows_moved_descendant() {
        return true;
    }
    element_is_parent_hit_gate_escape(element)
}

fn element_is_parent_hit_gate_escape(element: &Element) -> bool {
    if !element.is_absolute_positioned_for_hit_test() {
        return false;
    }
    match element.clip_mode_for_hit_test() {
        ClipMode::Parent => false,
        // The element's own `hit_test_visible_at` and box test still decide the
        // final hit. This gate only decides whether traversal may pass the
        // immediate parent bounds.
        ClipMode::Viewport => true,
        ClipMode::AnchorParent => true,
    }
}

fn point_in_box_model(snapshot: &BoxModelSnapshot, x: f32, y: f32) -> bool {
    if snapshot.width <= 0.0 || snapshot.height <= 0.0 {
        return false;
    }

    let left = snapshot.x;
    let top = snapshot.y;
    let right = left + snapshot.width;
    let bottom = top + snapshot.height;
    if x < left || x > right || y < top || y > bottom {
        return false;
    }

    let r = snapshot
        .border_radius
        .max(0.0)
        .min(snapshot.width * 0.5)
        .min(snapshot.height * 0.5);
    if r <= 0.0 {
        return true;
    }

    let tl = (left + r, top + r);
    let tr = (right - r, top + r);
    let bl = (left + r, bottom - r);
    let br = (right - r, bottom - r);

    if x < tl.0 && y < tl.1 {
        return distance_sq(x, y, tl.0, tl.1) <= r * r;
    }
    if x > tr.0 && y < tr.1 {
        return distance_sq(x, y, tr.0, tr.1) <= r * r;
    }
    if x < bl.0 && y > bl.1 {
        return distance_sq(x, y, bl.0, bl.1) <= r * r;
    }
    if x > br.0 && y > br.1 {
        return distance_sq(x, y, br.0, br.1) <= r * r;
    }

    true
}

fn distance_sq(x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x1 - x2;
    let dy = y1 - y2;
    dx * dx + dy * dy
}
