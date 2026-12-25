//! Measuring an element again under constraints it does not read is skipped.
//! What it leaves must be what measuring it there gives.

use super::*;
use crate::view::base_component::BoxModelSnapshot;
use crate::view::layout::measure::measure_child_if_needed;

/// A host that keeps the constraints it was measured at.
struct SeenHost {
    seen: Vec<LayoutConstraints>,
}

impl Layoutable for SeenHost {
    fn measure(&mut self, constraints: LayoutConstraints, _arena: &mut NodeArena) {
        self.seen.push(constraints);
    }
    fn place(&mut self, _placement: LayoutPlacement, _arena: &mut NodeArena) {}
    fn measured_size(&self) -> (f32, f32) {
        (10.0, 10.0)
    }
    fn set_layout_width(&mut self, _width: f32) {}
    fn set_layout_height(&mut self, _height: f32) {}
}

impl EventTarget for SeenHost {}

impl ElementTrait for SeenHost {
    fn stable_id(&self) -> u64 {
        u64::MAX
    }
    fn box_model_snapshot(&self) -> BoxModelSnapshot {
        BoxModelSnapshot {
            node_id: u64::MAX,
            parent_id: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            border_radius: 0.0,
            should_render: false,
        }
    }
    fn local_dirty_flags(&self) -> DirtyFlags {
        DirtyFlags::NONE
    }
    fn clear_local_dirty_flags(&mut self, _flags: DirtyFlags) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// An element as RSX makes it: its last height is no base for percentages,
/// which would make it depend on what it was measured at before.
fn styled(entries: &[(PropertyId, ParsedValue)]) -> Element {
    let mut style = Style::new();
    for (property, value) in entries {
        style.insert(*property, value.clone());
    }
    let mut element = Element::new(0.0, 0.0, 0.0, 0.0);
    element.set_intrinsic_size_as_percent_base(false);
    element.apply_style(style);
    element
}

/// An element of this style over a box of relative size, a text that wraps
/// and a host.
fn commit(style: &[(PropertyId, ParsedValue)]) -> (NodeArena, NodeKey) {
    let mut arena = new_test_arena();
    let root = commit_element(&mut arena, Box::new(styled(style)));
    let half = ParsedValue::Length(Length::percent(50.0));
    let relative = styled(&[
        (PropertyId::Width, half.clone()),
        (PropertyId::Height, half),
    ]);
    commit_child(&mut arena, root, Box::new(relative));
    let text = Text::from_content("some words that wrap where it is narrow");
    commit_child(&mut arena, root, Box::new(text));
    commit_child(&mut arena, root, Box::new(SeenHost { seen: Vec::new() }));
    (arena, root)
}

fn measure(arena: &mut NodeArena, root: NodeKey, constraints: LayoutConstraints) {
    arena.refresh_subtree_dirty_cache(root);
    arena.measure_run.begin();
    measure_child_if_needed(arena, root, constraints);
    arena.measure_run.end();
    arena.clear_cached_arena_dirty_subtree(root, DirtyFlags::LAYOUT);
}

type Measured = (Vec<(f32, f32)>, Option<LayoutConstraints>);

/// The sizes of the element and its children, and what the host saw last.
fn measured(arena: &NodeArena, root: NodeKey) -> Measured {
    let mut keys = vec![root];
    keys.extend(arena.children_of(root));
    let sizes = (keys.iter())
        .map(|&key| arena.get(key).unwrap().element.measured_size())
        .collect();
    (sizes, seen(arena, keys[3]).last().copied())
}

fn seen(arena: &NodeArena, host: NodeKey) -> Vec<LayoutConstraints> {
    let node = arena.get(host).unwrap();
    let host = node.element.as_any().downcast_ref::<SeenHost>().unwrap();
    host.seen.clone()
}

const FIRST: LayoutConstraints = LayoutConstraints {
    max_width: 300.0,
    max_height: 200.0,
    viewport_width: 800.0,
    viewport_height: 600.0,
    percent_base_width: Some(300.0),
    percent_base_height: Some(200.0),
};

/// Constraints that differ from [`FIRST`] in one or all of their parts.
fn others() -> Vec<LayoutConstraints> {
    let mut others = vec![FIRST; 8];
    others[0].max_width = 120.0;
    others[1].max_height = 90.0;
    others[2].percent_base_width = Some(150.0);
    others[3].percent_base_width = None;
    others[4].percent_base_height = Some(80.0);
    others[5].percent_base_height = None;
    others[6].viewport_width = 500.0;
    others[7] = LayoutConstraints {
        max_width: 120.0,
        max_height: 90.0,
        viewport_width: 800.0,
        viewport_height: 600.0,
        percent_base_width: Some(120.0),
        percent_base_height: None,
    };
    others
}

#[test]
fn an_element_reused_at_other_constraints_is_as_if_measured_there() {
    let px = |value| ParsedValue::Length(Length::px(value));
    let percent = |value| ParsedValue::Length(Length::percent(value));
    let sizes = [ParsedValue::Auto, px(140.0), percent(40.0)];
    let relative = [
        None,
        Some(PropertyId::MinWidth),
        Some(PropertyId::MaxWidth),
        Some(PropertyId::MinHeight),
        Some(PropertyId::MaxHeight),
        Some(PropertyId::PaddingLeft),
        Some(PropertyId::PaddingRight),
        Some(PropertyId::PaddingTop),
        Some(PropertyId::PaddingBottom),
        Some(PropertyId::BorderLeftWidth),
        Some(PropertyId::BorderRightWidth),
        Some(PropertyId::BorderTopWidth),
        Some(PropertyId::BorderBottomWidth),
    ];
    let layouts: [Layout; 4] = [
        Layout::Inline,
        Layout::flex().row().into(),
        Layout::flex().column().into(),
        Layout::flow().row().wrap().into(),
    ];
    let mut reused = 0;
    for layout in layouts {
        for width in &sizes {
            for height in &sizes {
                for property in relative {
                    let mut style = vec![
                        (PropertyId::Layout, ParsedValue::Layout(layout)),
                        (PropertyId::Width, width.clone()),
                        (PropertyId::Height, height.clone()),
                    ];
                    style.extend(property.map(|property| (property, percent(10.0))));
                    for other in others() {
                        let (mut again, root) = commit(&style);
                        measure(&mut again, root, FIRST);
                        let (_, work) =
                            crate::ui::profile_ui_work(|| measure(&mut again, root, other));
                        if work.measure_calls > 0 {
                            continue;
                        }
                        reused += 1;
                        let (mut fresh, fresh_root) = commit(&style);
                        measure(&mut fresh, fresh_root, other);
                        assert_eq!(
                            measured(&again, root),
                            measured(&fresh, fresh_root),
                            "{style:?} at {other:?}"
                        );
                    }
                }
            }
        }
    }
    assert!(reused > 0);
}

/// The engine cannot know what a host reads.
#[test]
fn hosts_are_measured_at_any_other_constraints() {
    let mut arena = new_test_arena();
    let host = commit_element(&mut arena, Box::new(SeenHost { seen: Vec::new() }));
    for other in others() {
        measure(&mut arena, host, other);
        assert_eq!(seen(&arena, host).last(), Some(&other));
    }

    // Nor what one reads that measures an element of its own.
    let px = ParsedValue::Length(Length::px(140.0));
    let mut inner = styled(&[(PropertyId::Width, px.clone()), (PropertyId::Height, px)]);
    inner.measure(FIRST, &mut arena);
    for other in others() {
        inner.measure(other, &mut arena);
        assert_eq!(inner.last_layout_proposal, Some(other.into()));
    }
}
