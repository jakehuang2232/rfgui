//! Transforms and opacities nested in each other, in one root or several.

use super::planned_frame::FrameRecorder;
use super::*;
use crate::view::test_support::get_element_mut;

#[derive(Clone)]
enum Tree {
    Plain(Vec<Tree>),
    Moved(Vec<Tree>),
    Faded(Vec<Tree>),
}
use Tree::{Faded, Moved, Plain};

impl Tree {
    fn children(&self) -> &[Tree] {
        let (Plain(children) | Moved(children) | Faded(children)) = self;
        children
    }

    fn count(&self) -> (usize, usize) {
        let own = usize::from(!matches!(self, Plain(_)));
        let children = self.children().iter().map(Tree::count);
        children.fold((1, own), |(nodes, groups), it| {
            (nodes + it.0, groups + it.1)
        })
    }

    /// The same tree with a plain element around every child.
    fn spaced(&self) -> Tree {
        let children = self.children().iter();
        let children = children.map(|it| Plain(vec![it.spaced()])).collect();
        match self {
            Plain(_) => Plain(children),
            Moved(_) => Moved(children),
            Faded(_) => Faded(children),
        }
    }

    fn commit(
        &self,
        arena: &mut NodeArena,
        parent: Option<NodeKey>,
        nodes: &mut Vec<(NodeKey, Tree)>,
    ) -> NodeKey {
        let index = nodes.len();
        let id = 0xf4_0001 + index as u64;
        let mut element = Element::new_with_id(id, 0.0, 0.0, 120.0, 90.0);
        let mut style = Style::new();
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
        );
        style.insert(
            PropertyId::BackgroundColor,
            ParsedValue::color_like(Color::rgb(25, 55, 95 + index as u8)),
        );
        element.apply_style(style);
        let key = match parent {
            Some(parent) => commit_child(arena, parent, Box::new(element)),
            None => commit_element(arena, Box::new(element)),
        };
        nodes.push((key, self.clone()));
        for child in self.children() {
            child.commit(arena, Some(key), nodes);
        }
        key
    }
}

#[test]
fn nested_groups_record_and_draw_completely() {
    let leaf = || Plain(vec![]);
    let deep = Moved(vec![Faded(vec![Moved(vec![Faded(vec![leaf()])])])]);
    let deeper = Faded(vec![deep.clone()]);
    let branches = |it: fn(Vec<Tree>) -> Tree| vec![it(vec![leaf()]), it(vec![leaf()])];
    let moved_first = Moved(vec![Faded(vec![leaf()])]);
    let faded_first = Faded(vec![Moved(vec![leaf()])]);
    let mut roots_with_plain_ones = vec![
        leaf(),
        moved_first.clone(),
        leaf(),
        faded_first.clone(),
        leaf(),
    ];
    let mut cases = vec![
        ("deep", vec![deep.clone()]),
        ("deep, spaced", vec![deep.spaced()]),
        ("deeper", vec![deeper.clone()]),
        ("deeper, spaced", vec![deeper.spaced()]),
        ("faded branches", vec![Moved(branches(Faded))]),
        (
            "faded branches, spaced",
            vec![Moved(branches(Faded)).spaced()],
        ),
        ("moved branches", vec![Faded(branches(Moved))]),
        (
            "moved branches, spaced",
            vec![Faded(branches(Moved)).spaced()],
        ),
        ("two roots", vec![moved_first, faded_first]),
        ("plain roots", roots_with_plain_ones.clone()),
    ];
    roots_with_plain_ones.reverse();
    cases.push(("plain roots, reversed", roots_with_plain_ones));

    for (label, trees) in cases {
        let mut arena = new_test_arena();
        let mut nodes = Vec::new();
        let roots = trees
            .iter()
            .map(|it| it.commit(&mut arena, None, &mut nodes));
        let roots: Vec<_> = roots.collect();
        let (measure, place) = constraints();
        for &root in &roots {
            measure_and_place(&mut arena, root, measure, place);
        }
        for (index, (key, tree)) in nodes.iter().enumerate() {
            let mut element = get_element_mut::<Element>(&arena, *key);
            match tree {
                Plain(_) => {}
                Moved(_) => {
                    let delta = glam::Vec3::new(2.0 + index as f32, 1.0, 0.0);
                    let matrix = glam::Mat4::from_translation(delta);
                    element.set_resolved_transform_for_test(Some(matrix));
                }
                Faded(_) => element.set_opacity(0.45 + index as f32 * 0.04),
            }
        }
        for &root in &roots {
            arena.refresh_subtree_dirty_cache(root);
        }
        let counts = trees.iter().map(Tree::count);
        let (elements, groups) = counts.fold((0, 0), |sum, it| (sum.0 + it.0, sum.1 + it.1));
        let (properties, generations) = synced_paint_state(&arena, &roots);
        for scale in [1.0, 2.0] {
            let mut recorder = FrameRecorder::default();
            for frame in 0..2 {
                let label = format!("{label} at {scale}, frame {frame}");
                let planned = recorder.frame(&arena, &roots, &properties, &generations, scale);
                planned.assert_complete(&label);
                assert_eq!(planned.drawn.len(), elements, "{label}");
                assert_eq!(planned.groups, groups, "{label}");
                assert_eq!(planned.changed, frame == 0, "{label}");
            }
        }
    }
}

/// Scroll containers in each other and in several roots, each root plain,
/// moved or faded, next to a plain one.
#[test]
fn scroll_containers_record_and_draw_completely() {
    type Change = fn(&mut Element);
    let moved = |element: &mut Element| {
        let matrix = glam::Mat4::from_translation(glam::Vec3::new(7.0, 5.0, 0.0));
        element.set_resolved_transform_for_test(Some(matrix));
    };
    let changes: [(&str, usize, Change); 3] = [
        ("plain", 0, |_| {}),
        ("moved", 1, moved),
        ("faded", 1, |element| element.set_opacity(0.5)),
    ];
    for (label, groups, change) in changes {
        let nested = || {
            let (arena, root, ..) = crate::view::paint::nested_scroll_plan_fixture();
            (arena, vec![root])
        };
        let forest = || {
            let (arena, roots, ..) = crate::view::paint::native_scroll_forest_plan_fixture();
            (arena, roots)
        };
        for (shape, (mut arena, mut roots)) in [("nested", nested()), ("forest", forest())] {
            for &root in &roots {
                change(&mut get_element_mut::<Element>(&arena, root));
            }
            let groups = groups * roots.len();
            let plain = colored_element(0xf4_0f00, 0.0, Color::rgb(25, 55, 95));
            let plain = commit_element(&mut arena, Box::new(plain));
            let (measure, place) = constraints();
            measure_and_place(&mut arena, plain, measure, place);
            roots.push(plain);
            let (properties, generations) = synced_paint_state(&arena, &roots);
            assert!(!properties.scrolls.is_empty());
            let mut recorder = FrameRecorder::default();
            for frame in 0..2 {
                let label = format!("{shape} {label}, frame {frame}");
                let planned = recorder.frame(&arena, &roots, &properties, &generations, 1.0);
                planned.assert_complete_except(&label, |owner| {
                    let node = arena.get(owner).unwrap();
                    node.element.box_model_snapshot().x >= 320.0
                });
                assert!(planned.drawn.contains(&plain), "{label}");
                assert_eq!(planned.groups, groups, "{label}");
                assert_eq!(planned.changed, frame == 0, "{label}");
            }
        }
    }
}
