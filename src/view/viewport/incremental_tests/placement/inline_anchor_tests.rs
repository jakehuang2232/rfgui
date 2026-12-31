use super::*;
use crate::style::{Anchor, Collision, CollisionBoundary};

#[derive(Clone, Copy, Debug)]
struct Case {
    /// Whether the trigger and the popup are in a span of the line, or in the
    /// element that holds the line.
    in_span: bool,
    /// Of what comes before them in the line of each row.
    lead: [f32; 2],
    scroll: f32,
}

/// Two rows, each a line with a trigger and what hangs from it. The names are
/// the same in both.
fn tree(case: Case) -> RsxNode {
    let hung = |anchor: Anchor| {
        rsx! {
            <HostElement style={{
                position: Position::absolute().anchor(anchor).left(Length::px(3.0)).top(Length::px(4.0)),
                width: Length::px(5.0),
                height: Length::px(5.0),
            }} />
        }
    };
    let rows = case.lead.map(|lead| {
        let line = vec![
            rsx! { <HostElement style={{ width: Length::px(lead), height: Length::px(10.0) }} /> },
            rsx! {
                <HostElement anchor="trigger" style={{ width: Length::px(20.0), height: Length::px(10.0) }}>
                    {hung(Anchor::Ancestor(2))}
                </HostElement>
            },
            hung(Anchor::name("trigger")),
            hung(Anchor::Parent),
        ];
        let line = if case.in_span {
            vec![
                rsx! { <HostElement style={{ width: Length::px(30.0), height: Length::px(10.0) }} /> },
                rsx! { <HostElement anchor="span">{line}</HostElement> },
                hung(Anchor::name("span")),
            ]
        } else {
            line
        };
        rsx! { <HostElement style={{ width: Length::px(300.0), height: Length::px(150.0) }}>{line}</HostElement> }
    });
    rsx! {
        <HostElement style={{
            width: Length::px(400.0),
            height: Length::px(200.0),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
        }}>{rows.to_vec()}</HostElement>
    }
}

/// What hangs from something, with what it is placed at and what it should be.
fn check(viewport: &mut Viewport, case: Case) -> Vec<String> {
    viewport.render_rsx(&tree(case)).expect("frame");
    run_layout_for_test(viewport, 400.0, 200.0);
    let root = viewport.scene.ui_root_keys[0];
    let arena = &viewport.scene.node_arena;
    let id = arena.get(root).unwrap().element.stable_id();
    crate::view::viewport::dispatch::set_scroll_offset_by_id(arena, root, id, (0.0, case.scroll));
    run_layout_for_test(viewport, 400.0, 200.0);
    let arena = &viewport.scene.node_arena;
    let at = |key| {
        let bounds = arena.get(key).unwrap().element.box_model_snapshot();
        (bounds.x, bounds.y)
    };
    let mut failures = Vec::new();
    let mut expect = |what: &str, row: usize, hung, from| {
        let (actual, from) = (at(hung), at(from));
        let expected = (from.0 + 3.0, from.1 + 4.0);
        if (actual.0 - expected.0).abs() > 0.01 || (actual.1 - expected.1).abs() > 0.01 {
            failures.push(format!(
                "{case:?} row {row} {what}: {actual:?} instead of {expected:?}"
            ));
        }
    };
    for (index, &row) in arena.children_of(root).iter().enumerate() {
        let mut parent = row;
        if case.in_span {
            let line = arena.children_of(row);
            parent = line[1];
            expect("name of a span", index, line[2], parent);
        }
        let line = arena.children_of(parent);
        expect("name", index, line[2], line[1]);
        expect("parent", index, line[3], parent);
        expect("ancestor", index, arena.children_of(line[1])[0], parent);
    }
    failures
}

#[test]
fn a_popup_in_a_line_hangs_from_its_own_anchor() {
    let mut failures = Vec::new();
    for in_span in [false, true] {
        let mut viewport = Viewport::without_frames_for_test();
        for (lead, scroll) in [
            ([10.0, 40.0], 0.0),
            ([10.0, 60.0], 0.0),
            ([25.0, 60.0], 0.0),
            ([25.0, 60.0], 70.0),
            ([10.0, 40.0], 20.0),
        ] {
            let case = Case {
                in_span,
                lead,
                scroll,
            };
            failures.extend(check(&mut viewport, case));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A button in a line, and once it is open a popup in a layer over the whole
/// window.
fn button_with_popup(open: bool, lead: f32) -> RsxNode {
    let popup = open.then(|| {
        rsx! {
            <HostElement style={{
                position: Position::absolute()
                    .anchor(Anchor::Viewport)
                    .left(Length::Zero)
                    .top(Length::Zero)
                    .clip(ClipMode::Viewport),
                width: Length::vw(100.0),
                height: Length::vh(100.0),
            }}>
                <HostElement style={{
                    position: Position::absolute()
                        .anchor("button")
                        .bottom(Length::px(52.0))
                        .left(Length::px(-8.0))
                        .collision(Collision::FlipFit, CollisionBoundary::Viewport)
                        .clip(ClipMode::Viewport),
                    width: Length::px(60.0),
                    height: Length::px(40.0),
                }} />
            </HostElement>
        }
    });
    rsx! {
        <HostElement style={{ width: Length::px(400.0), height: Length::px(200.0), layout: Layout::flow().column().no_wrap() }}>
            <HostElement style={{ width: Length::px(100.0), height: Length::px(120.0) }} />
            <HostElement>
                <HostElement style={{ width: Length::px(lead), height: Length::px(10.0) }} />
                <HostElement anchor="button" style={{ width: Length::px(40.0), height: Length::px(20.0) }} />
                {popup}
            </HostElement>
        </HostElement>
    }
}

#[test]
fn a_popup_that_comes_later_in_a_layer_hangs_from_the_button_of_the_line() {
    let mut viewport = Viewport::without_frames_for_test();
    for (open, lead) in [
        (false, 100.0),
        (true, 100.0),
        (true, 150.0),
        (false, 150.0),
        (true, 90.0),
    ] {
        viewport
            .render_rsx(&button_with_popup(open, lead))
            .expect("frame");
        run_layout_for_test(&mut viewport, 400.0, 200.0);
        let arena = &viewport.scene.node_arena;
        let line = arena.children_of(arena.children_of(viewport.scene.ui_root_keys[0])[1]);
        let bounds = |key| arena.get(key).unwrap().element.box_model_snapshot();
        let button = bounds(line[1]);
        assert_eq!(line.len(), if open { 3 } else { 2 });
        if open {
            let popup = bounds(arena.children_of(line[2])[0]);
            let expected = (button.x - 8.0, button.y + button.height - 52.0 - 40.0);
            assert_eq!((popup.x, popup.y), expected, "{lead}");
        }
    }
}

/// A trigger out of the flow, ahead of a box in the line that holds its popup.
fn positioned_trigger(in_span: bool, x: f32, y: f32) -> RsxNode {
    let line = vec![
        rsx! {
            <HostElement anchor="trigger" style={{
                position: Position::absolute().left(Length::px(x)).top(Length::px(7.0)),
                width: Length::px(20.0),
                height: Length::px(10.0),
            }} />
        },
        rsx! {
            <HostElement style={{ width: Length::px(60.0), height: Length::px(40.0) }}>
                <HostElement style={{
                    position: Position::absolute()
                        .anchor("trigger")
                        .left(Length::px(3.0))
                        .top(Length::px(y))
                        .clip(ClipMode::Viewport),
                    width: Length::px(5.0),
                    height: Length::px(5.0),
                }} />
            </HostElement>
        },
    ];
    let line = if in_span {
        vec![
            rsx! { <HostElement style={{ width: Length::px(30.0), height: Length::px(10.0) }} /> },
            rsx! { <HostElement>{line}</HostElement> },
        ]
    } else {
        line
    };
    rsx! { <HostElement style={{ width: Length::px(300.0), height: Length::px(150.0) }}>{line}</HostElement> }
}

#[test]
fn a_popup_in_a_line_hangs_from_a_positioned_anchor_before_it() {
    let mut failures = Vec::new();
    for in_span in [false, true] {
        let mut viewport = Viewport::without_frames_for_test();
        // The last ones change only the popup and only the trigger.
        for (x, y) in [(80.0, 4.0), (80.0, 9.0), (110.0, 9.0)] {
            viewport
                .render_rsx(&positioned_trigger(in_span, x, y))
                .expect("frame");
            run_layout_for_test(&mut viewport, 400.0, 200.0);
            let arena = &viewport.scene.node_arena;
            let mut line = viewport.scene.ui_root_keys[0];
            if in_span {
                line = arena.children_of(line)[1];
            }
            let line = arena.children_of(line);
            let at = |key| {
                let bounds = arena.get(key).unwrap().element.box_model_snapshot();
                [bounds.x, bounds.y]
            };
            let (trigger, popup) = (at(line[0]), at(arena.children_of(line[1])[0]));
            let expected = [trigger[0] + 3.0, trigger[1] + y];
            if popup != expected {
                failures.push(format!(
                    "{in_span} {x} {y}: {popup:?} instead of {expected:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
