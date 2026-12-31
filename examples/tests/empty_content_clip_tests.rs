//! A box without a content box clips its children to nothing, as one with a
//! content box clips them to that, unless it lets them show with `overflow`.
use rfgui::platform::{PlatformPointerEvent, PlatformPointerEventKind};
use rfgui::style::{
    Border, BorderRadius, Color, Layout, Length, Overflow, Padding, Position, ScrollDirection,
};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Text, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [100, 100];

fn px(value: f32) -> Length {
    Length::px(value)
}

/// A box of 40 by 40 at (20, 20) around red content of 60 by 60.
#[derive(Clone)]
struct Scene {
    border: f32,
    padding: f32,
    size: Option<f32>,
    radius: f32,
    overflow: Overflow,
    scroll: ScrollDirection,
    layout: Layout,
    position: Option<Position>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            border: 20.0,
            padding: 0.0,
            size: Some(40.0),
            radius: 0.0,
            overflow: Overflow::Clip,
            scroll: ScrollDirection::None,
            layout: Layout::flow().column().into(),
            position: None,
        }
    }
}

impl Scene {
    fn tree(&self) -> RsxNode {
        rsx! {
            <Element style={{
                width: px(100.0),
                height: px(100.0),
                background: Color::rgb(255, 255, 255),
            }}>
                <Element style={{
                    position: Position::absolute().left(px(20.0)).top(px(20.0)),
                    width: self.size.map(px),
                    height: self.size.map(px),
                    layout: self.layout.clone(),
                    border: Border::uniform(Length::px(self.border), &Color::rgb(0, 0, 255)),
                    border_radius: BorderRadius::uniform(px(self.radius)),
                    padding: Padding::uniform(Length::px(self.padding)),
                    overflow: self.overflow,
                    scroll_direction: self.scroll,
                }}>
                    <Element style={{
                        position: self.position.clone(),
                        width: px(60.0),
                        height: px(60.0),
                        background: Color::rgb(255, 0, 0),
                    }} />
                </Element>
            </Element>
        }
    }
}

fn draw(gpu: &gpu::Gpu, view: &mut Viewport, tree: &RsxNode) -> Vec<u8> {
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let frame = view
        .render_rsx_offscreen_for_test(tree, device, queue, SIZE, 1.0, Instant::now())
        .unwrap();
    gpu.read(&frame.texture, SIZE).unwrap()
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_box_without_a_content_box_clips_to_nothing() {
    let gpu = gpu::Gpu::new().unwrap();
    let scene = Scene::default;
    let visible = Overflow::Visible;
    let padded = || Scene {
        border: 0.0,
        padding: 20.0,
        ..scene()
    };
    let at = |x, y| Position::absolute().left(px(x)).top(px(y));
    // Whether the content shows, at (45, 45) in the box and (70, 70) outside.
    #[rustfmt::skip]
    let steps: Vec<(&str, Scene, [bool; 2])> = vec![
        ("with room", Scene { border: 5.0, ..scene() }, [true, false]),
        ("all border", scene(), [false, false]),
        ("all border, shown", Scene { overflow: visible, ..scene() }, [true, true]),
        ("all padding", padded(), [false, false]),
        ("with room again", Scene { border: 5.0, ..scene() }, [true, false]),
        ("rounded", Scene { radius: 10.0, ..scene() }, [false, false]),
        ("on a line", Scene { layout: Layout::Inline, ..scene() }, [false, false]),
        ("scrolls", Scene { scroll: ScrollDirection::Vertical, ..padded() }, [false, false]),
        ("positioned", Scene { position: Some(at(0.0, 0.0)), ..scene() }, [false, false]),
        ("without a size", Scene { border: 0.0, size: Some(0.0), ..scene() }, [false, false]),
        ("without a size, shown", Scene { border: 0.0, size: Some(0.0), overflow: visible, ..scene() }, [true, true]),
    ];
    // Once each on its own, and once one after the other.
    let mut kept = Viewport::new();
    for (name, scene, expected) in steps {
        let tree = scene.tree();
        for (how, view) in [("fresh", &mut Viewport::new()), ("kept", &mut kept)] {
            let pixels = draw(&gpu, view, &tree);
            let arena = view.node_arena();
            let content = [0, 0].iter().fold(arena.roots()[0], |parent, &index| {
                arena.children_of(parent)[index]
            });
            for (at, expected) in [45, 70].into_iter().zip(expected) {
                let pixel = &pixels[(at * SIZE[0] + at) as usize * 4..][..3];
                assert_eq!(
                    pixel == [255, 0, 0],
                    expected,
                    "{name}, {how}: {at}, {pixel:?}"
                );
                let at = at as f32 + 0.5;
                view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(
                    PlatformPointerEventKind::Move { x: at, y: at },
                ));
                let is_hit = view.hovered_node_id() == Some(content);
                assert_eq!(is_hit, expected, "{name}, {how}: hit at {at}");
            }
        }
    }
}

/// A span is as high as its line, however much padding it has.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_padded_span_shows_its_text() {
    let gpu = gpu::Gpu::new().unwrap();
    let dark = |padding: f32| {
        let tree = rsx! {
            <Element style={{
                width: px(100.0),
                height: px(100.0),
                padding: Padding::uniform(Length::px(35.0)),
                background: Color::rgb(255, 255, 255),
            }}>
                <Element style={{ layout: Layout::Inline, padding: Padding::uniform(Length::px(0.0)).y(Length::px(padding)) }}>
                    <Text style={{ color: Color::rgb(0, 0, 0) }}>{"HH"}</Text>
                </Element>
            </Element>
        };
        let pixels = draw(&gpu, &mut Viewport::new(), &tree);
        pixels.chunks(4).filter(|pixel| pixel[0] < 128).count()
    };
    let plain = dark(0.0);
    assert!(plain > 20, "{plain}");
    for padding in [4.0, 10.0, 30.0] {
        assert_eq!(dark(padding), plain, "{padding}");
    }
}
