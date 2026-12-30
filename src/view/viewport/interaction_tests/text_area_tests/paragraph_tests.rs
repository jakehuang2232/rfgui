//! What an edit lays out again, and what it leaves as it was.

use super::*;

/// Shows a word that starts with `#` as an atom, one with `*` as a box, one
/// with `_` in another look, and what is from `[` to `]` in one that goes over
/// line breaks.
fn styled(content: &str) -> Viewport {
    let content = content.to_string();
    let mut view = mount(rsx! {
        <TextArea content={content} on_render={|render: &mut TextAreaRenderString| {
            let mut from = None;
            for (at, ch) in render.content().to_string().chars().enumerate() {
                match ch {
                    '[' => from = Some(at),
                    ']' => {
                        if let Some(from) = from.take() {
                            render.range(from..at + 1).style(crate::style! {
                                padding: crate::style::Padding::uniform(Length::px(3.0)),
                            });
                        }
                    }
                    _ => {}
                }
            }
            let mut at = 0;
            let words: Vec<(usize, String)> = render
                .content()
                .split([' ', '\n'])
                .map(|word| {
                    let start = at;
                    at += word.chars().count() + 1;
                    (start, word.to_string())
                })
                .collect();
            for (start, word) in words {
                let range = start..start + word.chars().count();
                match word.chars().next() {
                    Some('#') => render.atom(range, rsx! { <Host><Text>{word}</Text></Host> }),
                    Some('*') => {
                        render
                            .range(range)
                            .style(crate::style! { width: Length::px(30.0) });
                    }
                    Some('_') => {
                        render.range(range).style(crate::style! {
                            padding: crate::style::Padding::uniform(Length::px(2.0)),
                        });
                    }
                    _ => {}
                }
            }
        }} />
    });
    view.set_size(200, 400);
    view.run_layout_pass();
    view
}

/// What is laid out, as it is and as it would be without anything to reuse.
fn layouts(view: &Viewport) -> [Vec<String>; 2] {
    editor(view, |area| {
        let arena = view.node_arena();
        let kept = area.unified_inline_ifc_render_package(arena);
        let fresh = area.fresh_unified_package(arena);
        [
            kept.map(|kept| kept.describe()),
            fresh.map(|fresh| fresh.describe()),
        ]
        .map(Option::unwrap_or_default)
    })
}

fn laid_out(view: &Viewport) -> usize {
    editor(view, |area| area.laid_out_paragraph_count())
}

#[test]
fn what_is_kept_is_what_would_be_laid_out_again() {
    let content =
        "one #two *three\n\n[_four\n]five\n\u{5e9}\u{5dc} six\n#seven\n\neight nine ten eleven";
    let mut view = styled(content);
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |n: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random as usize % n
    };
    for step in 0..200 {
        let len = state(&view).0.chars().count();
        let at = below(len + 1);
        let to = if below(3) == 0 { below(len + 1) } else { at };
        select(&mut view, at, to);
        match below(8) {
            0 => press(&mut view, Key::Enter, Modifiers::empty()),
            1 => press(&mut view, Key::Backspace, Modifiers::empty()),
            2 => {
                view.dispatch_ime_preedit_event("\u{3105}ab".into(), Some((3, 3)));
                view.run_layout_pass();
            }
            3 => {
                view.set_size([90, 200, 320][below(3)], 400);
                view.run_layout_pass();
            }
            _ => {
                let texts = [
                    " #tag ",
                    "*box",
                    " _x\n",
                    "word ",
                    "\n\n",
                    "[",
                    "x\n\ny]",
                    "\u{4e2d}\u{6587}",
                ];
                enter(&mut view, texts[below(texts.len())]);
            }
        }
        let [kept, fresh] = layouts(&view);
        assert_eq!(kept, fresh, "step {step}: {:?}", state(&view));
        view.dispatch_ime_preedit_event(String::new(), None);
        view.run_layout_pass();
    }
}

#[test]
fn an_edit_lays_out_only_the_paragraphs_it_is_in() {
    let mut view = styled("one\n#two two\n\nthree\n_four\nfive");
    let mut edit = |at: usize, to: usize, text: &str| {
        select(&mut view, at, to);
        let before = laid_out(&view);
        enter(&mut view, text);
        laid_out(&view) - before
    };
    assert_eq!(edit(3, 3, "x"), 1);
    // The paragraph ends up in two.
    assert_eq!(edit(2, 2, "\n"), 2);
    // The first two become one.
    assert_eq!(edit(2, 3, ""), 0, "nothing was entered");
    assert_eq!(edit(2, 3, "y"), 1);

    let before = laid_out(&view);
    select(&mut view, 0, 7);
    press(&mut view, Key::ArrowDown, Modifiers::empty());
    assert_eq!(laid_out(&view), before, "the caret changes no text");
}

#[test]
fn a_paragraph_runs_in_the_direction_of_its_own_text() {
    let mut view = plain("abc\n\u{5e9}\u{5dc} de");
    let mut x_of = |at: usize| {
        select(&mut view, at, at);
        caret(&view).unwrap().0
    };
    assert!(x_of(0) < x_of(3));
    // The Hebrew comes first, so it is on the right of what follows.
    assert!(x_of(4) > x_of(8));
}

#[test]
fn the_caret_leaves_what_was_composed_over_a_selection() {
    let mut view = plain("ab\ncd");
    select(&mut view, 3, 5);
    view.dispatch_ime_preedit_event("\u{3105}".into(), Some((3, 3)));
    view.run_layout_pass();
    // The keys come before the next layout, which shows the selection again.
    view.dispatch_ime_preedit_event(String::new(), None);
    let mut left = || {
        view.dispatch_platform_key_event(&PlatformKeyEvent {
            key: Key::ArrowLeft,
            characters: None,
            modifiers: Modifiers::empty(),
            pressed: true,
            repeat: false,
            is_composing: false,
            timestamp: crate::time::Instant::now(),
        });
        state(&view).1
    };
    assert_eq!([left(), left()], [3, 2]);
}
