use super::*;

#[derive(Clone, Copy, Debug)]
struct Case {
    /// Of the element around the trigger, and of the trigger in it.
    outer: f32,
    trigger: f32,
    /// Of the element around the popup.
    row: f32,
    scroll: f32,
}

/// A trigger in a scroller, and next to it a row whose popup hangs from it.
fn tree(case: Case) -> RsxNode {
    let at = |x: f32, y: f32| Position::absolute().left(Length::px(x)).top(Length::px(y));
    rsx! {
        <HostElement style={{ width: Length::px(400.0), height: Length::px(400.0) }}>
            <HostElement style={{
                position: at(case.outer, 0.0),
                width: Length::px(100.0),
                height: Length::px(100.0),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <HostElement style={{ width: Length::px(50.0), height: Length::px(300.0) }}>
                    <HostElement anchor="trigger" style={{
                        position: at(case.trigger, 40.0),
                        width: Length::px(10.0),
                        height: Length::px(10.0),
                    }} />
                </HostElement>
            </HostElement>
            <HostElement style={{
                position: at(200.0, case.row),
                width: Length::px(50.0),
                height: Length::px(20.0),
            }}>
                <HostElement style={{
                    position: at(5.0, 6.0).anchor("trigger"),
                    width: Length::px(30.0),
                    height: Length::px(30.0),
                }} />
            </HostElement>
        </HostElement>
    }
}

fn popup_after(viewport: &mut Viewport, case: Case) -> (f32, f32) {
    viewport.render_rsx(&tree(case)).expect("frame");
    run_layout_for_test(viewport, 400.0, 400.0);
    let arena = &viewport.scene.node_arena;
    let root = viewport.scene.ui_root_keys[0];
    let [scroller, row] = arena.children_of(root)[..] else {
        panic!("two children");
    };
    let popup = arena.children_of(row)[0];
    let id = arena.get(scroller).unwrap().element.stable_id();
    crate::view::viewport::dispatch::set_scroll_offset_by_id(arena, root, id, (0.0, case.scroll));
    run_layout_for_test(viewport, 400.0, 400.0);
    let popup = viewport.scene.node_arena.get(popup).unwrap();
    let popup = popup.element.box_model_snapshot();
    (popup.x, popup.y)
}

#[test]
fn a_popup_stays_at_its_anchor_when_only_one_of_them_changes() {
    let start = Case {
        outer: 20.0,
        trigger: 7.0,
        row: 10.0,
        scroll: 0.0,
    };
    let cases = [
        Case { row: 90.0, ..start },
        Case {
            trigger: 12.0,
            ..start
        },
        Case {
            outer: 33.0,
            ..start
        },
        Case {
            scroll: 25.0,
            ..start
        },
        Case {
            row: 90.0,
            scroll: 25.0,
            ..start
        },
        start,
    ];
    let mut failures = Vec::new();
    let mut viewport = Viewport::without_frames_for_test();
    popup_after(&mut viewport, start);
    for case in cases {
        let actual = popup_after(&mut viewport, case);
        let expected = (case.outer + case.trigger + 5.0, 46.0 - case.scroll);
        if actual != expected {
            failures.push(format!("{case:?}: {actual:?} instead of {expected:?}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Rows of the same names: a positioned trigger, a box in the flow that holds
/// what hangs from it, and what hangs from that box.
fn rows(layout: Layout, triggers: [f32; 2], top: f32) -> RsxNode {
    let hung = |name: &'static str| {
        rsx! {
            <HostElement style={{
                position: Position::absolute()
                    .anchor(name)
                    .left(Length::px(3.0))
                    .top(Length::px(top))
                    .clip(ClipMode::Viewport),
                width: Length::px(5.0),
                height: Length::px(5.0),
            }} />
        }
    };
    let rows = triggers.map(|x| {
        rsx! {
            <HostElement style={{ width: Length::px(300.0), height: Length::px(100.0), layout: layout }}>
                <HostElement anchor="trigger" style={{
                    position: Position::absolute().left(Length::px(x)).top(Length::px(7.0)),
                    width: Length::px(20.0),
                    height: Length::px(10.0),
                }} />
                <HostElement anchor="box" style={{ width: Length::px(60.0), height: Length::px(40.0) }}>
                    {hung("trigger")}
                </HostElement>
                {hung("box")}
                <HostElement anchor="box" style={{ width: Length::px(60.0), height: Length::px(40.0) }} />
            </HostElement>
        }
    });
    rsx! {
        <HostElement style={{ width: Length::px(400.0), height: Length::px(400.0), layout: Layout::flow().column().no_wrap() }}>
            {rows.to_vec()}
        </HostElement>
    }
}

#[test]
fn a_popup_hangs_from_the_last_anchor_of_that_name_before_it() {
    let mut failures = Vec::new();
    let layouts: [Layout; 4] = [
        Layout::flex().row().into(),
        Layout::flex().column().into(),
        Layout::flow().row().no_wrap().into(),
        Layout::flow().column().no_wrap().into(),
    ];
    for layout in layouts {
        let mut viewport = Viewport::without_frames_for_test();
        // Each but the first changes only the popups or only one trigger.
        for (triggers, top) in [
            ([80.0, 90.0], 4.0),
            ([80.0, 90.0], 9.0),
            ([110.0, 90.0], 9.0),
            ([110.0, 70.0], 9.0),
        ] {
            viewport
                .render_rsx(&rows(layout, triggers, top))
                .expect("frame");
            run_layout_for_test(&mut viewport, 400.0, 400.0);
            let arena = &viewport.scene.node_arena;
            let at = |key| {
                let bounds = arena.get(key).unwrap().element.box_model_snapshot();
                [bounds.x, bounds.y]
            };
            for row in arena.children_of(viewport.scene.ui_root_keys[0]) {
                let row = arena.children_of(row);
                let hung = [(arena.children_of(row[1])[0], row[0]), (row[2], row[1])];
                for (popup, anchor) in hung.map(|(popup, anchor)| (at(popup), at(anchor))) {
                    let expected = [anchor[0] + 3.0, anchor[1] + top];
                    if popup != expected {
                        failures.push(format!(
                            "{layout:?} {triggers:?} {top}: {popup:?} instead of {expected:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
