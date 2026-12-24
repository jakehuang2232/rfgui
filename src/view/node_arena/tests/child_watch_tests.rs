//! Walks that look only at the unsettled children of a long list, against
//! walks of all of them.

use super::*;
use crate::style::{ClipMode, Length, ParsedValue, Position, PropertyId, ScrollDirection, Style};
use crate::ui::profile_ui_work;
use crate::view::base_component::DirtyPassMask;
use crate::view::paint::tests::scene_tests::Random;
use crate::view::test_support::{commit_child, commit_element, measure_and_place, new_test_arena};
use crate::view::viewport::Viewport;
use crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty;

const ROWS: usize = 200;

/// A popup, which renders at the root viewport.
fn popup() -> Box<dyn ElementTrait> {
    let mut popup = clean_element();
    let position = Position::absolute().clip(ClipMode::Viewport);
    let mut style = Style::new();
    style.insert(PropertyId::Position, ParsedValue::position(position));
    popup.apply_style(style);
    Box::new(popup)
}

/// A scroller whose scrollbar shows for a while.
fn just_scrolled() -> Box<dyn ElementTrait> {
    let mut scroller = Element::new(0.0, 0.0, 10.0, 10.0);
    let mut style = Style::new();
    let direction = ParsedValue::ScrollDirection(ScrollDirection::Vertical);
    style.insert(PropertyId::ScrollDirection, direction);
    for size in [PropertyId::Width, PropertyId::Height] {
        style.insert(size, ParsedValue::Length(Length::px(10.0)));
    }
    scroller.apply_style(style);
    let mut arena = new_test_arena();
    let key = commit_element(&mut arena, Box::new(scroller));
    commit_child(
        &mut arena,
        key,
        Box::new(Element::new(0.0, 0.0, 10.0, 90.0)),
    );
    let measure = LayoutConstraints {
        max_width: 10.0,
        max_height: 10.0,
        viewport_width: 10.0,
        viewport_height: 10.0,
        percent_base_width: Some(10.0),
        percent_base_height: Some(10.0),
    };
    let place = LayoutPlacement {
        parent_x: 0.0,
        parent_y: 0.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: 10.0,
        available_height: 10.0,
        viewport_width: 10.0,
        viewport_height: 10.0,
        percent_base_width: Some(10.0),
        percent_base_height: Some(10.0),
    };
    measure_and_place(&mut arena, key, measure, place);
    let mut node = arena.get_mut(key).unwrap();
    assert!(node.element.scroll_by(0.0, 5.0));
    node.element.clear_local_dirty_flags(DirtyFlags::ALL);
    std::mem::replace(&mut *node.element, Box::new(clean_element()))
}

struct Lists {
    arena: NodeArena,
    root: NodeKey,
    list: NodeKey,
    next_id: u64,
    hovered: Option<NodeKey>,
}

impl Lists {
    /// A list of rows of two, in a root that has another child.
    fn new() -> Self {
        let mut arena = NodeArena::new();
        let [root, list, other] =
            [0; 3].map(|_| arena.insert(Node::new(Box::new(clean_element()))));
        link_child(&mut arena, root, list);
        link_child(&mut arena, root, other);
        arena.set_roots(vec![root]);
        let mut lists = Self {
            arena,
            root,
            list,
            next_id: 0xc4_0000,
            hovered: None,
        };
        for _ in 0..ROWS {
            lists.push_row();
        }
        lists
    }

    fn push_row(&mut self) {
        let row = self.arena.insert(Node::new(Box::new(clean_element())));
        for _ in 0..2 {
            let cell = self.arena.insert(Node::new(Box::new(clean_element())));
            link_child(&mut self.arena, row, cell);
        }
        link_child(&mut self.arena, self.list, row);
    }

    fn replace_host(&mut self, key: NodeKey, host: Box<dyn ElementTrait>) {
        let children = self.arena.children_of(key);
        *self.arena.get_mut(key).unwrap().element = host;
        self.arena.set_children(key, children);
    }

    fn all(&self) -> Vec<NodeKey> {
        let mut keys = vec![self.root];
        let mut index = 0;
        while let Some(&key) = keys.get(index) {
            keys.extend(self.arena.children_of(key));
            index += 1;
        }
        keys.retain(|&key| self.arena.contains_key(key));
        keys
    }

    fn change(&mut self, random: &mut Random) {
        let keys = self.all();
        let key = keys[random.below(keys.len())];
        let children = self.arena.children_of(self.list);
        let child = children[random.below(children.len())];
        let flags = [
            DirtyFlags::PAINT,
            DirtyFlags::LAYOUT,
            DirtyFlags::PLACE,
            DirtyFlags::ALL,
        ][random.below(4)];
        let arena = &mut self.arena;
        match random.below(20) {
            0 => arena.mark_dirty(key, flags),
            1 => arena.mark_moved_dirty(key, flags),
            2 => arena.clear_arena_dirty(key, flags),
            3 => {
                arena.clear_element_dirty_flags(key, flags);
            }
            4 => {
                clear_subtree_dirty_flags_with_arena_dirty(arena, key, flags);
            }
            5 => {
                arena.refresh_subtree_dirty_cache(key);
            }
            6 => {
                if let Some(mut node) = arena.get_mut(key)
                    && let Some(element) = node.element.as_any_mut().downcast_mut::<Element>()
                {
                    if random.one_in(2) {
                        element.set_opacity(random.below(9) as f32 * 0.1);
                    } else {
                        element.set_layout_transition_x(random.below(3) as f32);
                    }
                }
            }
            // Its dirty bits come without a mutation.
            7 => arena.mutate_element_classified(key, |element| {
                if let Some(element) = element.as_any_mut().downcast_mut::<Element>() {
                    element.set_opacity(random.below(9) as f32 * 0.1);
                }
                Some(NodeChange::Translation)
            }),
            8 => {
                arena.refresh_subtree_dirty_cache(self.root);
                arena.clear_cached_arena_dirty_subtree(key, flags);
            }
            9 => {
                let mut order = children;
                let to = random.below(order.len());
                let from = order.iter().position(|&key| key == child).unwrap();
                order.swap(from, to);
                arena.set_children(self.list, order);
            }
            10 => {
                arena.remove_subtree(child);
            }
            11 => self.push_row(),
            // Broken links, which later get repaired.
            12 => arena.set_parent(child, None),
            13 => {
                for child in children {
                    if arena.parent_of(child) != Some(self.list) {
                        arena.set_parent(child, Some(self.list));
                    }
                }
            }
            // The owner still names it.
            14 if random.one_in(4) => {
                arena.remove(child);
            }
            // These hosts do not know of children.
            15 if random.one_in(3) && !arena.has_children(key) => {
                self.next_id += 1;
                let host = RecordingElement::new(self.next_id, "deferred").deferred();
                self.replace_host(key, Box::new(host));
            }
            16 if random.one_in(3) && !arena.has_children(key) => {
                self.next_id += 1;
                self.replace_host(key, Box::new(TestElement::new(self.next_id, flags)));
            }
            17 if random.one_in(3) => self.replace_host(child, popup()),
            18 if random.one_in(3) => self.replace_host(child, just_scrolled()),
            _ if key != self.root && key != self.list => {
                self.replace_host(key, Box::new(clean_element()));
            }
            _ => {}
        }
    }

    /// Neither walk may have to look at a child that nobody noted.
    fn assert_others_are_settled(&self, label: &str) {
        let arena = &self.arena;
        let Some(node) = arena.slots.get(self.list) else {
            return;
        };
        let Some(watch) = &node.child_watch else {
            return;
        };
        if let Some(unsettled) = watch.dirt.unsettled() {
            for &child in &node.children {
                let is_settled = arena
                    .slots
                    .get(child)
                    .is_some_and(|child| arena.is_settled(self.list, child));
                assert!(is_settled || unsettled.contains(&child), "{label}");
            }
        }
        if let Some(unsettled) = watch.hover.unsettled() {
            for &child in &node.children {
                let is_settled = arena.slots.get(child).is_some_and(|node| {
                    let revision = arena.subtree_mutation_revision(child).unwrap();
                    node.parent == Some(self.list)
                        && node.hover_observation.get() == Some((revision, None))
                });
                assert!(is_settled || unsettled.contains(&child), "{label}");
            }
        }
    }

    fn assert_dirt(&self, label: &str) {
        fn observed(
            arena: &NodeArena,
            key: NodeKey,
            deferred: &mut Vec<NodeKey>,
        ) -> (DirtyFlags, PlacementEligibilityMetadata) {
            let Some(node) = arena.get(key) else {
                return (DirtyFlags::NONE, PlacementEligibilityMetadata::unknown());
            };
            if node.element.is_deferred_to_root_viewport_render() {
                deferred.push(key);
            }
            let mut flags = node
                .element
                .local_dirty_flags()
                .union(arena.arena_local_dirty(key));
            let mut metadata = node.element.placement_eligibility_metadata();
            for &child in node.children() {
                let below = observed(arena, child, deferred);
                flags = flags.union(below.0);
                metadata = metadata.union(below.1);
            }
            (flags, metadata)
        }
        let arena = &self.arena;
        let mut deferred = Vec::new();
        let (flags, metadata) = observed(arena, self.root, &mut deferred);
        assert_eq!(
            arena.refresh_subtree_dirty_cache(self.root),
            flags,
            "{label}"
        );
        assert_eq!(
            arena.cached_placement_eligibility_metadata(self.root),
            metadata,
            "{label}"
        );
        let found = arena.collect_viewport_clip_nodes();
        let found = found.iter().map(|node| node.key).collect::<Vec<_>>();
        assert_eq!(found, deferred, "{label}");

        let children = arena.children_of(self.list);
        let to_animate = children.iter().copied();
        let to_animate = to_animate.filter(|&child| !arena.subtree_animation_idle(child));
        assert_eq!(
            arena.children_to_animate(self.list),
            to_animate.collect::<Vec<_>>(),
            "{label}"
        );
        for mask in [DirtyPassMask::LAYOUT, DirtyPassMask::PAINT] {
            let dirty = children.iter();
            let dirty = dirty.filter(|&&child| arena.subtree_dirty_intersects(child, mask));
            let dirty = dirty.count();
            assert_eq!(arena.count_dirty(&children, mask), dirty, "{label}");
            assert_eq!(arena.any_dirty(&children, mask), dirty > 0, "{label}");
        }
    }

    fn path(&self, key: NodeKey) -> Vec<NodeKey> {
        std::iter::successors(Some(key), |&key| self.arena.parent_of(key)).collect()
    }

    fn hover(&mut self, target: Option<NodeKey>, label: &str) {
        let roots = [self.root];
        Viewport::apply_hover_target(&self.arena, &roots, target, &mut Vec::new());
        self.hovered = target;
        let path = target.map_or_else(Vec::new, |key| self.path(key));
        for key in self.all() {
            let node = self.arena.get(key).unwrap();
            if node.element.as_any().is::<Element>() {
                let is_hovered = path.contains(&key);
                assert!(!node.element.hover_update_needed(is_hovered), "{label}");
            }
        }
    }
}

#[test]
fn walks_of_a_long_list_miss_nothing() {
    for seed in 0..60 {
        let mut random = Random(seed);
        let mut lists = Lists::new();
        for step in 0..60 {
            let label = format!("seed {seed}, step {step}");
            for _ in 0..random.below(4) {
                lists.change(&mut random);
                lists.assert_others_are_settled(&label);
            }
            if random.one_in(2) {
                lists.assert_dirt(&label);
                lists.assert_others_are_settled(&label);
            }
            if random.one_in(2) {
                let keys = lists.all();
                let target = match random.below(3) {
                    0 => lists.hovered,
                    1 => Some(keys[random.below(keys.len())]),
                    _ => None,
                };
                // Not below a broken link.
                let target = target.filter(|&key| {
                    lists.arena.contains_key(key) && lists.path(key).last() == Some(&lists.root)
                });
                lists.hover(target, &label);
                lists.assert_others_are_settled(&label);
            }
            if random.one_in(4) {
                let flags = DirtyFlags::ALL;
                clear_subtree_dirty_flags_with_arena_dirty(&mut lists.arena, lists.root, flags);
                lists.assert_dirt(&label);
                lists.assert_others_are_settled(&label);
            }
        }
    }
}

#[test]
fn a_change_in_a_long_list_is_all_that_is_looked_at() {
    let mut lists = Lists::new();
    let arena = &mut lists.arena;
    let rows = arena.children_of(lists.list);
    arena.refresh_subtree_dirty_cache(lists.root);
    let roots = [lists.root];
    Viewport::apply_hover_target(arena, &roots, Some(rows[3]), &mut Vec::new());
    clear_subtree_dirty_flags_with_arena_dirty(arena, lists.root, DirtyFlags::ALL);
    arena.refresh_subtree_dirty_cache(lists.root);

    arena.mark_dirty(rows[7], DirtyFlags::PLACE);
    let (_, work) = profile_ui_work(|| {
        arena.refresh_subtree_dirty_cache(lists.root);
        Viewport::apply_hover_target(arena, &roots, Some(rows[9]), &mut Vec::new());
        clear_subtree_dirty_flags_with_arena_dirty(arena, lists.root, DirtyFlags::ALL);
    });
    let looks = work.dirty_observations + work.dirty_subtree_reuses;
    assert!(looks < 40, "{looks}");
    assert!(work.hover_observations < 20, "{}", work.hover_observations);
}
