use super::*;
use crate::platform::input::{Key, Modifiers};
use crate::ui::{KeyEventData, KeyLocation};
use crate::view::TextArea as HostTextArea;
use crate::view::base_component::TextArea;

/// A focused editor of `content`, with the caret at the start.
fn editor(content: &str) -> Viewport {
    let content = content.to_string();
    let tree = rsx! {
        <HostTextArea
            content={content}
            multiline={true}
            style={{ width: Length::px(300.0), height: Length::px(100.0) }}
        />
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_size(300, 100);
    viewport.render_rsx(&tree).expect("render");
    layout(&mut viewport);
    viewport.set_focused_node_id(Some(viewport.scene.ui_root_keys[0]));
    viewport.sync_focus_dispatch();
    viewport
}

fn layout(viewport: &mut Viewport) {
    run_layout_for_test(viewport, 300.0, 100.0);
}

fn press(viewport: &mut Viewport, key: Key, modifiers: Modifiers) {
    viewport.dispatch_key_down_event(KeyEventData {
        key,
        characters: None,
        modifiers,
        repeat: false,
        is_composing: false,
        location: KeyLocation::Standard,
        timestamp: crate::time::Instant::now(),
    });
    layout(viewport);
}

/// Where the caret is in the text, and where it is drawn.
fn caret(viewport: &Viewport) -> (usize, [i32; 2]) {
    let arena = &viewport.scene.node_arena;
    let node = arena.get(viewport.scene.ui_root_keys[0]).expect("editor");
    let editor = node.element.as_any().downcast_ref::<TextArea>();
    let editor = editor.expect("editor");
    let (x, y, _) = editor.caret_screen_position(arena).expect("caret");
    (editor.cursor_char, [x, y].map(|v| v.round() as i32))
}

/// The carets on the way from the end to the start.
fn carets_leftwards(viewport: &mut Viewport) -> Vec<(usize, [i32; 2])> {
    let mut carets = vec![caret(viewport)];
    while carets.last().is_some_and(|&(at, _)| at > 0) {
        press(viewport, Key::ArrowLeft, Modifiers::empty());
        carets.push(caret(viewport));
        assert!(carets.len() < 20, "{carets:?}");
    }
    carets
}

#[test]
fn the_caret_is_drawn_where_it_is_after_composing_in_an_empty_editor() {
    for typed in ["adnf,sdfn", "ab\ncd"] {
        let mut plain = editor("");
        plain.dispatch_text_input_event(typed.into());
        layout(&mut plain);
        let expected = carets_leftwards(&mut plain);

        for commits in [false, true] {
            let mut composed = editor("");
            composed.dispatch_ime_preedit_event("ㄇ".into(), Some((3, 3)));
            layout(&mut composed);
            if commits {
                composed.dispatch_ime_commit_event(typed.into());
            } else {
                composed.dispatch_ime_preedit_event(String::new(), None);
                layout(&mut composed);
                composed.dispatch_text_input_event(typed.into());
            }
            layout(&mut composed);
            let carets = carets_leftwards(&mut composed);
            assert_eq!(carets, expected, "{typed:?}, commits: {commits}");
        }
    }
}

#[test]
fn an_arrow_leaves_a_selection_at_the_end_it_points_to() {
    // From either end of the selection.
    for (start, to) in [(2, Key::ArrowRight), (4, Key::ArrowLeft)] {
        for (arrow, end) in [(Key::ArrowLeft, 2), (Key::ArrowRight, 4)] {
            let mut viewport = editor("abcdef");
            press(&mut viewport, Key::Home, Modifiers::empty());
            for _ in 0..start {
                press(&mut viewport, Key::ArrowRight, Modifiers::empty());
            }
            for _ in 0..2 {
                press(&mut viewport, to, Modifiers::SHIFT);
            }
            press(&mut viewport, arrow, Modifiers::empty());
            assert_eq!(caret(&viewport).0, end, "from {start}, then {arrow:?}");
        }
    }
}
