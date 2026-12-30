//! Ranges and atoms that hold line breaks.

use super::*;
use crate::style::Padding;
use crate::ui::{ClickEvent, PointerEnterEvent, PointerLeaveEvent, Rect};

#[derive(Clone, Copy, Debug)]
enum Show {
    /// All of the text in the look of the text area.
    Plain,
    Range,
    /// With padding.
    Padded,
    /// With a width.
    Box,
    Atom,
}

/// Shows what is from `[` to `]` in another way.
fn mounted(content: &str, show: Show) -> Viewport {
    let content = content.to_string();
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(200.0) }}>
            <TextArea content={content} on_render={move |render: &mut TextAreaRenderString| {
                let at = |mark| render.content().chars().position(|ch| ch == mark);
                let Some((start, end)) = at('[').zip(at(']')) else {
                    return;
                };
                let range = start..end + 1;
                match show {
                    Show::Plain => {}
                    Show::Range => {
                        render.range(range).style(style! {
                            padding: Padding::uniform(Length::Zero),
                        });
                    }
                    Show::Padded => {
                        render.range(range).style(crate::style! {
                            padding: Padding::uniform(Length::px(6.0)),
                        });
                    }
                    Show::Box => {
                        render.range(range).style(crate::style! { width: Length::px(60.0) });
                    }
                    Show::Atom => render.atom(range, rsx! { <Host><Text>tag</Text></Host> }),
                }
            }} />
        </Host>
    });
    view.default_shortcut = DefaultShortcut::apple();
    view.run_layout_pass();
    view
}

const CONTENTS: [&str; 5] = [
    "ab [cd\nef\n\ngh] ij\nkl",
    "[\nab \u{4e2d}\u{6587} wraps over the end of a line\n]\n",
    "a\n[b\n\n]",
    "[a\nb]c\n\nd",
    "a[\n\nb\n\n]c",
];

fn close(a: Option<(f32, f32, f32)>, b: Option<(f32, f32, f32)>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => [a.0 - b.0, a.1 - b.1, a.2 - b.2]
            .iter()
            .all(|difference| difference.abs() < 0.1),
        (None, None) => true,
        _ => false,
    }
}

/// Without a look of its own, a range has to be as the text would be alone.
#[test]
fn a_range_over_line_breaks_edits_like_plain_text() {
    for content in CONTENTS {
        let mut both = [Show::Plain, Show::Range].map(|show| mounted(content, show));
        let len = content.chars().count();
        let [plain, range] = both.each_ref().map(|view| {
            editor(view, |area| {
                let package = area.unified_inline_ifc_render_package(view.node_arena());
                package.unwrap().glyph_positions()
            })
        });
        assert_eq!(plain.len(), range.len());
        for (plain, range) in std::iter::zip(plain, range) {
            let distance = (plain[0] - range[0]).abs() + (plain[1] - range[1]).abs();
            assert!(distance < 0.1, "{content:?}: {plain:?} {range:?}");
        }

        let command = Modifiers::META;
        let keys = [
            (Key::ArrowLeft, Modifiers::empty()),
            (Key::ArrowRight, Modifiers::empty()),
            (Key::ArrowUp, Modifiers::empty()),
            (Key::ArrowDown, Modifiers::SHIFT),
            (Key::Home, Modifiers::empty()),
            (Key::End, Modifiers::SHIFT),
            (Key::ArrowLeft, command),
            (Key::ArrowRight, command),
            (Key::Tab, Modifiers::SHIFT),
        ];
        for at in 0..=len {
            for (key, modifiers) in keys {
                let after = both.each_mut().map(|view| {
                    select(view, at, at);
                    let before = caret(view);
                    press(view, key, modifiers);
                    (state(view), selection(view), before, caret(view))
                });
                let [plain, range] = &after;
                assert!(
                    plain.0 == range.0
                        && plain.1 == range.1
                        && close(plain.2, range.2)
                        && close(plain.3, range.3),
                    "{content:?} {at} {key:?} {modifiers:?}: {after:?}"
                );
            }
            // What is composed goes where the caret is.
            let composed = both.each_mut().map(|view| {
                select(view, at, at);
                view.dispatch_ime_preedit_event("\u{3105}x".into(), Some((3, 3)));
                view.run_layout_pass();
                let at = caret(view);
                view.dispatch_ime_preedit_event(String::new(), None);
                view.run_layout_pass();
                at
            });
            assert!(
                close(composed[0], composed[1]),
                "{content:?} {at}: {composed:?}"
            );
        }
        for y in (4..180).step_by(8) {
            for x in (2..200).step_by(14) {
                let clicked = both.each_mut().map(|view| {
                    pointer_down(view, (x as f32, y as f32));
                    pointer_up(view);
                    view.run_layout_pass();
                    (state(view).1, caret(view))
                });
                assert!(
                    clicked[0].0 == clicked[1].0 && close(clicked[0].1, clicked[1].1),
                    "{content:?} {x},{y}: {clicked:?}"
                );
            }
        }
    }

    let content = CONTENTS[0];
    for at in 1..content.len() {
        for key in [Key::Backspace, Key::Delete, Key::Enter] {
            let edited = [Show::Plain, Show::Range].map(|show| {
                let mut view = mounted(content, show);
                select(&mut view, at, at);
                press(&mut view, key, Modifiers::empty());
                (state(&view), caret(&view))
            });
            assert!(
                edited[0].0 == edited[1].0 && close(edited[0].1, edited[1].1),
                "{at} {key:?}: {edited:?}"
            );
        }
    }
}

#[test]
fn the_box_of_a_range_goes_on_over_line_breaks() {
    let boxes = |view: &Viewport| -> Vec<(Rect, bool, bool)> {
        editor(view, |area| {
            let package = area.unified_inline_ifc_render_package(view.node_arena());
            package.unwrap().projection_boxes()
        })
    };
    let content = "ab [cd\nef\n\ngh] ij";
    let plain = boxes(&mounted(content, Show::Range));
    let padded = boxes(&mounted(content, Show::Padded));
    // None on the empty line.
    let ends: Vec<_> = padded.iter().map(|&(_, start, end)| (start, end)).collect();
    assert_eq!(ends, [(true, false), (false, false), (false, true)]);
    for (index, (padded, plain)) in std::iter::zip(&padded, &plain).enumerate() {
        let wider = padded.0.width - plain.0.width;
        let expected = [6.0, 0.0, 6.0][index];
        assert!((wider - expected).abs() < 0.1, "line {index}: {wider}");
        assert_eq!(padded.0.x, plain.0.x, "line {index}");
        assert!((padded.0.height - plain.0.height - 12.0).abs() < 0.1);
    }

    // What is selected in it is on each of its lines.
    let view = mounted(content, Show::Range);
    let arena = view.node_arena();
    let shown = editor(&view, |area| {
        let (key, range) = (area.child_slots.iter().zip(&area.child_char_ranges))
            .zip(&area.children)
            .find(|((_, range), _)| range.start == 3)
            .map(|((_, range), &key)| (key, range.clone()))
            .unwrap();
        let frame = arena.children_of(key)[0];
        let text = arena.get(arena.children_of(frame)[0]).unwrap();
        let text: &crate::view::base_component::Text =
            text.element.as_any().downcast_ref().unwrap();
        // From behind the `c` to behind the `g`.
        assert_eq!(range, 3..14);
        text.local_selection_screen_rects(2, 9)
    });
    let tops: Vec<_> = shown.iter().map(|rect| rect.y).collect();
    assert_eq!(shown.len(), 3, "{shown:?}");
    assert!(tops[0] < tops[1] && tops[1] < tops[2], "{tops:?}");
}

#[test]
fn a_range_is_one_node_on_all_of_its_lines() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let [entered, left, clicked] = [log.clone(), log.clone(), log.clone()];
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(200.0) }}>
            <TextArea content={"one\ntwo\n\nthree".to_string()} on_render={move |render: &mut TextAreaRenderString| {
                let [entered, left, clicked] = [entered.clone(), left.clone(), clicked.clone()];
                render
                    .range(..)
                    .on_pointer_enter(move |_: &mut PointerEnterEvent<'_>| entered.borrow_mut().push("enter"))
                    .on_pointer_leave(move |_: &mut PointerLeaveEvent<'_>| left.borrow_mut().push("leave"))
                    .on_click(move |_: &mut ClickEvent<'_>| clicked.borrow_mut().push("click"));
            }} />
        </Host>
    });
    view.run_layout_pass();
    let points = [1, 5, 8, 11].map(|at| {
        select(&mut view, at, at);
        let (x, y, height) = caret(&view).unwrap();
        (x, y + height * 0.5)
    });
    let mut over = |(x, y): (f32, f32)| {
        view.set_pointer_position_viewport(x, y);
        view.dispatch_pointer_move_event();
        pointer_down(&mut view, (x, y));
        pointer_up(&mut view);
        view.run_layout_pass();
        std::mem::take(&mut *log.borrow_mut())
    };
    assert_eq!(over(points[0]), ["enter", "click"]);
    assert_eq!(over(points[1]), ["click"]);
    // There is nothing of it on the empty line.
    assert_eq!(over(points[2]), ["leave"]);
    assert_eq!(over(points[3]), ["enter", "click"]);
}

#[test]
fn an_atom_stands_for_the_line_breaks_in_it() {
    //         0  3     8   11  14
    let content = "ab [c\n  d\n]ef\n  gh";
    let (start, end) = (3, 11);
    let mut view = mounted(content, Show::Atom);
    let mut caret_at = |at: usize| {
        select(&mut view, at, at);
        caret(&view).unwrap()
    };
    let [before, after, next] = [start, end, 14].map(&mut caret_at);
    assert_eq!(before.1, after.1);
    assert!(before.0 < after.0 && after.1 < next.1);

    let empty = Modifiers::empty();
    for (from, key, modifiers, expected) in [
        (start, Key::ArrowRight, empty, end),
        (end, Key::ArrowLeft, empty, start),
        (end + 1, Key::Home, empty, 0),
        (1, Key::End, empty, 13),
        (end + 1, Key::Home, Modifiers::SHIFT, 0),
        (1, Key::End, Modifiers::SHIFT, 13),
        (end + 1, Key::ArrowLeft, Modifiers::META, 0),
        (1, Key::ArrowRight, Modifiers::META, 13),
        (1, Key::ArrowDown, empty, 16),
    ] {
        select(&mut view, from, from);
        press(&mut view, key, modifiers);
        assert_eq!(state(&view).1, expected, "{from} {key:?} {modifiers:?}");
    }

    select(&mut view, 0, content.len());
    press(&mut view, Key::Tab, Modifiers::SHIFT);
    assert_eq!(state(&view).0, "ab [c\n  d\n]ef\ngh");
    select(&mut view, end, end);
    press(&mut view, Key::Backspace, empty);
    assert_eq!(state(&view), ("ab ef\ngh".into(), start));
}

#[test]
fn the_lines_in_a_box_are_lines_to_the_keys_and_the_pointer() {
    //         0  3    8  10  15
    let mut view = mounted("ab [cde\n\nfgh] ij\nkl", Show::Box);
    let places: Vec<_> = (0..=19)
        .map(|at| {
            select(&mut view, at, at);
            caret(&view).unwrap()
        })
        .collect();
    for at in (4..=7).chain(8..=12) {
        // Far enough from the last one not to make a double click.
        pointer_down(&mut view, (190.0, 2.0));
        pointer_up(&mut view);
        let (x, y, height) = places[at];
        pointer_down(&mut view, (x, y + height * 0.5));
        pointer_up(&mut view);
        view.run_layout_pass();
        assert_eq!(state(&view).1, at);
        assert_eq!(caret(&view), Some(places[at]));
    }
    assert!(places[7].1 < places[8].1 && places[8].1 < places[9].1);

    for (from, key, expected) in [
        (5, Key::ArrowDown, 8),
        (8, Key::ArrowDown, 9),
        (10, Key::ArrowUp, 8),
        (8, Key::ArrowUp, 3),
        (10, Key::ArrowDown, 19),
        (14, Key::ArrowDown, 8),
        (6, Key::Home, 0),
        (6, Key::End, 7),
        (11, Key::Home, 9),
    ] {
        select(&mut view, from, from);
        press(&mut view, key, Modifiers::empty());
        assert_eq!(state(&view).1, expected, "{from} {key:?}");
    }
}

#[test]
fn what_was_composed_in_a_box_is_no_line_of_it() {
    let mut view = mounted("ab [cde]", Show::Box);
    select(&mut view, 5, 5);
    view.dispatch_ime_preedit_event("\u{3105}\u{3105}ab".into(), Some((3, 3)));
    view.run_layout_pass();
    // The key comes before the next layout.
    view.dispatch_ime_preedit_event(String::new(), None);
    press(&mut view, Key::ArrowDown, Modifiers::empty());
    assert_eq!(state(&view).1, 5);
}
