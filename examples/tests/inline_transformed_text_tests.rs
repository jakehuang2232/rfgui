//! A text with a transform in a line of an element shows where the transform
//! puts it, whether it has it from the start or gets it later.
use rfgui::style::{Color, Layout, Length, Padding, Transform, Translate};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Text, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [200, 100];

fn red(x: Option<f32>) -> RsxNode {
    let transform = x.map_or_else(Transform::default, |x| {
        Transform::new([Translate::xy(Length::px(x), Length::Zero)])
    });
    rsx! { <Text style={{ color: Color::rgb(255, 0, 0), transform: transform }}>{"b"}</Text> }
}

/// The text is the only child of a box in a row.
fn in_a_box(x: Option<f32>, top: f32) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(100.0),
            height: Length::px(50.0),
            padding: Padding::new().top(Length::px(top)),
            layout: Layout::flex().row(),
        }}>
            <Element style={{ width: Length::px(10.0) }}>{red(x)}</Element>
        </Element>
    }
}

/// The text is in a span with other text, wide enough for it to move in.
fn in_a_span(x: Option<f32>, top: f32) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(200.0),
            height: Length::px(50.0),
            padding: Padding::new().top(Length::px(top)),
        }}>
            <Text>{"before "}</Text>
            <Element>
                <Text>{"in "}</Text>
                {red(x)}
                <Text>{"\u{a0}".repeat(20)}</Text>
            </Element>
        </Element>
    }
}

/// The bounds of the red pixels, as left, top, right and bottom.
fn red_bounds(pixels: &[u8]) -> Option<[u32; 4]> {
    let mut found: Option<[u32; 4]> = None;
    for (index, p) in pixels.chunks_exact(4).enumerate() {
        if p[3] > 40 && p[0] > p[2] {
            let (x, y) = (index as u32 % SIZE[0], index as u32 / SIZE[0]);
            let [l, t, r, b] = found.unwrap_or([x, y, x, y]);
            found = Some([l.min(x), t.min(y), r.max(x), b.max(y)]);
        }
    }
    found
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn transformed_text_in_a_line_shows_where_it_is_moved() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let render = |viewport: &mut Viewport, tree: RsxNode| -> Result<[u32; 4], String> {
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let frame = viewport.render_rsx_offscreen_for_test(
            &tree,
            device,
            queue,
            SIZE,
            1.0,
            Instant::now(),
        )?;
        red_bounds(&gpu.read(&frame.texture, SIZE)?).ok_or_else(|| "no red text".into())
    };
    for (name, scene) in [
        ("box", in_a_box as fn(Option<f32>, f32) -> RsxNode),
        ("span", in_a_span),
    ] {
        let still = render(&mut Viewport::new(), scene(None, 0.0))?;
        let expect = |x: u32, y: u32| [still[0] + x, still[1] + y, still[2] + x, still[3] + y];
        // One viewport starts with the transform. The other gets it later,
        // moves the line, loses the transform and gets it again.
        let first = render(&mut Viewport::new(), scene(Some(30.0), 0.0));
        assert_eq!(first, Ok(expect(30, 0)), "{name}, from the start");
        let mut viewport = Viewport::new();
        for (step, (x, top)) in [
            (None, 0.0),
            (Some(30.0), 0.0),
            (Some(30.0), 10.0),
            (None, 10.0),
            (Some(20.0), 10.0),
        ]
        .into_iter()
        .enumerate()
        {
            let painted = render(&mut viewport, scene(x, top));
            let expected = expect(x.unwrap_or_default() as u32, top as u32);
            assert_eq!(painted, Ok(expected), "{name}, step {step}");
        }
    }
    Ok(())
}
