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
