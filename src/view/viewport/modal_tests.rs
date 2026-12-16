use super::*;
use crate::platform::Key;
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{NodeRef, rsx};
use crate::view::{Element as Host, TextArea};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn render(v: &mut Viewport, tree: RsxNode) {
    v.set_size(320, 240);
    v.render_rsx(&tree).unwrap();
    v.run_layout_pass();
}

fn resolve(v: &Viewport, handle: &NodeRef) -> NodeId {
    v.node_arena().resolve_node_ref(handle).unwrap()
}

fn tab(v: &mut Viewport, reverse: bool) -> crate::ui::DispatchOutcome {
    v.dispatch_platform_key_event_outcome(&PlatformKeyEvent {
        key: Key::Tab,
        pressed: true,
        repeat: false,
        is_composing: false,
        characters: None,
        modifiers: if reverse {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        },
        timestamp: crate::time::Instant::now(),
    })
}

#[test]
fn modal_owns_programmatic_focus_tab_capture_and_ime_until_closed() {
    for incremental in [true, false] {
        let mut v = Viewport::new();
        v.set_use_incremental_commit(incremental);
        v.set_focus_boundary(FocusBoundary::Release);
        let (base, a, b) = (NodeRef::new(), NodeRef::new(), NodeRef::new());
        let tree = |open: bool| {
            let mut roots =
                vec![rsx! {<TextArea multiline={false} node_ref={base.clone()} auto_focus/>}];
            if open {
                roots.push(rsx! {<Host modal>
                    <Host focusable node_ref={a.clone()}/>
                    <Host disabled focusable/>
                    <TextArea multiline={false} node_ref={b.clone()} auto_focus/>
                </Host>});
            }
            RsxNode::fragment(roots)
        };
        render(&mut v, tree(false));
        let old = resolve(&v, &base);
        assert_eq!(v.focused_node_id(), Some(old));
        v.set_keyboard_capture(Some(old));
        v.set_pointer_capture_node_id(Some(old));
        let session = v.begin_ime_session().unwrap();
        render(&mut v, tree(true));
        let bg = resolve(&v, &base);
        assert_eq!(v.active_modal_node_id(), Some(v.node_arena().roots()[1]));
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &b)));
        assert_eq!(v.keyboard_capture_node_id(), None);
        assert_eq!(v.pointer_capture_node_id(), None);
        assert!(v.node_state(bg).unwrap().inert);
        assert!(!v.request_focus(&base));
        v.set_focused_node_id(Some(bg));
        v.set_keyboard_capture(Some(bg));
        v.set_pointer_capture_node_id(Some(bg));
        assert_eq!(v.keyboard_dispatch_target(), Some(resolve(&v, &b)));
        assert_eq!(v.pointer_capture_node_id(), None);
        assert!(!v.finish_ime_session(&session, "late".into()));
        assert!(tab(&mut v, false).handled);
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &a)));
        assert!(tab(&mut v, true).handled);
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &b)));
        render(&mut v, tree(false));
        assert!(v.active_modal_node_id().is_none());
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &base)));
        assert!(tab(&mut v, false).allows_default());
    }
}

#[test]
fn nested_dialog_restores_each_opener_across_rebuilds() {
    for incremental in [true, false] {
        let mut v = Viewport::new();
        v.set_use_incremental_commit(incremental);
        let (origin, outer, inner, last) = (
            NodeRef::new(),
            NodeRef::new(),
            NodeRef::new(),
            NodeRef::new(),
        );
        let build = |level: usize| {
            let mut roots = vec![rsx! {<Host focusable auto_focus node_ref={origin.clone()}/>}];
            if level > 0 {
                let child = if level == 2 {
                    rsx! {<Host modal node_ref={inner.clone()}><Host focusable/></Host>}
                } else {
                    RsxNode::fragment(vec![])
                };
                roots.push(rsx! {<Host modal node_ref={outer.clone()}>
                    <Host focusable/><Host focusable node_ref={last.clone()}/>{child}
                </Host>});
            }
            RsxNode::fragment(roots)
        };
        render(&mut v, build(0));
        render(&mut v, build(1));
        assert_eq!(v.active_modal_node_id(), Some(resolve(&v, &outer)));
        assert!(v.request_focus(&last));
        render(&mut v, build(2));
        assert_eq!(v.active_modal_node_id(), Some(resolve(&v, &inner)));
        assert!(!v.request_focus(&last));
        assert!(!v.request_focus(&origin));
        let id = v.focused_node_id();
        assert!(tab(&mut v, false).handled);
        assert_eq!(v.focused_node_id(), id);
        render(&mut v, build(1));
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &last)));
        render(&mut v, build(0));
        assert_eq!(v.focused_node_id(), Some(resolve(&v, &origin)));
    }
}

#[test]
fn empty_modal_traps_tab_and_key_bubbling_even_with_release_boundary() {
    let (page, dialog) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (p, d) = (page.clone(), dialog.clone());
    let mut v = Viewport::new();
    v.set_focus_boundary(FocusBoundary::Release);
    render(
        &mut v,
        rsx! {
            <Host focusable on_key_down={move |_: &mut KeyDownEvent|p.set(p.get()+1)}>
                <Host modal on_key_down={move |_: &mut KeyDownEvent|d.set(d.get()+1)}>
                    <Host disabled focusable />
                </Host>
            </Host>
        },
    );
    assert!(v.focused_node_id().is_none());
    assert_eq!(v.keyboard_dispatch_target(), v.active_modal_node_id());
    assert!(tab(&mut v, false).handled);
    assert!(tab(&mut v, true).handled);
    assert_eq!((page.get(), dialog.get()), (0, 2));
    assert!(!v.dispatch_text_input_event("secret".into()));
    assert!(!v.dispatch_paste_event("secret".into()));
}

#[test]
fn detached_popup_joins_only_its_own_dialog_and_bubbles_there() {
    let (owner, popup, wrong) = (NodeRef::new(), NodeRef::new(), NodeRef::new());
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let mut v = Viewport::new();
    render(
        &mut v,
        RsxNode::fragment(vec![
            rsx! {<Host modal node_ref={owner.clone()} on_key_down={move |e:&mut KeyDownEvent|log.borrow_mut().push(e.meta.target_id())}>
                <Host focusable/>
            </Host>},
            rsx! {<Host focusable node_ref={wrong.clone()} />},
            rsx! {<Host scope_owner={owner.clone()}><Host focusable node_ref={popup.clone()}/></Host>},
            rsx! {<Host scope_owner={wrong.clone()} focusable/>},
        ]),
    );
    let first = v.focused_node_id().unwrap();
    let extra = resolve(&v, &popup);
    assert!(v.focus_next());
    assert_eq!(v.focused_node_id(), Some(extra));
    assert!(v.node_state(resolve(&v, &owner)).unwrap().focus_within);
    assert!(v.node_state(v.node_arena().roots()[3]).unwrap().inert);
    tab(&mut v, false);
    assert_eq!(*seen.borrow(), [extra]);
    assert_eq!(v.focused_node_id(), Some(first));
    let mut other = Viewport::new();
    render(
        &mut other,
        rsx! {<Host scope_owner={owner.clone()} focusable/>},
    );
    assert!(!other.focus_next());
    assert!(other.active_modal_node_id().is_none());
}

#[test]
fn background_pointer_hover_scroll_and_bubbling_are_blocked() {
    let (page, inside) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (p, i) = (page.clone(), inside.clone());
    let mut v = Viewport::new();
    render(
        &mut v,
        rsx! {
            <Host on_pointer_down={move |_:&mut PointerDownEvent|p.set(p.get()+1)}
                style={{width:Length::px(230.),height:Length::px(140.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
                <Host style={{width:Length::px(200.),layout:Layout::flow().column()}}>
                    <Host focusable style={{width:Length::px(180.),height:Length::px(50.)}}/>
                    <Host modal on_pointer_down={move |e:&mut PointerDownEvent|{
                        i.set(i.get()+1);
                        assert_eq!(e.meta.composed_path().last(),Some(&e.meta.current_target_id()));
                    }} style={{width:Length::px(160.),height:Length::px(60.)}}>
                        <Host focusable style={{width:Length::px(140.),height:Length::px(40.)}}/>
                    </Host>
                    <Host style={{width:Length::px(180.),height:Length::px(240.)}}/>
                </Host>
            </Host>
        },
    );
    let root = v.node_arena().roots()[0];
    let focus = v.focused_node_id().unwrap();
    v.set_pointer_position_viewport(10., 10.);
    v.dispatch_pointer_move_event();
    assert_eq!(v.hovered_node_id(), None);
    assert!(!v.dispatch_pointer_down_event(PointerButton::Left));
    assert!(!v.dispatch_pointer_up_event(PointerButton::Left));
    assert!(!v.dispatch_click_event(PointerButton::Left));
    assert_eq!(v.focused_node_id(), Some(focus));
    v.set_pointer_position_viewport(10., 60.);
    assert!(v.dispatch_pointer_down_event(PointerButton::Left));
    v.dispatch_pointer_wheel_event(0., 35.);
    assert_eq!((page.get(), inside.get()), (0, 1));
    assert_eq!(
        v.node_arena()
            .get(root)
            .unwrap()
            .element
            .get_scroll_offset(),
        (0., 0.)
    );
}

#[test]
fn deleted_opener_does_not_transfer_to_an_unrelated_replacement() {
    let mut v = Viewport::new();
    let (opener, other) = (NodeRef::new(), NodeRef::new());
    let build = |show: bool, open: bool| {
        let mut roots =
            vec![rsx! {<Host focusable node_ref={if show {opener.clone()} else {other.clone()}}/>}];
        if open {
            roots.push(rsx! {<Host modal><Host focusable/></Host>});
        }
        RsxNode::fragment(roots)
    };
    render(&mut v, build(true, false));
    assert!(v.request_focus(&opener));
    render(&mut v, build(true, true));
    render(&mut v, build(false, true));
    render(&mut v, build(false, false));
    assert_eq!(v.focused_node_id(), None);
    assert!(v.request_focus(&other));
}

#[test]
fn opening_and_closing_while_suspended_only_updates_logical_focus() {
    let mut v = Viewport::new();
    let (opener, editor) = (NodeRef::new(), NodeRef::new());
    let build = |open: bool| {
        let mut roots = vec![rsx! {<Host focusable auto_focus node_ref={opener.clone()}/>}];
        if open {
            roots.push(rsx! {<Host modal><TextArea node_ref={editor.clone()}/></Host>});
        }
        RsxNode::fragment(roots)
    };
    render(&mut v, build(false));
    v.set_host_focus(false);
    render(&mut v, build(true));
    assert_eq!(v.focused_node_id(), None);
    assert_eq!(v.logical_focus_node_id(), Some(resolve(&v, &editor)));
    assert_eq!(v.keyboard_dispatch_target(), None);
    render(&mut v, build(false));
    assert_eq!(v.logical_focus_node_id(), Some(resolve(&v, &opener)));
    v.set_host_focus(true);
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &opener)));
}

#[test]
fn removing_a_lower_scope_passes_the_original_opener_to_the_survivor() {
    let mut v = Viewport::new();
    let (base, front) = (NodeRef::new(), NodeRef::new());
    let build = |back: bool, top: bool| {
        rsx! {
            <Host>
                <Host focusable auto_focus node_ref={base.clone()}/>
                <Host modal={back}><Host focusable/></Host>
                <Host modal={top}><Host focusable node_ref={front.clone()}/></Host>
            </Host>
        }
    };
    render(&mut v, build(false, false));
    render(&mut v, build(true, false));
    render(&mut v, build(true, true));
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &front)));
    render(&mut v, build(false, true));
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &front)));
    render(&mut v, build(false, false));
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &base)));
}

#[test]
fn disabling_an_open_dialog_does_not_release_the_page_or_its_owned_popup() {
    let mut v = Viewport::new();
    v.set_focus_boundary(FocusBoundary::Release);
    let owner = NodeRef::new();
    let popup = NodeRef::new();
    render(
        &mut v,
        RsxNode::fragment(vec![
            rsx! {<Host focusable/>},
            rsx! {<Host modal disabled node_ref={owner.clone()}><Host focusable/></Host>},
            rsx! {<Host scope_owner={owner.clone()} focusable node_ref={popup.clone()}/>},
        ]),
    );
    assert_eq!(v.active_modal_node_id(), Some(resolve(&v, &owner)));
    assert_eq!(v.keyboard_dispatch_target(), None);
    assert!(tab(&mut v, true).handled);
    assert!(!v.request_focus(&popup));
    assert!(v.node_state(v.node_arena().roots()[0]).unwrap().inert);
}

#[test]
fn modal_rejects_background_redirects_and_custom_navigation() {
    struct Escape(NodeId);
    impl FocusNavigator for Escape {
        fn next(&self, ctx: &FocusNavigationContext<'_>, _: FocusDirection) -> Option<NodeId> {
            assert_eq!(ctx.boundary, FocusBoundary::Wrap);
            assert!(!ctx.stops().any(|key| key == self.0));
            Some(self.0)
        }
    }
    let (origin, field) = (NodeRef::new(), NodeRef::new());
    let redirect = origin.clone();
    let mut v = Viewport::new();
    v.set_focus_boundary(FocusBoundary::Release);
    render(
        &mut v,
        rsx! {
            <Host>
                <Host focusable node_ref={origin.clone()}/>
                <Host modal>
                    <Host focusable node_ref={field.clone()}
                        on_focus={move |e:&mut FocusEvent|e.meta.viewport().request_focus(&redirect)}/>
                </Host>
            </Host>
        },
    );
    let bg = resolve(&v, &origin);
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &field)));
    v.set_focus_navigator(Escape(bg));
    assert!(tab(&mut v, false).handled);
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &field)));
    assert!(!v.dispatch_focus_event(bg));
    assert!(!v.request_accessibility_focus(&origin));
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &field)));
}

#[test]
fn closing_a_popup_branch_rehomes_focus_and_revokes_capture() {
    let (owner, field, popup) = (NodeRef::new(), NodeRef::new(), NodeRef::new());
    let mut v = Viewport::new();
    let tree = |open: bool| {
        let mut roots = vec![rsx! {
            <Host modal node_ref={owner.clone()}>
                <Host focusable node_ref={field.clone()}/>
            </Host>
        }];
        if open {
            roots.push(
                rsx! {<Host focusable scope_owner={owner.clone()} node_ref={popup.clone()}/>},
            );
        }
        RsxNode::fragment(roots)
    };
    render(&mut v, tree(true));
    assert!(v.request_focus(&popup));
    let key = resolve(&v, &popup);
    v.set_keyboard_capture(Some(key));
    v.set_pointer_capture_node_id(Some(key));
    render(&mut v, tree(false));
    assert_eq!(v.keyboard_capture_node_id(), None);
    assert_eq!(v.pointer_capture_node_id(), None);
    assert_eq!(v.focused_node_id(), Some(resolve(&v, &field)));
}
