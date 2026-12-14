use super::*;
use crate::style::Length;
use crate::ui::{EventMeta, RsxNode, rsx};
use crate::view::Element as RuntimeElementTag;

fn host_tree() -> RsxNode {
    rsx! {
        <RuntimeElementTag focusable style={{
            width: Length::px(100.0),
            height: Length::px(50.0),
        }} />
    }
}

#[test]
fn scope_lends_arena_and_live_focus_then_restores() {
    let mut viewport = Viewport::new();
    viewport.render_rsx(&host_tree()).expect("render succeeds");
    let root = viewport.node_arena().roots()[0];
    let arena_len = viewport.node_arena().len();
    let meta = EventMeta::new(root);

    viewport.dispatch_scope(|scene, control| {
        let meta = meta.in_scene(scene);
        assert_eq!(scene.arena().len(), arena_len);
        let state = meta.target().state();
        assert!(state.visible);
        assert!(!state.focused);
        control.set_focus(Some(root));
        assert!(meta.target().state().focused);
    });

    assert_eq!(viewport.node_arena().len(), arena_len);
    assert_eq!(viewport.focused_node_id(), Some(root));
}
