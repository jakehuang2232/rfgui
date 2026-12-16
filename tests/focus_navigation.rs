//! A downstream navigation policy uses only the public host interface.
use rfgui::{
    ui::{NodeId, rsx},
    view::{
        Element, FocusBoundary, FocusDirection, FocusNavigationContext, FocusNavigator,
        TreeOrderNavigator, Viewport,
    },
};

struct Reverse;

impl FocusNavigator for Reverse {
    fn next(
        &self,
        context: &FocusNavigationContext<'_>,
        direction: FocusDirection,
    ) -> Option<NodeId> {
        assert_eq!(context.stops().count(), 2);
        TreeOrderNavigator.next(
            context,
            match direction {
                FocusDirection::Next => FocusDirection::Previous,
                FocusDirection::Previous => FocusDirection::Next,
            },
        )
    }
}

#[test]
fn navigation_strategy_is_local_replaceable_and_respects_host_boundaries() {
    let mut view = Viewport::new();
    view.render_rsx(&rsx! {
        <Element>
            <Element focusable/><Element focusable disabled/><Element tab_index={-1}/><Element focusable/>
        </Element>
    }).unwrap();
    let arena = view.node_arena();
    let ids = arena.children_of(arena.roots()[0]);
    view.set_focus_boundary(FocusBoundary::Release);
    view.set_focus_navigator(Reverse);
    assert!(view.focus_next());
    assert_eq!(view.focused_node_id(), Some(ids[3]));
    assert!(!view.focus_previous());
    assert!(view.focus_next());
    assert_eq!(view.focused_node_id(), Some(ids[0]));
    view.set_focus_navigator(TreeOrderNavigator);
    assert!(!view.focus_previous());
    assert!(view.focus_next());
    assert_eq!(view.focused_node_id(), Some(ids[3]));
}
