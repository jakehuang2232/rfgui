//! Exercise actual Tab dispatch and focus transactions, without layout or GPU work.
use super::*;
use crate::time::Instant;

fn form(nodes: usize, first_disabled: bool) -> RsxNode {
    let mut tree = rsx! {<Host/>};
    let children = tree.children_mut().unwrap();
    children.push(rsx! {<Host focusable disabled={first_disabled}/>});
    children.extend((2..nodes).map(|_| rsx! {<Host focusable/>}));
    tree
}

fn exercise(nodes: usize, samples: usize) {
    let mut view = mount(form(nodes, false));
    assert_eq!(view.node_arena().len(), nodes);
    let root = view.node_arena().roots()[0];
    assert!(
        crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
            &mut view.scene.node_arena,
            root,
            crate::view::base_component::DirtyFlags::ALL,
        )
    );
    let ids = children(&view);
    assert_eq!(ids.len(), nodes - 1);
    assert_eq!(view.navigation_builds(), 0);
    let start = Instant::now();
    let first = tab(&mut view, false);
    let cold = start.elapsed();
    assert!(first.handled);
    assert_eq!(view.focused_node_id(), Some(ids[0]));
    assert_eq!(view.navigation_builds(), 1);

    let visits = view.node_arena().dirty_repair_child_visits.get();
    let mut timings = Vec::with_capacity(samples);
    for step in 1..=samples {
        let start = Instant::now();
        let outcome = tab(&mut view, false);
        timings.push(start.elapsed());
        assert!(outcome.handled);
        assert_eq!(view.focused_node_id(), Some(ids[step % ids.len()]));
    }
    assert_eq!(view.navigation_builds(), 1);
    assert_eq!(view.node_arena().dirty_repair_child_visits.get(), visits);
    view.set_focused_node_id(None);
    view.render_rsx(&form(nodes, true)).unwrap();
    assert_eq!(children(&view), ids);
    assert_eq!(view.navigation_builds(), 1);
    let start = Instant::now();
    let last = tab(&mut view, true);
    let rebuild = start.elapsed();
    assert!(last.handled);
    assert_eq!(view.focused_node_id(), ids.last().copied());
    assert!(tab(&mut view, false).handled);
    assert_eq!(view.focused_node_id(), Some(ids[1]));
    assert_eq!(view.navigation_builds(), 2);

    timings.sort_unstable();
    println!(
        "nodes={nodes} samples={samples} cold_ns={} warm_p50_ns={} warm_p95_ns={} rebuild_ns={}",
        cold.as_nanos(),
        timings[samples.div_ceil(2) - 1].as_nanos(),
        timings[(samples * 95).div_ceil(100) - 1].as_nanos(),
        rebuild.as_nanos(),
    );
}

#[test]
fn tab_reuses_order_until_eligibility_changes() {
    exercise(100, 200);
}

#[test]
#[ignore = "release timing probe for F8"]
fn tab_dispatch_scale() {
    // Keep process startup out of the first navigation sample.
    exercise(100, 200);
    for nodes in [100, 1_000, 10_000] {
        exercise(nodes, 10_000);
    }
}
