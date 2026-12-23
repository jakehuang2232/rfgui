use super::*;

const INCOMING: [u32; 4] = [32, 26, 24, 18];

#[test]
fn anchor_parent_leaf_self_clip_replaces_the_scissor_around_it_alone() {
    for border in [false, true] {
        let (arena, roots) = anchor_parent_self_clip_roots(1.0, border);
        let (properties, generations) = sync_identity(&arena, &roots);
        let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
        let draws = root_draws(&artifact, Some(INCOMING));
        let scissors: Vec<_> = draws.iter().map(|(_, state)| state.scissor).collect();
        let mut expected = vec![Some([0, 0, 320, 240]); if border { 2 } else { 1 }];
        // The root after it.
        expected.push(Some(INCOMING));
        assert_eq!(scissors, expected);
    }
}

#[test]
fn a_faded_anchor_parent_leaf_is_composited_past_the_scissor_around_it() {
    let (arena, roots) = anchor_parent_self_clip_roots(0.55, true);
    let (properties, generations) = sync_identity(&arena, &roots);
    let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
    let mut planned = scene_tests::frames::PlannedScene::default();
    let (_, targets) = planned.update(&artifact, &root_view(Some(INCOMING)));
    let [Entry::Composite(faded), Entry::Draw(after)] = &targets.root[..] else {
        panic!("the faded leaf, the root after it: {:?}", targets.root);
    };
    assert_eq!(faded.opacity, 0.55);
    assert_eq!(faded.scissor, Some([0, 0, 320, 240]));
    assert_eq!(after.state.scissor, Some(INCOMING));
}

#[test]
fn nested_anchor_parent_paints_after_its_normal_sibling_in_either_arena_order() {
    for anchor_first in [true, false] {
        let (arena, roots, anchor) = nested_anchor_parent_mixed_siblings(anchor_first);
        let (properties, generations) = sync_identity(&arena, &roots);
        assert_eq!(
            properties
                .paint_state_for(anchor)
                .and_then(|state| state.clip),
            Some(ClipNodeId {
                owner: anchor,
                role: ClipNodeRole::SelfClip,
            }),
            "anchor_first={anchor_first}"
        );
        let artifact = whole_frame_artifact(&arena, &roots, &properties, &generations);
        let draws = root_draws(&artifact, Some(INCOMING));
        let visible = draws
            .iter()
            .filter_map(|(op, state)| match op {
                PaintOp::DrawRect(rect) if rect.params.fill_color[3] > 0.0 => {
                    Some((rect.params.fill_color, state.scissor))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let [(normal, _), (anchored, scissor)] = visible[..] else {
            panic!("both siblings are visible: {visible:?}");
        };
        assert!(
            normal[2] > normal[0],
            "the normal blue sibling paints first, anchor_first={anchor_first}"
        );
        assert!(
            anchored[0] > anchored[2],
            "the AnchorParent child paints in the overflow phase, anchor_first={anchor_first}"
        );
        assert_eq!(scissor, Some([0, 0, 320, 240]));
    }
}

#[test]
fn nested_and_multiple_deferred_viewport_roots_record_once_in_late_dfs_order() {
    let (arena, roots, normal, first, nested_child, second) = nested_deferred_viewport_popups();
    let root = roots[0];
    let (properties, generations) = sync_identity(&arena, &roots);
    for deferred in [first, second] {
        assert_eq!(
            properties
                .paint_state_for(deferred)
                .and_then(|state| state.clip),
            Some(ClipNodeId {
                owner: deferred,
                role: ClipNodeRole::SelfClip,
            })
        );
    }
    assert_eq!(
        properties
            .paint_state_for(nested_child)
            .and_then(|state| state.clip),
        Some(ClipNodeId {
            owner: first,
            role: ClipNodeRole::SelfClip,
        }),
        "ordinary popup descendants inherit the deferred root Replace clip"
    );

    let artifact = record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(
        artifact
            .chunks
            .iter()
            .map(|chunk| chunk.owner)
            .collect::<Vec<_>>(),
        vec![root, normal, first, nested_child, second],
        "main phase precedes deferred roots; each deferred subtree remains DFS-ordered"
    );
}

#[test]
fn anchor_parent_clips_classify_mixed_element_image_and_svg_in_any_sibling_order() {
    for normal_last in [false, true] {
        let (arena, roots, anchors) = mixed_native_anchor_parent_siblings(normal_last);
        let (properties, _) = sync_identity(&arena, &roots);
        for anchor in anchors {
            assert_eq!(
                properties
                    .paint_state_for(anchor)
                    .and_then(|state| state.clip),
                Some(ClipNodeId {
                    owner: anchor,
                    role: ClipNodeRole::SelfClip,
                }),
                "every native anchor escapes through the trait witness, normal_last={normal_last}"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn deferred_image_and_svg_descendants_use_the_same_late_phase_trait_contract() {
    const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='12' height='10'><rect width='12' height='10' fill='#22c55e'/></svg>";
    let mut arena = new_test_arena();
    let mut root = Element::new_with_id(0x8d40, 0.0, 0.0, 320.0, 240.0);
    let mut root_style = Style::new();
    root_style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    root_style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(20, 40, 80)),
    );
    root.apply_style(root_style);
    let root = commit_element(&mut arena, Box::new(root));
    let media_style = || {
        let mut style = Style::new();
        style.insert(PropertyId::Width, ParsedValue::Length(Length::px(12.0)));
        style.insert(PropertyId::Height, ParsedValue::Length(Length::px(10.0)));
        style.insert(
            PropertyId::Position,
            ParsedValue::position(
                Position::absolute()
                    .left(Length::px(18.0))
                    .top(Length::px(16.0))
                    .clip(ClipMode::Viewport),
            ),
        );
        style
    };
    let mut image = Image::new_with_id(
        0x8d41,
        ImageSource::Rgba {
            width: 1,
            height: 1,
            pixels: Arc::from([255, 255, 255, 255]),
        },
    );
    image.apply_style(media_style());
    let image = commit_child(&mut arena, root, Box::new(image));
    let mut svg = Svg::new_with_id(0x8d42, SvgSource::Content(SVG.into()));
    svg.apply_style(media_style());
    let svg = commit_child(&mut arena, root, Box::new(svg));
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    arena
        .get_mut(svg)
        .expect("svg")
        .element
        .as_any_mut()
        .downcast_mut::<Svg>()
        .expect("Svg host")
        .prepare_content_paint_for_test(SVG, (12.0, 10.0), 1.0)
        .expect("prepare deferred SVG paint");

    let roots = [root];
    let (properties, generations) = sync_identity(&arena, &roots);
    let artifact = record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations);
    assert_eq!(
        artifact
            .chunks
            .iter()
            .map(|chunk| chunk.owner)
            .collect::<Vec<_>>(),
        vec![root, image, svg]
    );
    assert!(matches!(artifact.ops[1], PaintOp::PreparedImage(_)));
    assert!(matches!(artifact.ops[2], PaintOp::PreparedSvg(_)));
}

#[test]
fn nested_anchor_parent_with_deferred_siblings_keeps_its_exact_clip() {
    let self_clip = |anchor| ClipNodeId {
        owner: anchor,
        role: ClipNodeRole::SelfClip,
    };
    let (arena, roots, anchor) = nested_anchor_parent_mixed_siblings(false);
    let normal = arena
        .children_of(roots[0])
        .into_iter()
        .find(|child| *child != anchor)
        .unwrap();
    let mut style = Style::new();
    style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(30.0))
                .top(Length::px(24.0))
                .clip(ClipMode::Viewport),
        ),
    );
    arena
        .get_mut(normal)
        .unwrap()
        .element
        .as_any_mut()
        .downcast_mut::<Element>()
        .unwrap()
        .apply_style(style);

    let (properties, generations) = sync_identity(&arena, &roots);
    assert_eq!(
        properties
            .paint_state_for(anchor)
            .and_then(|state| state.clip),
        Some(self_clip(anchor))
    );
    let artifact = record_surface_dag_frame_artifact(&arena, &roots, &properties, &generations);
    let position = |owner| {
        artifact
            .chunks
            .iter()
            .position(|chunk| chunk.owner == owner)
            .unwrap()
    };
    assert!(
        position(anchor) < position(normal),
        "the deferred Viewport sibling paints in the late phase after the anchor"
    );

    let (mut arena, roots, anchor) = nested_anchor_parent_mixed_siblings(false);
    let normal = arena
        .children_of(roots[0])
        .into_iter()
        .find(|child| *child != anchor)
        .unwrap();
    let mut deferred = CustomLeafPaintHost::fill(0x8d90);
    deferred.deferred = true;
    let deferred = arena.insert(Node::with_parent(Box::new(deferred), Some(roots[0])));
    arena.set_parent(normal, None);
    arena.set_children(roots[0], vec![deferred, anchor]);
    let (properties, _) = sync_identity(&arena, &roots);
    assert_eq!(
        properties
            .paint_state_for(anchor)
            .and_then(|state| state.clip),
        Some(self_clip(anchor)),
        "a non-Element deferred sibling must not withhold the anchor clip"
    );
}
