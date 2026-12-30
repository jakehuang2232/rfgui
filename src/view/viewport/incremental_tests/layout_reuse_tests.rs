use super::super::Viewport;
use crate::style::{Color, Layout, Length, flex};
use crate::ui::{RsxNode, profile_ui_work, rsx};
use crate::view::{Element, Text};

fn geometry(
    b: &crate::view::base_component::BoxModelSnapshot,
) -> (u64, Option<u64>, [u32; 5], bool) {
    (
        b.node_id,
        b.parent_id,
        [b.x, b.y, b.width, b.height, b.border_radius].map(f32::to_bits),
        b.should_render,
    )
}

fn scene(text: &str, red: bool, width: f32, font: f32) -> RsxNode {
    let layout = Layout::flow().column();
    rsx! {
        <Element style={{layout:layout,width:Length::px(width),height:Length::px(400.0)}}>
            {(0..32).map(|i| rsx! {
                <Element style={{width:Length::percent(50.0),height:Length::px(24.0),background:if i==0 && red {Color::rgb(180,40,40)} else {Color::rgb(40,60,80)}}}>
                    <Text style={{font_size:font}}>{if i==0 {text.to_owned()} else {format!("Row {i}")}}</Text>
                </Element>
            }).collect::<Vec<_>>()}
        </Element>
    }
}
fn warm(v: &mut Viewport, tree: &RsxNode) {
    v.logical_width = 640.;
    v.logical_height = 480.;
    v.render_rsx(tree).unwrap();
    v.run_layout_pass();
    v.run_layout_pass();
}

#[test]
fn color_update_does_not_measure_and_unchanged_geometry_reuses_box_models() {
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &scene("before", false, 400., 16.));
    v.render_rsx(&scene("before", true, 400., 16.)).unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    assert_eq!(p.measure_calls, 0);
    // Layout leaves diagnostic snapshots lazy. A later explicit read
    // can still reuse clean root geometry without rereading every host.
    let before = v.frame_box_models().to_vec();
    let (_, clean) = profile_ui_work(|| v.run_layout_pass());
    assert_eq!(clean.measure_calls, 0);
    assert_eq!(clean.place_calls, 0);
    assert_eq!(clean.box_model_reads, 0);
    assert_eq!(clean.box_model_reused_snapshots, 0);
    let (_, requested) = profile_ui_work(|| v.frame_box_models());
    assert_eq!(requested.box_model_reads, 0);
    assert_eq!(requested.box_model_reused_snapshots, before.len());
    assert_eq!(
        v.frame_box_models()
            .iter()
            .map(geometry)
            .collect::<Vec<_>>(),
        before.iter().map(geometry).collect::<Vec<_>>()
    );
}

#[test]
fn local_text_only_measures_affected_branch() {
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &scene("before", false, 400., 16.));
    let root = v.scene.ui_root_keys[0];
    let unchanged = v.scene.node_arena.children_of(root)[31];
    let before = v
        .scene
        .node_arena
        .get(unchanged)
        .unwrap()
        .element
        .box_model_snapshot();
    v.render_rsx(&scene("after editing", false, 400., 16.))
        .unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    assert_eq!(p.measure_reuses, 31, "{p:?}");
    assert!(
        p.measure_calls <= 3,
        "only root, changed row, optional text: {p:?}"
    );
    assert_eq!(
        geometry(
            &v.scene
                .node_arena
                .get(unchanged)
                .unwrap()
                .element
                .box_model_snapshot()
        ),
        geometry(&before)
    );
}

#[test]
fn parent_constraints_and_font_changes_invalidate_measured_geometry() {
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &scene("text", false, 400., 16.));
    let root = v.scene.ui_root_keys[0];
    let row = v.scene.node_arena.children_of(root)[0];
    let text = v.scene.node_arena.children_of(row)[0];
    let before = v
        .scene
        .node_arena
        .get(row)
        .unwrap()
        .element
        .box_model_snapshot();
    v.render_rsx(&scene("text", false, 300., 16.)).unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    assert!(p.measure_calls >= 33);
    assert_eq!(p.measure_reuses, 0);
    let after = v
        .scene
        .node_arena
        .get(row)
        .unwrap()
        .element
        .box_model_snapshot();
    assert_eq!((before.width, after.width), (200., 150.));
    let text_before = v
        .scene
        .node_arena
        .get(text)
        .unwrap()
        .element
        .box_model_snapshot();
    v.render_rsx(&scene("text", false, 300., 24.)).unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    assert!(p.measure_calls >= 33);
    let text_after = v
        .scene
        .node_arena
        .get(text)
        .unwrap()
        .element
        .box_model_snapshot();
    assert!(text_after.height > text_before.height);
}

#[test]
fn detailed_layout_profile_preserves_measure_reasons_and_resets_next_pass() {
    use crate::view::base_component::{enable_layout_profile_scoped, layout_place_profile_enabled};
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &scene("before", false, 400., 16.));
    v.render_rsx(&scene("edited", false, 400., 16.)).unwrap();
    assert!(!layout_place_profile_enabled());
    {
        let _enabled = enable_layout_profile_scoped(true);
        let pass = v.run_layout_pass();
        let p = pass.place_profile;
        assert!(p.measure_ran_self_dirty + p.measure_ran_child_dirty > 0);
        assert_eq!(p.axis_solve_calls, 1);
        assert!(p.axis_replay_reject_layout > 0);
        assert!(p.ifc_candidate_calls > 0);
        // A new string exercises an actual cache miss, unlike the warmed
        // benchmark's alternating pair of already cached strings.
        assert!(p.ifc_candidate_rebuilt > 0);
        let clean = v.run_layout_pass().place_profile;
        assert_eq!(clean.axis_solve_calls, 0);
        assert_eq!(clean.ifc_candidate_calls, 0);
        assert_eq!(clean.ifc_candidate_rebuilt, 0);
        assert_eq!(
            clean.measure_ran_self_dirty + clean.measure_ran_child_dirty,
            0
        );
        assert_eq!(clean.axis_replay_reject_layout, 0);
    }
    assert!(!layout_place_profile_enabled());
}

#[test]
fn fresh_text_update_preserves_unchanged_sibling_ifc_plans() {
    use crate::view::base_component::{DirtyFlags, enable_layout_profile_scoped};
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &scene("before", false, 400., 16.));
    let root = v.scene.ui_root_keys[0];
    // Model the completed frame's dirty consumption before the next update.
    super::super::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
        &mut v.scene.node_arena,
        root,
        DirtyFlags::ALL,
    );
    v.render_rsx(&scene("a fresh uncached string", false, 400., 16.))
        .unwrap();
    let _enabled = enable_layout_profile_scoped(true);
    let p = v.run_layout_pass().place_profile;
    assert_eq!(p.assignment_restores, 31);
    assert_eq!(p.place_returned_clean, 31);
    assert_eq!(p.inline_ifc_root_install_calls, 1);
    assert_eq!(p.ifc_candidate_calls, 1);
    assert_eq!(p.ifc_candidate_rebuilt, 1);
    assert_eq!(p.ifc_rebuild_paint_dirty, 0);
}

#[test]
fn new_text_color_places_nothing_and_survives_a_new_width() {
    use crate::view::base_component::{Text as TextHost, enable_layout_profile_scoped};
    fn tree(color: Color, width: f32) -> RsxNode {
        rsx! {
            <Element style={{layout:Layout::flow().column(),color:color}}>
                <Element style={{width:Length::px(width)}}>
                    <Text>"a few words that wrap"</Text>
                </Element>
            </Element>
        }
    }
    fn painted(v: &Viewport) -> crate::view::paint::PreparedTextOp {
        let arena = &v.scene.node_arena;
        let owner = arena.children_of(v.scene.ui_root_keys[0])[0];
        let text = arena.children_of(owner)[0];
        crate::view::test_support::get_element::<TextHost>(arena, text)
            .recorded_op_for_test()
            .expect("placed text")
    }
    fn fresh(color: Color, width: f32) -> Viewport {
        let mut v = Viewport::without_frames_for_test();
        warm(&mut v, &tree(color, width));
        v
    }
    let (red, blue) = (Color::rgb(200, 30, 30), Color::rgb(30, 30, 200));
    let mut v = fresh(red, 200.);
    let root = v.scene.ui_root_keys[0];
    crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
        &mut v.scene.node_arena,
        root,
        crate::view::base_component::DirtyFlags::ALL,
    );
    v.render_rsx(&tree(blue, 200.)).unwrap();
    {
        let _enabled = enable_layout_profile_scoped(true);
        let p = v.run_layout_pass().place_profile;
        assert_eq!(p.inline_ifc_root_install_calls, 0);
    }
    assert_eq!(painted(&v), painted(&fresh(blue, 200.)));
    assert_ne!(painted(&v), painted(&fresh(red, 200.)));

    v.render_rsx(&tree(blue, 80.)).unwrap();
    v.run_layout_pass();
    assert_eq!(painted(&v), painted(&fresh(blue, 80.)));
}

/// Two flex containers and an inline box around a list, beside content that
/// decides how much room the list gets.
fn nested_flex_scene(title: &str, side: f32, rows: usize, first: &str) -> RsxNode {
    rsx! {
        <Element style={{layout:Layout::flex().column(),width:Length::percent(100.0),height:Length::percent(100.0)}}>
            <Text style={{font_size:16.0}}>{title.to_owned()}</Text>
            <Element style={{width:Length::percent(100.0)}}>
                <Element style={{layout:Layout::flex().row(),width:Length::percent(100.0),height:Length::px(300.0)}}>
                    <Element style={{width:Length::px(side)}} />
                    <Element style={{layout:Layout::flex().column(),flex:flex().grow(1.0)}}>
                        {(0..rows).map(|i| rsx! {
                            <Element style={{layout:Layout::flex().row(),width:Length::percent(100.0)}}>
                                <Element><Text>{if i == 0 {first.to_owned()} else {format!("Row {i} with some words")}}</Text></Element>
                                <Element style={{height:Length::percent(50.0),flex:flex().grow(1.0)}}>
                                    <Text>{"a longer text that wraps when it gets little room"}</Text>
                                </Element>
                            </Element>
                        }).collect::<Vec<_>>()}
                    </Element>
                </Element>
            </Element>
        </Element>
    }
}

fn boxes(v: &mut Viewport) -> Vec<[f32; 4]> {
    let boxes = v.frame_box_models();
    boxes
        .iter()
        .map(|b| [b.x, b.y, b.width, b.height])
        .collect()
}

#[test]
fn nested_flex_updates_lay_out_like_a_first_layout() {
    let mut updated = Viewport::without_frames_for_test();
    warm(&mut updated, &nested_flex_scene("a", 100., 8, "x"));
    for (title, side, rows, first) in [
        ("b", 100., 8, "x"),
        ("b", 100., 8, "a first row that has grown a lot of words"),
        ("b", 320., 8, "a first row that has grown a lot of words"),
        ("b\nc", 320., 3, "x"),
        ("b", 100., 8, "x"),
    ] {
        let tree = nested_flex_scene(title, side, rows, first);
        updated.render_rsx(&tree).unwrap();
        updated.run_layout_pass();
        let mut fresh = Viewport::without_frames_for_test();
        warm(&mut fresh, &tree);
        assert_eq!(
            boxes(&mut updated),
            boxes(&mut fresh),
            "{title:?} {side} {rows}"
        );
    }
}

#[test]
fn a_change_beside_a_nested_list_leaves_its_rows_alone() {
    let mut v = Viewport::without_frames_for_test();
    warm(&mut v, &nested_flex_scene("a", 100., 40, "x"));
    v.render_rsx(&nested_flex_scene("b", 100., 40, "x"))
        .unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    assert!(p.measure_calls < 20, "{p:?}");
}

/// Rows and cells of a set size do not read the room they get.
#[test]
fn a_first_layout_measures_cells_of_a_set_size_once() {
    let rows = 20;
    let tree = rsx! {
        <Element style={{layout:Layout::flex().column(),width:Length::percent(100.0),height:Length::percent(100.0)}}>
            <Element style={{layout:Layout::flow().column().no_wrap(),width:Length::percent(100.0),flex:flex().grow(1.0)}}>
                {(0..rows).map(|i| rsx! {
                    <Element style={{layout:Layout::flex().row(),width:Length::percent(100.0),height:Length::px(30.0)}}>
                        <Element style={{layout:Layout::flex().row(),width:Length::px(80.0)}}>
                            <Text>{format!("Row {i}")}</Text>
                        </Element>
                    </Element>
                }).collect::<Vec<_>>()}
            </Element>
        </Element>
    };
    let mut v = Viewport::without_frames_for_test();
    v.set_size(400, 300);
    v.render_rsx(&tree).unwrap();
    let (_, p) = profile_ui_work(|| v.run_layout_pass());
    // A row, its cell, and its text tried and settled.
    assert!(p.measure_calls <= rows * 4 + 6, "{p:?}");
}
