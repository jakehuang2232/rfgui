use super::*;
use crate::platform::ImeCommand;
use crate::platform::input::Key;
use crate::view::Text;
use crate::view::base_component::{TextArea as Editor, TextAreaRenderString};

mod drawn_text_tests;
mod line_break_tests;
mod paragraph_tests;
mod projection_caret_tests;
mod projection_reuse_tests;
mod range_style_tests;

fn editor_key(view: &Viewport) -> NodeId {
    let arena = view.node_arena();
    let mut stack = vec![root(view)];
    while let Some(key) = stack.pop() {
        if arena.get(key).unwrap().element.as_any().is::<Editor>() {
            return key;
        }
        stack.extend(arena.children_of(key));
    }
    panic!("the tree has a text area")
}

fn editor<R>(view: &Viewport, read: impl FnOnce(&Editor) -> R) -> R {
    let node = view.node_arena().get(editor_key(view)).unwrap();
    read(node.element.as_any().downcast_ref().unwrap())
}

fn caret(view: &Viewport) -> Option<(f32, f32, f32)> {
    editor(view, |area| area.caret_screen_position(view.node_arena()))
}

fn state(view: &Viewport) -> (String, usize) {
    editor(view, |area| (area.content.clone(), area.cursor_char))
}

fn select(view: &mut Viewport, anchor: usize, focus: usize) {
    let id = editor_key(view);
    view.set_focused_node_id(Some(id));
    view.scene.node_arena.with_element_taken(id, |element, _| {
        let area = element.as_any_mut().downcast_mut::<Editor>().unwrap();
        area.select_range(anchor, focus);
    });
    view.run_layout_pass();
}

fn press(view: &mut Viewport, key: Key, modifiers: Modifiers) {
    view.dispatch_platform_key_event(&PlatformKeyEvent {
        key,
        characters: None,
        modifiers,
        pressed: true,
        repeat: false,
        is_composing: false,
        timestamp: crate::time::Instant::now(),
    });
    view.run_layout_pass();
}

fn enter(view: &mut Viewport, text: &str) {
    view.dispatch_text_input_event(text.into());
    view.run_layout_pass();
}

fn plain(content: &str) -> Viewport {
    let content = content.to_string();
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(200.0) }}><TextArea content={content} /></Host>
    });
    view.run_layout_pass();
    view
}

/// Shows every `#` and the `len - 1` chars after it in a box.
fn with_boxes(content: &str, width: f32, len: usize) -> RsxNode {
    let content = content.to_string();
    rsx! {
        <Host style={{ width: Length::px(width) }}>
            <TextArea content={content} on_render={move |render: &mut TextAreaRenderString| {
                let starts: Vec<usize> = render
                    .content()
                    .chars()
                    .enumerate()
                    .filter_map(|(at, ch)| (ch == '#').then_some(at))
                    .collect();
                for start in starts {
                    render.range(start..start + len).style(style! {
                        padding: crate::style::Padding::uniform(Length::Zero),
                    });
                }
            }} />
        </Host>
    }
}

#[test]
fn typing_above_an_empty_last_line_keeps_the_height() {
    let mut view = plain("a\n");
    let height = |view: &Viewport| editor(view, |area| area.layout_state.layout_size.height);
    let before = height(&view);
    select(&mut view, 1, 1);
    for _ in 0..3 {
        enter(&mut view, "x");
    }
    assert_eq!(state(&view).0, "axxx\n");
    assert_eq!(height(&view), before);
}

#[test]
fn the_caret_stays_when_all_text_is_deleted() {
    let mut view = plain("a");
    select(&mut view, 1, 1);
    let (_, y, height) = caret(&view).unwrap();
    press(&mut view, Key::Backspace, Modifiers::empty());
    assert_eq!(caret(&view), Some((0.0, y, height)));
}

#[test]
fn keys_take_what_is_seen_as_one_character() {
    for character in ["👨‍👩‍👧", "e\u{301}", "🇹🇼"] {
        let chars = character.chars().count();
        let whole = format!("a{character}b");
        let after = |key: Key, modifiers: Modifiers, from: usize| {
            let mut view = plain(&whole);
            select(&mut view, from, from);
            press(&mut view, key, modifiers);
            view
        };
        let none = Modifiers::empty();
        let removed = ("ab".to_string(), 1);
        assert_eq!(state(&after(Key::Backspace, none, 1 + chars)), removed);
        assert_eq!(state(&after(Key::Delete, none, 1)), removed);
        assert_eq!(state(&after(Key::ArrowRight, none, 1)).1, 1 + chars);
        assert_eq!(state(&after(Key::ArrowLeft, none, 1 + chars)).1, 1);
        let selected = after(Key::ArrowRight, Modifiers::SHIFT, 1);
        assert_eq!(
            editor(&selected, |area| area
                .selection_anchor_char
                .zip(area.selection_focus_char)),
            Some((1, 1 + chars))
        );
    }
}

#[test]
fn spaces_past_the_end_of_a_line_do_not_scroll_the_text() {
    let mut view = plain("hello");
    select(&mut view, 5, 5);
    enter(&mut view, &" ".repeat(80));
    assert_eq!(editor(&view, |area| area.scroll_x), 0.0);
    let x = view.focused_ime_cursor_rect().unwrap().0;
    assert!((190.0..200.0).contains(&x), "{x}");
    press(&mut view, Key::ArrowLeft, Modifiers::empty());
    assert_eq!(state(&view).1, 84);
}

#[test]
fn what_is_composed_shows_in_place_of_the_selection() {
    let shown = |view: &Viewport| {
        let arena = view.node_arena();
        editor(view, |area| {
            let package = area.unified_inline_ifc_render_package(arena).unwrap();
            package.text()
        })
    };
    let mut view = plain("one two\nthree");
    select(&mut view, 4, 10);
    view.dispatch_ime_preedit_event("ㄋ".into(), Some((0, 3)));
    view.run_layout_pass();
    assert_eq!(shown(&view), "one ㄋree");

    view.dispatch_ime_preedit_event(String::new(), None);
    view.run_layout_pass();
    assert_eq!(shown(&view), "one two\nthree");
    assert_eq!(
        editor(&view, |area| area
            .selection_anchor_char
            .zip(area.selection_focus_char)),
        Some((4, 10))
    );
}

#[test]
fn every_line_break_becomes_one_newline() {
    let mut view = plain("a\r\nb\rc");
    assert_eq!(state(&view).0, "a\nb\nc");
    select(&mut view, 0, 5);
    view.dispatch_paste_event("1\r\n2\r3\n4");
    assert_eq!(state(&view), ("1\n2\n3\n4".to_string(), 7));
}

#[test]
fn a_read_only_editor_does_not_take_the_input_method() {
    let tree = |read_only: bool| {
        rsx! { <TextArea auto_focus read_only={read_only} content={"abc"} /> }
    };
    let commands = |view: &mut Viewport| {
        view.run_layout_pass();
        view.take_platform_requests().ime_commands
    };
    let mut view = mount(tree(true));
    assert!(view.focused_node_id().is_some());
    assert!(!commands(&mut view).contains(&ImeCommand::Enable));
    view.render_rsx(&tree(false)).unwrap();
    assert!(commands(&mut view).contains(&ImeCommand::Enable));
    view.render_rsx(&tree(true)).unwrap();
    assert!(commands(&mut view).contains(&ImeCommand::Disable));
}

#[test]
fn line_keys_stay_on_an_empty_line() {
    let mut view = plain("ab\n\ncd");
    view.default_shortcut = DefaultShortcut::apple();
    for key in [Key::ArrowRight, Key::ArrowLeft] {
        select(&mut view, 3, 3);
        press(&mut view, key, Modifiers::META);
        assert_eq!(state(&view).1, 3, "{key:?}");
    }
}

#[test]
fn boxes_that_move_never_share_an_id_with_new_ones() {
    let mut view = mount(with_boxes("a#b", 200.0, 1));
    view.run_layout_pass();
    for content in ["#ab", "##ab"] {
        view.render_rsx(&with_boxes(content, 200.0, 1)).unwrap();
        view.run_layout_pass();
        let arena = view.node_arena();
        let mut ids = Vec::new();
        let mut stack = vec![root(&view)];
        while let Some(key) = stack.pop() {
            ids.push(arena.get(key).unwrap().element.stable_id());
            stack.extend(arena.children_of(key));
        }
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "{content}");
    }
}

#[test]
fn the_caret_follows_text_on_every_line_of_a_box() {
    let content = "#bcdefghijklmnopqrstuvwxyz";
    let mut view = mount(with_boxes(content, 60.0, content.len()));
    view.run_layout_pass();
    let mut last = 0.0;
    for at in 1..content.len() {
        select(&mut view, at, at);
        let (_, y, _) = caret(&view).unwrap();
        assert!(y >= last, "caret went up at {at}: {last} to {y}");
        last = y;
    }
    assert!(last >= 40.0, "the text takes three lines, caret y={last}");
}

/// A point in the last quarter of a char, closer to the caret behind it.
fn point_in(view: &mut Viewport, at: usize) -> (f32, f32) {
    select(view, at, at);
    let (left, top, height) = caret(view).unwrap();
    select(view, at + 1, at + 1);
    let right = caret(view).unwrap().0;
    (left + (right - left) * 0.75, top + height * 0.5)
}

fn pointer_down(view: &mut Viewport, (x, y): (f32, f32)) {
    view.set_pointer_position_viewport(x, y);
    view.set_pointer_button_pressed(PointerButton::Left, true);
    view.dispatch_pointer_down_event(PointerButton::Left);
}

fn pointer_up(view: &mut Viewport) {
    view.set_pointer_button_pressed(PointerButton::Left, false);
    view.dispatch_pointer_up_event(PointerButton::Left);
    view.dispatch_click_event(PointerButton::Left);
}

fn selection(view: &Viewport) -> Option<(usize, usize)> {
    editor(view, |area| {
        area.selection_anchor_char.zip(area.selection_focus_char)
    })
}

#[test]
fn a_double_click_selects_the_word_under_the_pointer() {
    for (content, at, expected) in [
        ("foo bar, x", 6, (4, 7)),
        ("foo bar, x", 0, (0, 3)),
        ("foo   bar", 4, (3, 6)),
        ("ab\ncd ef", 4, (3, 5)),
    ] {
        let mut view = plain(content);
        let point = point_in(&mut view, at);
        pointer_down(&mut view, point);
        pointer_up(&mut view);
        assert_eq!(selection(&view), None, "{content} {at}");
        pointer_down(&mut view, point);
        assert_eq!(selection(&view), Some(expected), "{content} {at}");
        pointer_up(&mut view);
        assert_eq!(selection(&view), Some(expected), "{content} {at}");
    }
}

#[test]
fn a_double_click_on_an_empty_line_selects_nothing() {
    let mut view = plain("ab\n\ncd");
    select(&mut view, 3, 3);
    let (_, top, height) = caret(&view).unwrap();
    for _ in 0..2 {
        pointer_down(&mut view, (4.0, top + height * 0.5));
        pointer_up(&mut view);
    }
    assert_eq!((selection(&view), state(&view).1), (None, 3));
}

#[test]
fn a_click_behind_what_is_composed_goes_where_it_was() {
    let mut view = plain("hello world");
    let click = point_in(&mut view, 9);
    select(&mut view, 2, 2);
    view.dispatch_ime_preedit_event("i".into(), Some((1, 1)));
    view.run_layout_pass();
    let behind = caret(&view).unwrap().0;
    view.dispatch_ime_preedit_event(String::new(), None);
    view.run_layout_pass();
    let moved = behind - caret(&view).unwrap().0;
    view.dispatch_ime_preedit_event("i".into(), Some((1, 1)));
    view.run_layout_pass();

    // The caret goes behind the "r", which the "i" has moved.
    pointer_down(&mut view, (click.0 + moved, click.1));
    assert_eq!(state(&view), ("heillo world".to_string(), 11));
}

#[test]
fn dragging_after_a_double_click_selects_whole_words() {
    let mut view = plain("one two three");
    let [one, two, three] = [1, 5, 9].map(|at| point_in(&mut view, at));
    pointer_down(&mut view, two);
    pointer_up(&mut view);
    pointer_down(&mut view, two);
    for (point, expected) in [(three, (4, 13)), (two, (4, 7)), (one, (7, 0))] {
        view.set_pointer_position_viewport(point.0, point.1);
        view.dispatch_pointer_move_event();
        assert_eq!(selection(&view), Some(expected));
    }
    pointer_up(&mut view);

    // The next drag goes by char again.
    pointer_down(&mut view, three);
    view.set_pointer_position_viewport(one.0, one.1);
    view.dispatch_pointer_move_event();
    assert_eq!(selection(&view), Some((10, 2)));
}

#[test]
fn a_press_has_the_count_of_its_click() {
    let counts = Rc::new(RefCell::new(Vec::new()));
    let (down, click) = (counts.clone(), counts.clone());
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(100.0), height: Length::px(40.0) }}
            on_pointer_down={move |e: &mut PointerDownEvent| down.borrow_mut().push(e.click_count)}
            on_click={move |e: &mut ClickEvent| click.borrow_mut().push(e.click_count)}
        />
    });
    view.run_layout_pass();
    for x in [10.0, 10.0, 60.0] {
        pointer_down(&mut view, (x, 10.0));
        pointer_up(&mut view);
    }
    assert_eq!(*counts.borrow(), [1, 1, 2, 2, 1, 1]);
}
