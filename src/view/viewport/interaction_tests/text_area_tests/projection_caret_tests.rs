//! The caret next to and inside of what is shown in place of text.

use super::*;
use crate::style::Padding;

const TAG: usize = 4;

fn tag() -> RsxNode {
    rsx! {
        <Host style={{ padding: Padding::uniform(Length::Zero).x(Length::px(8.0)) }}>
            <Text>A long tag</Text>
        </Host>
    }
}

/// Shows every `#` and the three chars after it as one tag, with a text that
/// is not that of the content.
fn tags(content: &str) -> Viewport {
    let content = content.to_string();
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(230.0) }}>
            <TextArea content={content} on_render={|render: &mut TextAreaRenderString| {
                let chars: Vec<char> = render.content().chars().collect();
                for at in 0..chars.len() {
                    if chars[at] == '#' && at + TAG <= chars.len() {
                        render.atom(at..at + TAG, tag());
                    }
                }
            }} />
        </Host>
    });
    view.default_shortcut = DefaultShortcut::apple();
    view.run_layout_pass();
    view
}

/// The chars the caret stops at until a key has no more effect. It stops twice
/// where a line wraps, at the end of one and the start of the next.
fn visits(view: &mut Viewport, from: usize, key: Key, modifiers: Modifiers) -> Vec<usize> {
    select(view, from, from);
    let mut visited = vec![from];
    loop {
        let before = (state(view).1, caret(view));
        press(view, key, modifiers);
        let at = state(view).1;
        if before == (at, caret(view)) {
            return visited;
        }
        if visited.last() != Some(&at) {
            visited.push(at);
        }
    }
}

#[test]
fn the_caret_goes_over_an_atom_in_one_step() {
    // One at the start, two next to each other, and one at the end.
    let content = "#123a#456#789b #012";
    let mut view = tags(content);
    let stops = [0, 4, 5, 9, 13, 14, 15, 19];
    let back: Vec<usize> = stops.iter().rev().copied().collect();
    let shift = Modifiers::SHIFT;
    for modifiers in [Modifiers::empty(), shift] {
        assert_eq!(visits(&mut view, 0, Key::ArrowRight, modifiers), stops);
        assert_eq!(visits(&mut view, 19, Key::ArrowLeft, modifiers), back);
    }
    for modifiers in [Modifiers::ALT, Modifiers::ALT | shift] {
        for (from, key) in [(0, Key::ArrowRight), (19, Key::ArrowLeft)] {
            let visited = visits(&mut view, from, key, modifiers);
            assert_eq!(visited.last(), Some(&(19 - from)));
            assert!(visited.iter().all(|at| stops.contains(at)), "{visited:?}");
        }
    }
    // The caret is drawn on the side of the tag it is on.
    let mut last = -1.0;
    for at in [0, 4, 5] {
        select(&mut view, at, at);
        let (x, _, _) = caret(&view).unwrap();
        assert!(x > last, "caret at {at}: {last} to {x}");
        last = x;
    }
}

#[test]
fn an_atom_is_deleted_as_a_whole() {
    for (from, key, modifiers) in [
        (6, Key::Backspace, Modifiers::empty()),
        (2, Key::Delete, Modifiers::empty()),
        (6, Key::Backspace, Modifiers::ALT),
        (2, Key::Delete, Modifiers::ALT),
    ] {
        let mut view = tags("ab#123cd");
        select(&mut view, from, from);
        press(&mut view, key, modifiers);
        assert_eq!(state(&view), ("abcd".into(), 2), "{key:?} {modifiers:?}");
    }

    // Before the next layout too, and undone apart from the text around it.
    let mut view = tags("ab#123cd");
    select(&mut view, 7, 7);
    for _ in 0..3 {
        view.dispatch_platform_key_event(&PlatformKeyEvent {
            key: Key::Backspace,
            characters: None,
            modifiers: Modifiers::empty(),
            pressed: true,
            repeat: false,
            is_composing: false,
            timestamp: crate::time::Instant::now(),
        });
    }
    assert_eq!(state(&view), ("ad".into(), 1));
    for undone in ["abd", "ab#123d", "ab#123cd"] {
        press(&mut view, Key::KeyZ, Modifiers::META);
        assert_eq!(state(&view).0, undone);
    }
}

#[test]
fn the_pointer_and_the_line_keys_stop_at_the_sides_of_an_atom() {
    let mut view = tags("a#123b\nccccccccc");
    let [left, right] = [1, 5].map(|at| {
        select(&mut view, at, at);
        caret(&view).unwrap()
    });
    let y = left.1 + left.2 * 0.5;
    for (part, expected) in [(0.1, 1), (0.4, 1), (0.6, 5), (0.9, 5)] {
        let x = left.0 + (right.0 - left.0) * part;
        pointer_down(&mut view, (x, y));
        pointer_up(&mut view);
        view.run_layout_pass();
        assert_eq!(state(&view).1, expected, "clicked at {part}");
        assert_eq!(caret(&view), Some([left, right][expected / 5]));
    }
    for at in 7..=16 {
        select(&mut view, at, at);
        press(&mut view, Key::ArrowUp, Modifiers::empty());
        assert!([0, 1, 5, 6].contains(&state(&view).1), "up from {at}");
    }

    let middle = ((left.0 + right.0) * 0.5, y);
    for _ in 0..2 {
        pointer_down(&mut view, middle);
        pointer_up(&mut view);
    }
    assert_eq!(selection(&view), Some((1, 5)));
}

#[test]
fn the_caret_is_never_left_inside_an_atom() {
    let mut view = tags("a123b");
    select(&mut view, 1, 1);
    enter(&mut view, "#");
    assert_eq!(state(&view), ("a#123b".into(), 5));

    // Set by the app.
    select(&mut view, 3, 3);
    assert_eq!(state(&view).1, 5);
    select(&mut view, 0, 3);
    assert_eq!(selection(&view), Some((0, 5)));
    select(&mut view, 6, 3);
    assert_eq!(selection(&view), Some((6, 1)));
}

#[test]
fn what_is_composed_next_to_an_atom_shows_next_to_it() {
    // An atom is one character of three bytes in the line.
    for (content, at, expected) in [
        ("#123", 0, 0),
        ("a#123b", 1, 1),
        ("#123#456", 4, 3),
        ("#123", 4, 3),
        ("a\n#123b", 2, 2),
    ] {
        let mut view = tags(content);
        select(&mut view, at, at);
        view.dispatch_ime_preedit_event("ㄋ".into(), Some((0, 3)));
        view.run_layout_pass();
        let arena = view.node_arena();
        let shown = editor(&view, |area| {
            let package = area.unified_inline_ifc_render_package(arena).unwrap();
            package.ifc.backing_text().to_string()
        });
        assert_eq!(
            shown.find('ㄋ'),
            Some(expected),
            "{content:?} at {at}: {shown:?}"
        );
        view.dispatch_ime_commit_event("ㄋ".into());
        assert_eq!(state(&view).1, at + 1);
        assert!(state(&view).0.chars().nth(at) == Some('ㄋ'));
    }
}

#[test]
fn the_pointer_and_the_line_keys_find_the_text_in_a_box() {
    // The box has padding, and its chars are not equally wide.
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(230.0) }}>
            <TextArea content={"a iiiWWWiii b\nccccccccccccccccc"}
                on_render={|render: &mut TextAreaRenderString| {
                    let padding = Padding::uniform(Length::Zero).x(Length::px(8.0));
                    render.range(2..11).style(style! { padding });
                }} />
        </Host>
    });
    view.run_layout_pass();
    let stops: Vec<_> = (0..=13)
        .map(|at| {
            select(&mut view, at, at);
            caret(&view).unwrap()
        })
        .collect();
    for (at, &(x, top, height)) in stops.iter().enumerate() {
        // Another place first, or two of these are a double click.
        for y in [top + height * 1.5, top + height * 0.5] {
            pointer_down(&mut view, (x, y));
            pointer_up(&mut view);
        }
        view.run_layout_pass();
        assert_eq!(state(&view).1, at, "clicked where the caret at {at} is");
    }
    for at in 14..=31 {
        select(&mut view, at, at);
        let (x, _, _) = caret(&view).unwrap();
        press(&mut view, Key::ArrowUp, Modifiers::empty());
        let distance = |stop: &(f32, f32, f32)| (stop.0 - x).abs();
        let nearest = stops.iter().map(distance).fold(f32::INFINITY, f32::min);
        let found = distance(&caret(&view).unwrap());
        assert!(
            found <= nearest + 0.01,
            "up from {at}: {found}, not {nearest}"
        );
    }
}

#[test]
fn a_projection_shows_its_text_and_takes_clicks() {
    let clicks = Rc::new(Cell::new(0));
    let counted = clicks.clone();
    let mut view = mount(rsx! {
        <Host style={{ width: Length::px(230.0) }}>
            <TextArea content={"ab link cd"} on_render={move |render: &mut TextAreaRenderString| {
                let counted = counted.clone();
                render
                    .range(3..7)
                    .style(style! { padding: Padding::uniform(Length::px(4.0)) })
                    .on_click(move |_: &mut ClickEvent| counted.set(counted.get() + 1));
            }} />
        </Host>
    });
    view.run_layout_pass();
    let shown = |view: &Viewport| {
        let arena = view.node_arena();
        let mut stack = vec![root(view)];
        let mut texts = Vec::new();
        while let Some(key) = stack.pop() {
            stack.extend(arena.children_of(key));
            let node = arena.get(key).unwrap();
            if let Some(text) = node
                .element
                .as_any()
                .downcast_ref::<crate::view::base_component::Text>()
            {
                texts.push(text.content().to_string());
            }
        }
        texts
    };
    assert_eq!(shown(&view), ["link"]);

    for (at, expected) in [(5, 1), (1, 1)] {
        select(&mut view, at, at);
        let (x, y, height) = caret(&view).unwrap();
        pointer_down(&mut view, (x + 1.0, y + height * 0.5));
        pointer_up(&mut view);
        view.dispatch_click_event(crate::ui::PointerButton::Left);
        assert_eq!(clicks.get(), expected, "at {at}");
    }

    // It is edited as text, and what is typed in it shows in it.
    select(&mut view, 5, 5);
    enter(&mut view, "x");
    assert_eq!(state(&view), ("ab lixnk cd".into(), 6));
    assert_eq!(shown(&view), ["lixn"]);
}
