//! Scene tree helpers — hover, scroll, snapshots, transform updates, box models.

use super::dispatch::{event_bounds, local_point_for_node};
use super::*;
use crate::ui::{PointerEnterEvent, PointerLeaveEvent};
use crate::view::base_component::{BoxModelSnapshot, DirtyFlags, ElementTrait};
use std::rc::Rc;

/// Tells the previous hover target and what is around it that the pointer is
/// off their scrollbars. The next move may never reach them: what it goes to
/// can stop the event. `next` keeps its scrollbar, which is what was hit.
fn leave_scrollbars(
    arena: &crate::view::node_arena::NodeArena,
    left: crate::view::node_arena::NodeKey,
    next: Option<crate::view::node_arena::NodeKey>,
) -> bool {
    let mut changed = false;
    let mut at = Some(left);
    while let Some(key) = at {
        at = arena.input_parent(key).filter(|&parent| parent != key);
        let is_pointed_at = Some(key) != next
            && arena
                .get(key)
                .is_some_and(|node| node.element.is_scrollbar_pointed_at());
        changed |= is_pointed_at
            && arena
                .mutate_element_ref_with_invalidation(key, |element, cx| {
                    element.leave_scrollbar();
                    cx.invalidate(crate::view::base_component::DirtyPassMask::RUNTIME);
                })
                .is_some();
    }
    changed
}

impl Viewport {
    pub(super) fn cancel_pointer_interactions(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
    ) -> bool {
        let mut changed = false;
        for &root_key in root_keys {
            changed |=
                crate::view::viewport::scene_helpers::cancel_pointer_interactions(arena, root_key);
        }
        changed
    }

    pub(in crate::view) fn apply_hover_target(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        target: Option<crate::view::node_arena::NodeKey>,
        recascade: &mut Vec<crate::view::node_arena::NodeKey>,
    ) -> bool {
        let target_path = hover_path_for_target(arena, root_keys, target);
        let target_root = target_path.first().copied();
        let mut changed = false;
        for &root_key in root_keys {
            // A valid target in another root proves this whole root should be
            // unhovered. An unresolved target still takes the conservative walk
            // so malformed parent links cannot certify an unchanged subtree.
            let root_target = match target_root {
                Some(owner) if owner != root_key => None,
                _ => target,
            };
            if update_hover_state(arena, root_key, root_target, &target_path, recascade) {
                changed = true;
            }
        }
        changed
    }

    pub(super) fn sync_hover_target(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        hovered_node_id: &mut Option<crate::view::node_arena::NodeKey>,
        next_target: Option<crate::view::node_arena::NodeKey>,
        pointer: crate::ui::PointerEventData,
        recascade: &mut Vec<crate::view::node_arena::NodeKey>,
    ) -> (bool, bool) {
        let transition_dispatched = crate::view::viewport::scene_helpers::dispatch_hover_transition(
            arena,
            root_keys,
            *hovered_node_id,
            next_target,
            pointer,
        );
        let hover_changed =
            Self::sync_hover_visual_only(arena, root_keys, hovered_node_id, next_target, recascade);
        (hover_changed, transition_dispatched)
    }

    pub(super) fn sync_hover_visual_only(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        hovered_node_id: &mut Option<crate::view::node_arena::NodeKey>,
        next_target: Option<crate::view::node_arena::NodeKey>,
        recascade: &mut Vec<crate::view::node_arena::NodeKey>,
    ) -> bool {
        let left = std::mem::replace(hovered_node_id, next_target)
            .filter(|&left| Some(left) != next_target)
            .is_some_and(|left| leave_scrollbars(arena, left, next_target));
        Self::apply_hover_target(arena, root_keys, next_target, recascade) || left
    }

    /// Recascades the text under the elements whose hover change moved a
    /// field their descendants inherit, such as a hover `color`.
    pub(super) fn recascade_hover_text(&mut self) {
        let keys = std::mem::take(&mut self.input_state.hover_text_recascade);
        let ctx = crate::view::fiber_work::ApplyContext {
            viewport_style: &self.style,
            viewport_width: self.logical_width,
            viewport_height: self.logical_height,
        };
        for key in keys {
            if self.scene.node_arena.get(key).is_some() {
                crate::view::fiber_work::recascade_text_subtree(
                    &mut self.scene.node_arena,
                    ctx,
                    key,
                );
            }
        }
    }

    /// Brings the font sizes in `vw` and `vh` up to the size of the viewport.
    pub(super) fn sync_viewport_font_sizes(&mut self) {
        let size = self.logical_size();
        if std::mem::replace(&mut self.scene.font_viewport_size, size) == size {
            return;
        }
        crate::view::fiber_work::recascade_viewport_font_sizes(
            &mut self.scene.node_arena,
            crate::view::fiber_work::ApplyContext {
                viewport_style: &self.style,
                viewport_width: self.logical_width,
                viewport_height: self.logical_height,
            },
        );
    }

    pub(super) fn save_scroll_states(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        map: &mut FxHashMap<u64, (f32, f32)>,
    ) {
        fn walk(
            node: &dyn crate::view::base_component::ElementTrait,
            arena: &crate::view::node_arena::NodeArena,
            map: &mut FxHashMap<u64, (f32, f32)>,
        ) {
            let offset = node.get_scroll_offset();
            if offset != (0.0, 0.0) {
                map.insert(node.stable_id(), offset);
            }
            for child_key in node.children() {
                if let Some(child_node) = arena.get(*child_key) {
                    walk(child_node.element.as_ref(), arena, map);
                }
            }
        }
        for &root_key in root_keys {
            if let Some(root_node) = arena.get(root_key) {
                walk(root_node.element.as_ref(), arena, map);
            }
        }
    }

    pub(super) fn restore_scroll_states(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        map: &FxHashMap<u64, (f32, f32)>,
    ) {
        fn walk(
            arena: &crate::view::node_arena::NodeArena,
            key: crate::view::node_arena::NodeKey,
            map: &FxHashMap<u64, (f32, f32)>,
        ) {
            let Some(node) = arena.get(key) else {
                return;
            };
            let stable_id = node.element.stable_id();
            let child_keys = node.children.clone();
            drop(node);

            if let Some(offset) = map.get(&stable_id) {
                let _ = arena.mutate_element_ref_with_invalidation(key, |element, cx| {
                    let before = element.get_scroll_offset();
                    element.restore_scroll_offset(*offset);
                    if before != *offset {
                        cx.invalidate(crate::view::base_component::DirtyPassMask::RUNTIME);
                    }
                });
            }
            for child_key in child_keys {
                walk(arena, child_key, map);
            }
        }
        for &root_key in root_keys {
            walk(arena, root_key, map);
        }
    }

    // Phase B (軌 1 #1-#6 unlocked): scene-side `save_element_snapshots`
    // / `restore_element_snapshots` removed. Incremental commit no
    // longer rebuilds Element instances on every render, so the
    // host-state save/restore hack has nothing to compensate for on
    // the happy path. The remaining full-rebuild fallbacks
    // (Fragment-at-root, multi-descriptor Replace, Text cascade
    // boundary, em/rem font_size) accept the documented state loss.

    /// Placement-safe property IDs: changes to these never require a tree rebuild
    /// or a measure pass — they only affect placement (place pass) or paint.
    const PLACEMENT_SAFE_PROPERTIES: [PropertyId; 4] = [
        PropertyId::Transform,
        PropertyId::TransformOrigin,
        PropertyId::Position,
        PropertyId::Opacity,
    ];

    /// The new style when the only difference between old and new props is
    /// a change to placement-safe properties (transform, transform-origin,
    /// position, opacity) inside the `style` prop. A style that drops one of
    /// them is not such a change: the element keeps what it is not given.
    pub(super) fn placement_only_style<'a>(
        old_props: &[(&'static str, PropValue)],
        changed: &'a [(&'static str, PropValue)],
        removed: &[&'static str],
    ) -> Option<&'a Rc<Style>> {
        if !removed.is_empty() || changed.len() != 1 || changed[0].0 != "style" {
            return None;
        }
        // Text/TextArea hosts ship `TextStylePropSchema`-typed style
        // values. Placement-only optimization only applies to Element
        // hosts; another schema is "not placement-only".
        let element_style = crate::view::tags::lowered_host_style::<ElementStylePropSchema>;
        let unstyled = Style::new();
        let old_style: &Style = match old_props.iter().find(|(key, _)| *key == "style") {
            Some((_, value)) => element_style(value)?,
            None => &unstyled,
        };
        let new_style = element_style(&changed[0].1)?;
        if !old_style.eq_without_properties(new_style, &Self::PLACEMENT_SAFE_PROPERTIES) {
            return None;
        }
        let mut changed = false;
        for id in Self::PLACEMENT_SAFE_PROPERTIES {
            let (old, new) = (old_style.get(id), new_style.get(id));
            if old.is_some() && new.is_none() {
                return None;
            }
            changed |= old != new;
        }
        // At least one placement-safe property must have actually changed.
        changed.then_some(new_style)
    }

    pub(super) fn apply_placement_style_by_node_key(
        arena: &crate::view::node_arena::NodeArena,
        target_key: crate::view::node_arena::NodeKey,
        style: &Rc<Style>,
    ) -> bool {
        use crate::view::node_arena::NodeChange;
        // The element reports whether it only moved or faded. Then the next
        // place decides what that moved, and until then nothing a recording
        // reads changed. Marking it dirty below notes the change.
        let Some(change) = arena
            .with_element_taken_ref_classified(target_key, |element, _| {
                let change = element
                    .as_any_mut()
                    .downcast_mut::<crate::view::base_component::Element>()
                    .map(|element| element.apply_placement_style(style));
                (change, change.is_none().then_some(NodeChange::Mutation))
            })
            .flatten()
        else {
            return false;
        };
        let flags = crate::view::base_component::DirtyPassMask::RUNTIME;
        match change {
            NodeChange::Move => arena.mark_moved_dirty(target_key, flags),
            _ => arena.mark_dirty(target_key, flags),
        }
        arena.repair_cached_subtree_dirty_ancestors(target_key);
        true
    }

    fn root_set(root: &RsxNode) -> Vec<&RsxNode> {
        match root {
            RsxNode::Fragment(fragment) => fragment.children.iter().collect(),
            other => vec![other],
        }
    }

    #[cfg(test)]
    pub(super) fn arena_key_for_rsx_path(
        arena: &crate::view::node_arena::NodeArena,
        root_keys: &[crate::view::node_arena::NodeKey],
        root: &RsxNode,
        path: &[usize],
    ) -> Option<crate::view::node_arena::NodeKey> {
        let roots = Self::root_set(root);
        if roots.len() != root_keys.len() {
            return None;
        }

        let (root_index, per_root, per_root_path) = match root {
            RsxNode::Fragment(_) => {
                let (&root_index, rest) = path.split_first()?;
                (root_index, *roots.get(root_index)?, rest)
            }
            _ => (0, roots[0], path),
        };

        let arena_path = match crate::view::fiber_work::rsx_to_arena_path(per_root, per_root_path) {
            crate::view::fiber_work::ArenaPathResolution::Arena(path) => path,
            crate::view::fiber_work::ArenaPathResolution::Invalid => return None,
        };
        crate::view::renderer_adapter::resolve_path(arena, root_keys[root_index], &arena_path)
    }

    /// Consume the same root-relative patches as the incremental translator.
    /// All patches are validated before any mutation; reorder/structural work
    /// stays on the general path so old/new root indices cannot be confused.
    pub(super) fn try_apply_placement_updates(
        &mut self,
        root: &RsxNode,
        patches: &[crate::ui::RootedPatch],
    ) -> Result<bool, String> {
        let _profile = crate::ui::work_profile::scope(crate::ui::work_profile::Phase::Placement);
        let Some(previous_root) = self.scene.last_rsx_root.as_ref() else {
            return Ok(false);
        };
        if !patches
            .iter()
            .all(|p| matches!(p.patch, Patch::UpdateElementProps { .. }))
        {
            return Ok(false);
        }
        let old_roots = Self::root_set(previous_root);
        let new_roots = Self::root_set(root);
        let runs = crate::view::fiber_work::RootRuns::new(&old_roots);
        if runs.len() != self.scene.ui_root_keys.len() || new_roots.len() != old_roots.len() {
            return Ok(false);
        }
        // Patches are already root-relative. Reuse the flattened child
        // offsets across the batch. Only props changed, so both trees have
        // the same shape.
        let mut paths = FxHashMap::<usize, crate::view::fiber_work::ArenaPathIndex<'_>>::default();
        // Most batches fail on their first patch, so nothing is reserved.
        let mut updates = Vec::new();
        for rooted in patches {
            let Patch::UpdateElementProps {
                path,
                changed,
                removed,
            } = &rooted.patch
            else {
                unreachable!("validated patch kind");
            };
            let Some(old_root) = old_roots.get(rooted.root_index) else {
                return Ok(false);
            };
            let old_node = Self::rsx_node_by_index_path(old_root, path)
                .ok_or_else(|| "invalid old RSX node path".to_string())?;
            let RsxNode::Element(old_element) = old_node else {
                return Ok(false);
            };
            let Some(style) = Self::placement_only_style(&old_element.props, changed, removed)
            else {
                return Ok(false);
            };
            let Some(arena_root) = runs.at(rooted.root_index, path) else {
                return Ok(false);
            };
            let Some(arena_path) = paths
                .entry(arena_root.index)
                .or_insert_with(|| crate::view::fiber_work::ArenaPathIndex::new(arena_root.node))
                .translate(&path[arena_root.depth..])
            else {
                return Ok(false);
            };
            let Some(target_key) = crate::view::renderer_adapter::resolve_path(
                &self.scene.node_arena,
                self.scene.ui_root_keys[arena_root.index],
                arena_path,
            ) else {
                return Ok(false);
            };
            updates.push((target_key, style));
        }
        for (target_key, style) in &updates {
            if !Self::apply_placement_style_by_node_key(&self.scene.node_arena, *target_key, style)
            {
                return Ok(false);
            }
        }
        self.scene.last_rsx_root = Some(root.clone());
        Ok(true)
    }

    pub(super) fn rsx_node_by_index_path<'a>(
        node: &'a RsxNode,
        path: &[usize],
    ) -> Option<&'a RsxNode> {
        if path.is_empty() {
            return Some(node);
        }
        let children = node.children()?;
        let child = children.get(path[0])?;
        Self::rsx_node_by_index_path(child, &path[1..])
    }

    /// Invalidate diagnostic snapshots after layout without reading every box.
    pub(super) fn invalidate_frame_box_models(&mut self) {
        self.compositor.frame_box_models.take();
        let roots = &self.scene.ui_root_keys;
        let cache = self.compositor.frame_box_model_cache.get_mut();
        cache.retain(|key, _| roots.contains(key));
        let flags = crate::view::base_component::DirtyPassMask::BOX_MODEL
            .union(crate::view::base_component::DirtyPassMask::HIT_TEST);
        for &root in roots {
            if self.scene.node_arena.subtree_dirty_intersects(root, flags) {
                cache.remove(&root);
                // These flags describe geometry already consumed by layout /
                // hit testing. Keeping them would defeat clean-frame admission.
                clear_subtree_dirty_flags_with_arena_dirty(&mut self.scene.node_arena, root, flags);
            }
        }
    }

    pub(super) fn collect_frame_box_models(&self) -> Vec<BoxModelSnapshot> {
        let _profile = crate::view::base_component::layout_profile_scope(
            crate::view::base_component::LayoutPlaceTiming::BoxModels,
        );
        let mut snapshots = Vec::new();
        let mut cache = self.compositor.frame_box_model_cache.borrow_mut();
        #[cfg(test)]
        let mut stats = BoxModelRefreshStats::default();
        for &root in &self.scene.ui_root_keys {
            if let Some(cached) = cache.get(&root) {
                #[cfg(test)]
                {
                    stats.reused_roots += 1;
                    stats.reused_snapshots += cached.len();
                }
                crate::ui::work_profile::count(|p| p.box_model_reused_snapshots += cached.len());
                snapshots.extend_from_slice(cached);
            } else {
                let collected = collect_box_models(root, &self.scene.node_arena);
                #[cfg(test)]
                {
                    stats.collected_roots += 1;
                    stats.collected_snapshots += collected.len();
                }
                snapshots.extend_from_slice(&collected);
                cache.insert(root, collected);
            }
        }
        #[cfg(test)]
        self.compositor.box_model_refresh_stats.set(stats);
        snapshots
    }

    #[cfg(test)]
    pub(super) fn refresh_frame_box_models(&mut self) {
        self.invalidate_frame_box_models();
        let _ = self.frame_box_models();
    }
}

pub(crate) fn collect_box_models(
    root_key: crate::view::node_arena::NodeKey,
    arena: &crate::view::node_arena::NodeArena,
) -> Vec<BoxModelSnapshot> {
    fn walk(
        key: crate::view::node_arena::NodeKey,
        node: &dyn ElementTrait,
        arena: &crate::view::node_arena::NodeArena,
        out: &mut Vec<BoxModelSnapshot>,
    ) {
        crate::ui::work_profile::count(|p| p.box_model_reads += 1);
        out.push(arena.box_model_in_viewport(key, node.box_model_snapshot()));
        for &child_key in node.children() {
            if let Some(child_node) = arena.get(child_key) {
                walk(child_key, child_node.element.as_ref(), arena, out);
            }
        }
    }

    let mut out = Vec::new();
    if let Some(root_node) = arena.get(root_key) {
        walk(root_key, root_node.element.as_ref(), arena, &mut out);
    }
    out
}

/// Recursive walker kept as a reference / correctness oracle. The hot
/// layout paths now read [`NodeArena::cached_subtree_dirty`] instead,
/// which is refreshed once per pass by
/// [`NodeArena::refresh_subtree_dirty_cache`]. Kept `pub(crate)` + allow
/// dead for any future slow-path callers and for parity with existing
/// tests.
#[allow(dead_code)]
pub(crate) fn subtree_dirty_flags(
    root: &dyn ElementTrait,
    arena: &crate::view::node_arena::NodeArena,
) -> DirtyFlags {
    let mut flags = root.local_dirty_flags();
    for child_key in root.children() {
        if let Some(child_node) = arena.get(*child_key) {
            flags = flags.union(subtree_dirty_flags(child_node.element.as_ref(), arena));
        }
    }
    flags
}

fn clear_subtree_dirty_flags_by_key(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    flags: DirtyFlags,
) -> bool {
    let _profile = crate::view::base_component::layout_profile_scope(
        crate::view::base_component::LayoutPlaceTiming::DirtyClear,
    );
    if arena
        .get(root_key)
        .is_some_and(|node| node.native_dirty_clear_subtree.get())
    {
        // A preceding custom hook may have mutated this native branch. Only
        // refresh where we might skip: repeatedly refreshing untracked custom
        // subtrees at every depth would turn their fallback into O(N²).
        arena.refresh_subtree_dirty_cache(root_key);
        if arena.clear_native_dirty_subtree(root_key, flags) {
            return true;
        }
    }
    let children = arena.children_of(root_key);
    if !arena.clear_element_dirty_flags(root_key, flags) {
        return false;
    }

    for child_key in children {
        clear_subtree_dirty_flags_by_key(arena, child_key, flags);
    }
    true
}

#[allow(dead_code)]
pub(crate) fn clear_subtree_dirty_flags_with_arena_dirty(
    arena: &mut crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    flags: DirtyFlags,
) -> bool {
    arena.refresh_subtree_dirty_cache(root_key);
    if !arena.clear_native_dirty_subtree(root_key, flags) {
        if !clear_subtree_dirty_flags_by_key(arena, root_key, flags) {
            return false;
        }
        // Custom clear hooks can invalidate other owners; refresh before using
        // the existing branch-pruned arena clear, rather than trusting old flags.
        arena.refresh_subtree_dirty_cache(root_key);
        arena.clear_cached_arena_dirty_subtree(root_key, flags);
    }
    // Once for all that was cleared: a scan of its siblings for every node
    // would be quadratic in a long list.
    if let Some(parent) = arena.parent_of(root_key) {
        arena.repair_cached_subtree_dirty_ancestors(parent);
    }
    true
}

fn update_hover_state(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
    target_key: Option<crate::view::node_arena::NodeKey>,
    target_path: &[crate::view::node_arena::NodeKey],
    recascade: &mut Vec<crate::view::node_arena::NodeKey>,
) -> bool {
    let path_valid = target_key.is_none() || !target_path.is_empty();
    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        target_key: Option<crate::view::node_arena::NodeKey>,
        root_key: crate::view::node_arena::NodeKey,
        target_path: &[crate::view::node_arena::NodeKey],
        path_valid: bool,
        recascade: &mut Vec<crate::view::node_arena::NodeKey>,
    ) -> (bool, bool, bool) {
        crate::ui::work_profile::count(|p| p.hover_observations += 1);
        let Some(node) = arena.get(key) else {
            return (false, false, false);
        };
        let observed = node.hover_observation.get().filter(|(revision, _)| {
            path_valid && arena.subtree_mutation_revision(key) == Some(*revision)
        });
        let desired = target_key.filter(|_| target_path.contains(&key));
        if observed.is_some_and(|(_, previous)| previous == desired) {
            return (desired.is_some(), false, true);
        }
        let watch = node.child_watch.as_ref().map(|watch| &watch.hover);
        let is_partial = observed.is_some();
        // A certified subtree already has correct off-path state. Reuse the
        // existing ancestor-path helper to visit only old/new hover branches.
        let children = if let Some((_, previous)) = observed {
            let previous_path = hover_path_for_target(arena, &[root_key], previous);
            let mut branches = Vec::with_capacity(2);
            for path in [&previous_path[..], target_path] {
                if let Some(child) = path
                    .iter()
                    .position(|&k| k == key)
                    .and_then(|index| path.get(index + 1))
                    .copied()
                    && !branches.contains(&child)
                {
                    branches.push(child);
                }
            }
            branches
        } else if let Some(mut children) =
            watch.and_then(|watch| watch.begin()).filter(|_| path_valid)
        {
            // Every other child is off the path and correct, as is the whole
            // list but for the branch the target is on now.
            let next = target_path
                .iter()
                .position(|&k| k == key)
                .and_then(|index| target_path.get(index + 1));
            if let Some(&next) = next
                && !children.contains(&next)
            {
                children.push(next);
            }
            children
        } else {
            node.element.children().to_vec()
        };
        // Unknown implementations can have live state or setter side effects;
        // they never certify a skippable subtree.
        let mut tracked = observed.is_some()
            || ((node
                .element
                .as_any()
                .is::<crate::view::base_component::Element>()
                || node
                    .element
                    .as_any()
                    .is::<crate::view::base_component::Text>())
                && node.element.children() == node.children());
        let is_long_list = node.child_watch.is_some();
        drop(node);
        let mut contains_target = target_key == Some(key);
        let mut changed = false;
        for child in children.into_iter().rev() {
            let (contains, child_changed, child_tracked) = walk(
                arena,
                child,
                target_key,
                root_key,
                target_path,
                path_valid,
                recascade,
            );
            let is_linked = arena.parent_of(child) == Some(key);
            tracked &= child_tracked && is_linked;
            contains_target |= contains;
            changed |= child_changed;
            // What changes in it from now on is noted by the arena.
            if is_long_list
                && let Some(node) = arena.get(key)
                && let Some(watch) = &node.child_watch
                && (contains
                    || !is_linked
                    || arena
                        .get(child)
                        .is_none_or(|child| child.hover_observation.get().is_none()))
            {
                watch.hover.note(child);
            }
        }
        if is_long_list
            && !is_partial
            && let Some(node) = arena.get(key)
            && let Some(watch) = &node.child_watch
        {
            watch.hover.finish();
        }
        let hovered = contains_target && arena.in_active_scope(key);
        let needs_update = arena
            .get(key)
            .is_some_and(|node| node.element.hover_update_needed(hovered));
        if needs_update {
            changed |= arena
                .mutate_element_ref_with_invalidation(key, |element, cx| {
                    let changed = element.set_hovered(hovered);
                    if changed {
                        cx.invalidate(element.local_dirty_flags());
                        if element
                            .as_any()
                            .downcast_ref::<crate::view::base_component::Element>()
                            .is_some_and(|element| element.hover_cascades_to_descendants())
                        {
                            recascade.push(key);
                        }
                    }
                    changed
                })
                .unwrap_or(false);
        }
        if let Some(node) = arena.get(key) {
            node.hover_observation.set(if tracked {
                arena
                    .subtree_mutation_revision(key)
                    .map(|revision| (revision, target_key.filter(|_| contains_target)))
            } else {
                None
            });
        }
        (contains_target, changed, tracked)
    }

    walk(
        arena,
        root_key,
        target_key,
        root_key,
        target_path,
        path_valid,
        recascade,
    )
    .1
}

/// Build a root-to-target path using `arena.parent_of`. Returns empty when
/// `target_key` is not reachable from any provided root.
pub(crate) fn hover_path_for_target(
    arena: &crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
    target_key: Option<crate::view::node_arena::NodeKey>,
) -> Vec<crate::view::node_arena::NodeKey> {
    let Some(target_key) = target_key else {
        return Vec::new();
    };
    if !arena.contains_key(target_key) {
        return Vec::new();
    }

    // Walk up from target, collecting keys.
    let mut up = Vec::new();
    let mut cur = Some(target_key);
    while let Some(k) = cur {
        if up.len() >= arena.len() {
            return Vec::new();
        }
        up.push(k);
        cur = arena.parent_of(k);
    }
    // Verify the uppermost ancestor is one of the roots.
    let root_reached = up.last().copied();
    if let Some(last) = root_reached {
        if root_keys.iter().any(|&r| r == last) {
            up.reverse();
            return up;
        }
    }
    Vec::new()
}

fn dispatch_pointer_enter_to_key(
    arena: &crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    related: Option<crate::view::node_arena::NodeKey>,
    pointer: crate::ui::PointerEventData,
) -> bool {
    arena
        .mutate_element_ref_with_invalidation(key, |element, cx| {
            let snapshot = element.box_model_snapshot();
            let (local_x, local_y) = local_point_for_node(
                cx.arena(),
                key,
                element.as_ref(),
                &snapshot,
                pointer.viewport_x,
                pointer.viewport_y,
            );
            let mut pointer = pointer;
            pointer.local_x = local_x;
            pointer.local_y = local_y;
            let target = crate::ui::EventTarget::snapshot(
                key,
                event_bounds(cx.arena(), key, &snapshot),
                crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
            );
            let mut meta = crate::ui::EventMeta::with_target(target);
            meta.set_related_target(related.map(crate::ui::EventTarget::bare));
            meta.set_bubbles(false);
            meta.set_source(crate::ui::EventSource::Synthetic);
            let mut event = PointerEnterEvent { meta, pointer };
            element.dispatch_pointer_enter(&mut event, cx.arena(), key);
            cx.invalidate(element.local_dirty_flags());
            true
        })
        .unwrap_or(false)
}

fn dispatch_pointer_leave_to_key(
    arena: &crate::view::node_arena::NodeArena,
    key: crate::view::node_arena::NodeKey,
    related: Option<crate::view::node_arena::NodeKey>,
    pointer: crate::ui::PointerEventData,
) -> bool {
    arena
        .mutate_element_ref_with_invalidation(key, |element, cx| {
            let snapshot = element.box_model_snapshot();
            let (local_x, local_y) = local_point_for_node(
                cx.arena(),
                key,
                element.as_ref(),
                &snapshot,
                pointer.viewport_x,
                pointer.viewport_y,
            );
            let mut pointer = pointer;
            pointer.local_x = local_x;
            pointer.local_y = local_y;
            let target = crate::ui::EventTarget::snapshot(
                key,
                event_bounds(cx.arena(), key, &snapshot),
                crate::ui::Rect::new(0.0, 0.0, snapshot.width, snapshot.height),
            );
            let mut meta = crate::ui::EventMeta::with_target(target);
            meta.set_related_target(related.map(crate::ui::EventTarget::bare));
            meta.set_bubbles(false);
            meta.set_source(crate::ui::EventSource::Synthetic);
            let mut event = PointerLeaveEvent { meta, pointer };
            element.dispatch_pointer_leave(&mut event, cx.arena(), key);
            cx.invalidate(element.local_dirty_flags());
            true
        })
        .unwrap_or(false)
}

pub(crate) fn dispatch_hover_transition(
    arena: &crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
    previous_target: Option<crate::view::node_arena::NodeKey>,
    next_target: Option<crate::view::node_arena::NodeKey>,
    pointer: crate::ui::PointerEventData,
) -> bool {
    if previous_target == next_target {
        return false;
    }

    let previous_path = hover_path_for_target(arena, root_keys, previous_target);
    let next_path = hover_path_for_target(arena, root_keys, next_target);

    let mut common_prefix_len = 0;
    while common_prefix_len < previous_path.len()
        && common_prefix_len < next_path.len()
        && previous_path[common_prefix_len] == next_path[common_prefix_len]
    {
        common_prefix_len += 1;
    }

    let mut dispatched = false;

    for &k in previous_path[common_prefix_len..].iter().rev() {
        if arena.in_active_scope(k) && dispatch_pointer_leave_to_key(arena, k, next_target, pointer) {
            dispatched = true;
        }
    }

    for &k in &next_path[common_prefix_len..] {
        if arena.in_active_scope(k) && dispatch_pointer_enter_to_key(arena, k, previous_target, pointer) {
            dispatched = true;
        }
    }

    dispatched
}

pub(crate) fn cancel_pointer_interactions(
    arena: &crate::view::node_arena::NodeArena,
    root_key: crate::view::node_arena::NodeKey,
) -> bool {
    fn walk(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
    ) -> bool {
        arena
            .mutate_element_ref_with_invalidation(key, |element, cx| {
                let mut changed = element.cancel_pointer_interaction();
                let children: Vec<_> = element.children().to_vec();
                for child_key in children.into_iter().rev() {
                    changed |= walk(cx.arena(), child_key);
                }
                if changed {
                    cx.invalidate(element.local_dirty_flags());
                }
                changed
            })
            .unwrap_or(false)
    }

    walk(arena, root_key)
}

#[cfg(test)]
mod hover_tests;
