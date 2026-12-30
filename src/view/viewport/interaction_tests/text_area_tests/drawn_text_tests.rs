//! What a text area draws of a text that is longer than what shows.

use super::*;
use crate::style::{ScrollDirection, Transform, Translate};

const VIEW: f32 = 120.0;

#[derive(Clone, Copy, Debug)]
enum Scroller {
    TextArea,
    /// Two elements around it.
    Around,
}

fn long_text(scroller: Scroller, on_render: fn(&mut TextAreaRenderString)) -> Viewport {
    let content = vec!["#ab cd"; 400].join("\n");
    let mut view = mount(match scroller {
        Scroller::TextArea => rsx! {
            <TextArea
                content={content}
                on_render={on_render}
                style={{ width: Length::px(200.0), height: Length::px(VIEW) }}
            />
        },
        Scroller::Around => rsx! {
            <Host style={{
                width: Length::px(200.0),
                height: Length::px(VIEW),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <Host><TextArea content={content} on_render={on_render} /></Host>
            </Host>
        },
    });
    view.run_layout_pass();
    view
}

/// Scrolls the text to `y`, in whichever of them does.
fn scroll_to(view: &mut Viewport, y: f32) {
    let scroller = root(view);
    view.scene
        .node_arena
        .with_element_taken(scroller, |element, _| {
            element.set_scroll_offset((0.0, y));
        });
    view.run_layout_pass();
    let scroller = view.node_arena().get(scroller).unwrap();
    assert_eq!(scroller.element.get_scroll_offset(), (0.0, y));
}

/// Between which heights of the window its text is drawn.
fn drawn_in_view(view: &Viewport, scroll: f32, scroller: Scroller) -> std::ops::Range<f32> {
    let drawn = editor(view, |area| area.drawn_heights(view.node_arena()));
    match scroller {
        Scroller::TextArea => drawn,
        // It is placed as if nothing scrolled.
        Scroller::Around => drawn.start - scroll..drawn.end - scroll,
    }
}

#[test]
fn only_the_text_near_what_shows_is_drawn() {
    for scroller in [Scroller::TextArea, Scroller::Around] {
        let mut view = long_text(scroller, |_| {});
        for y in [0.0, 30.0, 100.0, 105.0, 1005.0, 2505.0, 2400.0, 7880.0] {
            scroll_to(&mut view, y);
            let drawn = drawn_in_view(&view, y, scroller);
            let shows = drawn.start <= 1.0 && drawn.end >= VIEW - 1.0;
            assert!(shows, "{scroller:?} at {y}: {drawn:?}");
            let height = drawn.end - drawn.start;
            assert!(height < VIEW * 5.0, "{scroller:?} at {y}: {drawn:?}");
        }
    }
}

#[test]
fn only_projections_that_may_show_are_drawn() {
    for scroller in [Scroller::TextArea, Scroller::Around] {
        let mut view = long_text(scroller, |render| {
            render
                .range(0..3)
                .style(style! { padding: crate::style::Padding::uniform(Length::Zero) });
            render
                .range(1400..1403)
                .style(style! { padding: crate::style::Padding::uniform(Length::Zero) });
            // Moved from where it is in the text.
            render.atom(
                2100..2103,
                rsx! {
                    <Host style={{
                        transform: Transform::new([Translate::x(Length::px(5.0))]),
                    }}><Text>x</Text></Host>
                },
            );
        });
        let left_out =
            |view: &Viewport| editor(view, |area| area.left_out_children(view.node_arena()));
        assert_eq!(left_out(&view), [false, true, false], "{scroller:?}");
        scroll_to(&mut view, 200.0 * 20.0 - 50.0);
        assert_eq!(left_out(&view), [true, false, false], "{scroller:?}");
    }
}

#[test]
fn a_transform_on_a_span_around_it_leaves_nothing_out() {
    let content = vec!["ab cd"; 400].join("\n");
    let page = |by: Option<f32>| {
        let transform = by.map_or_else(Transform::default, |by| {
            Transform::new([Translate::xy(Length::Zero, Length::px(by))])
        });
        let content = content.clone();
        rsx! {
            <Host style={{
                width: Length::px(200.0),
                height: Length::px(VIEW),
                scroll_direction: ScrollDirection::Vertical,
            }}>
                <Host style={{ transform: transform }}><TextArea content={content} /></Host>
            </Host>
        }
    };
    let mut view = mount(page(None));
    let height = |view: &Viewport| {
        let drawn = editor(view, |area| area.drawn_heights(view.node_arena()));
        drawn.end - drawn.start
    };
    view.run_layout_pass();
    assert!(height(&view) < VIEW * 5.0);
    view.render_rsx(&page(Some(-3000.0))).unwrap();
    view.run_layout_pass();
    assert!(height(&view) > 3000.0 + VIEW);
}
