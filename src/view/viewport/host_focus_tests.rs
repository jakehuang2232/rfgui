use super::*;
use crate::app::AppEvent;
use crate::platform::{
    ImeCommand, Key, NullClipboard, NullCursorSink, NullRedrawRequester, PlatformServices,
};
use crate::style::{Layout, Length, ScrollDirection};
use crate::ui::{Binding, FocusReason, InputType, NodeRef, TextAreaFocusEvent, rsx};
use crate::view::base_component::TextArea as Editor;
use crate::view::{Element as Host, TextArea};
use std::{cell::RefCell, rc::Rc};

fn mount(tree: RsxNode) -> Viewport {
    let mut view = Viewport::new();
    view.set_size(320, 120);
    view.set_use_incremental_commit(true);
    view.render_rsx(&tree).unwrap();
    view.run_layout_pass();
    view
}

fn host(view: &mut Viewport, active: bool) {
    view.dispatch_app_event(
        &AppEvent::HostFocus(active),
        PlatformServices {
            clipboard: &mut NullClipboard::default(),
            cursor: &mut NullCursorSink,
            redraw: &NullRedrawRequester,
        },
    );
}

fn editor(view: &Viewport, id: NodeId, inspect: impl FnOnce(&Editor)) {
    let node = view.node_arena().get(id).unwrap();
    inspect(node.element.as_any().downcast_ref::<Editor>().unwrap());
}

fn preedit(text: &str) -> PlatformImePreedit {
    PlatformImePreedit {
        text: text.to_owned(),
        cursor_start: None,
        cursor_end: None,
        selection_start: None,
        selection_end: None,
        attributes: vec![],
    }
}

fn key() -> PlatformKeyEvent {
    PlatformKeyEvent {
        key: Key::Tab,
        characters: None,
        modifiers: Modifiers::empty(),
        repeat: false,
        is_composing: false,
        pressed: true,
        timestamp: crate::time::Instant::now(),
    }
}

#[test]
fn host_events_release_input_once_and_block_background_redirects() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let (gain, loss) = (log.clone(), log.clone());
    let other = NodeRef::new();
    let redirect = other.clone();
    let mut view = mount(rsx! {
        <Host>
            <Host focusable auto_focus
                on_focus={move |e: &mut FocusEvent| gain.borrow_mut().push(e.reason)}
                on_blur={move |e: &mut BlurEvent| {
                    loss.borrow_mut().push(e.reason);
                    e.meta.viewport().request_focus(&redirect);
                    e.meta.viewport().acquire_keyboard_capture(e.meta.target_id());
                }} />
            <Host focusable node_ref={other.clone()} />
        </Host>
    });
    let owner = view.focused_node_id().unwrap();
    view.set_key_pressed("a", true);
    view.set_modifiers(Modifiers::SHIFT);
    view.set_keyboard_capture(Some(owner));
    view.set_pointer_capture_node_id(Some(owner));
    view.set_pointer_position_viewport(1., 1.);
    view.set_pointer_button_pressed(PointerButton::Left, true);
    host(&mut view, false);
    host(&mut view, false);
    assert!(!view.has_host_focus());
    assert_eq!(view.logical_focus_node_id(), Some(owner));
    assert_eq!(view.focused_node_id(), None);
    assert!(!view.node_state(owner).unwrap().focused);
    assert_eq!(view.keyboard_dispatch_target(), None);
    assert_eq!(view.keyboard_capture_node_id(), None);
    assert_eq!(view.pointer_capture_node_id(), None);
    assert_eq!(view.pointer_position_viewport(), None);
    assert!(!view.is_pointer_button_pressed(PointerButton::Left));
    assert!(!view.is_key_pressed("a"));
    assert!(view.modifiers().is_empty());
    assert!(!view.request_focus(&other));
    assert!(!view.focus_next());
    assert!(!view.dispatch_platform_key_event(&key()));
    assert!(!view.dispatch_text_input_event("x".into()));
    assert!(!view.dispatch_paste_event("x".into()));
    assert!(!view.dispatch_ime_preedit_event("中".into(), None));
    host(&mut view, true);
    host(&mut view, true);
    assert_eq!(view.focused_node_id(), Some(owner));
    assert_eq!(view.keyboard_capture_node_id(), None);
    assert_eq!(
        *log.borrow(),
        [
            FocusReason::Programmatic,
            FocusReason::WindowDeactivation,
            FocusReason::WindowActivation
        ]
    );
}

#[test]
fn deactivation_preserves_selection_and_cancels_unconfirmed_text() {
    let mut view = mount(rsx! {
        <TextArea auto_focus content={"abcdef"}
            on_focus={|e: &mut TextAreaFocusEvent| e.target.select_all()}
            on_blur={|_: &mut BlurEvent| panic!("temporary deactivation isn't an edit submission")}
            style={{width:Length::px(300.),height:Length::px(40.)}}/>
    });
    let id = view.focused_node_id().unwrap();
    view.scene.node_arena.with_element_taken(id, |el, _| {
        let area = el.as_any_mut().downcast_mut::<Editor>().unwrap();
        area.selection_anchor_char = Some(1);
        area.selection_focus_char = Some(4);
        area.cursor_char = 4;
        area.pointer_selecting = true;
    });
    view.dispatch_ime_preedit_event("字".into(), None);
    view.drain_platform_requests();
    host(&mut view, false);
    assert_eq!(
        view.drain_platform_requests().ime_commands,
        [ImeCommand::Disable]
    );
    assert_eq!(view.focused_ime_cursor_rect(), None);
    assert!(!view.is_ime_composing());
    editor(&view, id, |area| {
        assert!(!area.is_focused && !area.pointer_selecting);
        assert!(area.ime_preedit.is_empty());
        assert_eq!(area.content, "abcdef");
        assert_eq!(
            (area.selection_anchor_char, area.selection_focus_char),
            (Some(1), Some(4))
        );
    });
    host(&mut view, true);
    assert!(
        view.drain_platform_requests()
            .ime_commands
            .contains(&ImeCommand::Enable)
    );
    assert!(!view.dispatch_ime_commit_event("字".into()));
    assert!(view.dispatch_copy_event());
    assert_eq!(
        view.drain_platform_requests().clipboard_write.as_deref(),
        Some("bcd")
    );
    assert!(view.dispatch_text_input_event("文".into()));
    editor(&view, id, |area| {
        assert!(area.is_focused);
        assert_eq!(area.content, "a文ef");
    });
}

#[test]
fn suspended_targets_are_revalidated_on_disable_removal_and_full_reset() {
    let editor = NodeRef::new();
    let tree = |disabled: bool| {
        rsx! {
            <Host inert={disabled}><TextArea node_ref={editor.clone()} auto_focus /></Host>
        }
    };
    for action in 0..3 {
        let mut view = mount(tree(false));
        assert!(view.focused_node_id().is_some());
        view.set_host_focus(false);
        match action {
            0 => view.render_rsx(&tree(true)).unwrap(),
            1 => view.render_rsx(&rsx! {<Host/>}).unwrap(),
            _ => view.clear_input_state(),
        };
        assert_eq!(view.logical_focus_node_id(), None);
        assert!(!view.has_host_focus());
        view.set_host_focus(true);
        assert_eq!(view.focused_node_id(), None);
    }
}

#[test]
fn suspended_remount_waits_for_activation_and_revokes_the_old_generation() {
    let handle = NodeRef::new();
    let tree = |text: &str| rsx! {<TextArea node_ref={handle.clone()} content={text.to_owned()} />};
    let mut view = mount(tree("a"));
    view.set_use_incremental_commit(false);
    assert!(view.request_focus(&handle));
    let token = view.begin_ime_session().unwrap();
    view.set_host_focus(false);
    view.drain_platform_requests();
    view.render_rsx(&tree("b")).unwrap();
    let updated = view.node_arena().resolve_node_ref(&handle).unwrap();
    assert_ne!(updated, token.owner());
    assert_eq!(view.logical_focus_node_id(), Some(updated));
    assert_eq!(view.focused_node_id(), None);
    assert!(view.drain_platform_requests().ime_commands.is_empty());
    view.set_host_focus(true);
    assert_eq!(view.focused_node_id(), Some(updated));
    assert!(!view.finish_ime_session(&token, "舊".into()));
}

#[test]
fn keyboard_capture_cannot_steal_editing_or_candidate_geometry() {
    let mut view = mount(rsx! {
        <Host>
            <TextArea auto_focus style={{width:Length::px(250.), height:Length::px(40.)}} />
            <Host focusable/>
        </Host>
    });
    let owner = view.focused_node_id().unwrap();
    let sink = view.node_arena().children_of(view.scene.ui_root_keys[0])[1];
    let before = view.focused_ime_cursor_rect().unwrap();
    view.set_keyboard_capture(Some(sink));
    assert_eq!(view.keyboard_dispatch_target(), Some(sink));
    assert_eq!(view.focused_ime_cursor_rect(), Some(before));
    assert!(view.dispatch_text_input_event("a".into()));
    assert!(view.dispatch_paste_event("b".into()));
    assert!(view.dispatch_ime_preedit_event("字".into(), None));
    assert!(view.dispatch_ime_preedit_event(String::new(), None));
    assert!(view.dispatch_ime_commit_event("字".into()));
    view.dispatch_text_input_event_full("字".into(), InputType::ImeCommit, false);
    editor(&view, owner, |area| assert_eq!(area.content, "ab字"));
    view.set_focused_node_id(None);
    assert!(!view.dispatch_text_input_event("x".into()));
    assert!(!view.dispatch_ime_commit_event("字".into()));
    assert!(!view.dispatch_paste_event("x".into()));
}

#[test]
fn composition_is_scoped_to_viewport_owner_and_generation() {
    let make = || mount(rsx! {<Host><TextArea auto_focus/><TextArea/></Host>});
    let (mut a, mut b) = (make(), make());
    let token = a.begin_ime_session().unwrap();
    let other = b.begin_ime_session().unwrap();
    assert_eq!(token.owner(), other.owner());
    assert!(a.dispatch_ime_preedit_for_session(&token, &preedit("甲")));
    assert!(!b.finish_ime_session(&token, "甲".into()));
    host(&mut a, false);
    assert!(b.finish_ime_session(&other, "乙".into()));
    assert!(!b.finish_ime_session(&other, "乙".into()));
    editor(&b, other.owner(), |area| assert_eq!(area.content, "乙"));
    host(&mut a, true);
    let new = a.begin_ime_session().unwrap();
    assert!(!a.dispatch_ime_preedit_for_session(&token, &preedit("甲")));
    assert!(!a.finish_ime_session(&token, "甲".into()));
    assert!(a.finish_ime_session(&new, "新".into()));
    editor(&a, token.owner(), |area| assert_eq!(area.content, "新"));
}

#[test]
fn late_untagged_commit_and_its_text_event_do_not_follow_focus() {
    let text = Binding::new(String::new());
    let mut view =
        mount(rsx! {<Host><TextArea auto_focus/><TextArea binding={text.clone()}/></Host>});
    view.dispatch_ime_preedit_event("一".into(), None);
    view.dispatch_ime_preedit_event(String::new(), None);
    assert!(view.focus_next());
    assert!(view.dispatch_ime_preedit_event(String::new(), None));
    assert!(!view.dispatch_app_ime_commit(
        "一".into(),
        PlatformServices {
            clipboard: &mut NullClipboard::default(),
            cursor: &mut NullCursorSink,
            redraw: &NullRedrawRequester,
        }
    ));
    assert!(!view.dispatch_text_input_event_full("一".into(), InputType::ImeCommit, false));
    assert_eq!(text.snapshot().get(), "");
    assert!(view.dispatch_ime_preedit_event("二".into(), None));
    assert!(view.dispatch_app_ime_commit(
        "二".into(),
        PlatformServices {
            clipboard: &mut NullClipboard::default(),
            cursor: &mut NullCursorSink,
            redraw: &NullRedrawRequester,
        }
    ));
    assert_eq!(text.snapshot().get(), "二");
}

#[test]
fn candidate_rect_tracks_scroll_and_scale_without_a_key_event() {
    let tree = rsx! {
        <Host style={{width:Length::px(280.),height:Length::px(90.),layout:Layout::flow().column(),scroll_direction:ScrollDirection::Vertical}}>
            <Host style={{width:Length::px(280.),layout:Layout::flow().column()}}>
                <TextArea auto_focus style={{width:Length::px(200.),height:Length::px(44.)}}/>
                <Host style={{width:Length::px(270.),height:Length::px(250.)}}/>
            </Host>
        </Host>
    };
    let mut view = mount(tree.clone());
    let root = view.scene.ui_root_keys[0];
    let stable = view.node_arena().get(root).unwrap().element.stable_id();
    let (x, y, w, h) = view.focused_ime_cursor_rect().unwrap();
    view.drain_platform_requests();
    set_scroll_offset_by_id(view.node_arena(), root, stable, (0., 12.));
    view.render_rsx(&tree).unwrap();
    let moved = (x, y - 12., w, h);
    assert_eq!(view.focused_ime_cursor_rect(), Some(moved));
    let cmd = ImeCommand::SetCursorRect(x, y - 12., w, h);
    assert!(view.drain_platform_requests().ime_commands.contains(&cmd));
    view.render_rsx(&tree).unwrap();
    assert!(view.drain_platform_requests().ime_commands.is_empty());
    view.set_scale_factor(2.);
    view.set_size(640, 240);
    view.render_rsx(&tree).unwrap();
    assert!(view.drain_platform_requests().ime_commands.contains(&cmd));
}

#[test]
fn app_callback_cannot_forward_composition_to_another_field() {
    struct Redirect(NodeId, bool);
    impl crate::app::App for Redirect {
        fn build(&mut self, _: &mut crate::app::AppContext<'_>) -> RsxNode {
            unreachable!()
        }
        fn on_event(&mut self, event: &AppEvent, ctx: &mut crate::app::AppContext<'_>) {
            if matches!(event, AppEvent::ImePreedit(_)) == self.1 {
                ctx.viewport.set_focus(Some(self.0));
            }
        }
    }
    for redirect_on_preedit in [true, false] {
        let mut view = mount(rsx! {<Host><TextArea auto_focus/><TextArea/></Host>});
        let second = view.node_arena().children_of(view.scene.ui_root_keys[0])[1];
        view.set_app(Box::new(Redirect(second, redirect_on_preedit)));
        assert_eq!(
            view.dispatch_app_ime_preedit(
                &preedit("未"),
                PlatformServices {
                    clipboard: &mut NullClipboard::default(),
                    cursor: &mut NullCursorSink,
                    redraw: &NullRedrawRequester,
                }
            ),
            !redirect_on_preedit
        );
        assert!(!view.dispatch_app_ime_commit(
            "末".into(),
            PlatformServices {
                clipboard: &mut NullClipboard::default(),
                cursor: &mut NullCursorSink,
                redraw: &NullRedrawRequester,
            }
        ));
        assert_eq!(view.focused_node_id(), Some(second));
        editor(&view, second, |area| {
            assert!(area.content.is_empty());
            assert!(area.ime_preedit.is_empty());
        });
    }
}

#[test]
fn inactive_first_mount_defers_auto_focus_until_the_host_is_active() {
    let mut view = Viewport::new();
    view.set_host_focus(false);
    view.render_rsx(&rsx! {<TextArea auto_focus/>}).unwrap();
    assert!(!view.dispatch_platform_key_event(&key()));
    assert_eq!(view.focused_node_id(), None);
    assert!(view.drain_platform_requests().ime_commands.is_empty());
    view.set_host_focus(true);
    assert_eq!(view.focused_node_id(), Some(view.scene.ui_root_keys[0]));
    assert!(
        view.drain_platform_requests()
            .ime_commands
            .contains(&ImeCommand::Enable)
    );
}

#[test]
fn chinese_and_japanese_preedit_are_replaced_and_committed_once_per_editor() {
    let mut view = mount(rsx! {
        <Host><TextArea multiline={false} auto_focus/><TextArea multiline={false}/></Host>
    });
    let ids = view.node_arena().children_of(view.node_arena().roots()[0]);
    for (index, reading, result) in [(0, "ㄊㄞˊ", "臺灣"), (1, "にほんご", "日本語")] {
        let session = view.begin_ime_session().unwrap();
        assert_eq!(session.owner(), ids[index]);
        for value in [reading, result] {
            assert!(view.dispatch_ime_preedit_for_session(&session, &preedit(value)));
            view.dispatch_platform_key_event_outcome(&key());
            assert_eq!(view.focused_node_id(), Some(ids[index]));
        }
        assert!(view.finish_ime_session(&session, result.to_owned()));
        assert!(!view.finish_ime_session(&session, result.to_owned()));
        editor(&view, ids[index], |area| assert_eq!(area.content, result));
        assert!(view.dispatch_platform_key_event_outcome(&key()).handled);
    }
    assert_eq!(view.focused_node_id(), Some(ids[0]));
    editor(&view, ids[0], |area| assert_eq!(area.content, "臺灣"));
}

#[test]
fn detaching_while_suspended_preserves_the_focus_owner_and_scene() {
    let mut view = mount(rsx! { <Host focusable auto_focus /> });
    let owner = view.focused_node_id().unwrap();
    let scope = view.render_resource_scope_id();
    view.set_pointer_capture_node_id(Some(owner));
    host(&mut view, false);
    view.detach_surface();
    view.detach_surface();
    assert!(!view.has_surface());
    assert!(view.pointer_capture_node_id().is_none());
    assert_eq!(view.logical_focus_node_id(), Some(owner));
    assert_eq!(view.render_resource_scope_id(), scope);
    host(&mut view, true);
    assert_eq!(view.focused_node_id(), Some(owner));
}
