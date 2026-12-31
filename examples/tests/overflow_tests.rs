//! What an element with `Overflow::Visible` shows outside of itself, and that
//! the pointer hits the same.
use rfgui::platform::{PlatformPointerEvent, PlatformPointerEventKind};
use rfgui::style::{
    BorderRadius, Color, Layout, Length, Overflow, Position, ScrollDirection, Transform, Translate,
};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::node_arena::NodeKey;
use rfgui::view::viewport::get_scroll_offset_by_id;
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [200, 200];

/// Left, top, right and bottom.
type Bounds = [f32; 4];

fn px(value: f32) -> Length {
    Length::px(value)
}

fn at(left: f32, top: f32) -> Position {
    Position::absolute().left(px(left)).top(px(top))
}

/// A frame of 120 by 120 at (20, 20) around a box of 40 by 40 at `at`, with
/// red content of 100 by 100.
#[derive(Clone)]
struct Scene {
    frame: Overflow,
    inner: Overflow,
    at: [f32; 2],
    content_at: Option<[f32; 2]>,
    layout: Layout,
    radius: f32,
    moved: f32,
    scroll: Option<f32>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            frame: Overflow::Clip,
            inner: Overflow::Visible,
            at: [50.0, 50.0],
            content_at: None,
            layout: Layout::flow().column().into(),
            radius: 0.0,
            moved: 0.0,
            scroll: None,
        }
    }
}

impl Scene {
    fn tree(&self) -> RsxNode {
        let [x, y] = self.at;
        let direction = match self.scroll {
            Some(_) => ScrollDirection::Vertical,
            None => ScrollDirection::None,
        };
        let content_at = self.content_at.map(|[x, y]| at(x, y));
        rsx! {
            <Element style={{ width: px(200.0), height: px(200.0) }}>
                <Element style={{
                    position: at(20.0, 20.0),
                    width: px(120.0),
                    height: px(120.0),
                    overflow: self.frame,
                }}>
                    <Element
                        style={{
                            position: at(x - 20.0, y - 20.0),
                            width: px(40.0),
                            height: px(40.0),
                            layout: self.layout.clone(),
                            border_radius: BorderRadius::uniform(px(self.radius)),
                            transform: Transform::new([Translate::x(px(self.moved))]),
                            scroll_direction: direction,
                            overflow: self.inner,
                        }}
                    >
                        <Element
                            style={{
                                position: content_at,
                                width: px(100.0),
                                height: px(100.0),
                                background: Color::rgb(255, 0, 0),
                            }}
                        />
                    </Element>
                </Element>
            </Element>
        }
    }
}

/// The element at `path` below the root.
fn find(view: &Viewport, path: &[usize]) -> NodeKey {
    let arena = view.node_arena();
    let root = arena.roots()[0];
    path.iter()
        .fold(root, |parent, &index| arena.children_of(parent)[index])
}

/// Every pixel is red just where `expected` says, and there alone the pointer
/// hits `content` or a child of it. `except` is where a scrollbar takes the pointer.
fn check(
    gpu: &gpu::Gpu,
    view: &mut Viewport,
    tree: &RsxNode,
    content: &[usize],
    expected: Option<Bounds>,
    except: Option<Bounds>,
) -> Result<(), String> {
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let frame =
        view.render_rsx_offscreen_for_test(tree, device, queue, SIZE, 1.0, Instant::now())?;
    let pixels = gpu.read(&frame.texture, SIZE)?;
    let content = find(view, content);
    for y in (5..SIZE[1]).step_by(10) {
        for x in (5..SIZE[0]).step_by(10) {
            let pixel = &pixels[((y * SIZE[0] + x) * 4) as usize..][..4];
            let is_red = pixel[3] > 200 && pixel[0] > pixel[2];
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let is_in = |bounds: Option<Bounds>| {
                bounds.is_some_and(|[left, top, right, bottom]| {
                    (left..right).contains(&x) && (top..bottom).contains(&y)
                })
            };
            if is_in(except) {
                continue;
            }
            view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(
                PlatformPointerEventKind::Move { x, y },
            ));
            let is_hit = view.hovered_node_id().is_some_and(|hit| {
                hit == content || view.node_arena().parent_of(hit) == Some(content)
            });
            let is_expected = is_in(expected);
            if [is_red, is_hit] != [is_expected; 2] {
                return Err(format!(
                    "at {x}, {y}: red {is_red}, hit {is_hit}, expected {is_expected}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn overflow_shows_and_is_hit_up_to_the_next_clip() -> Result<(), String> {
    use Overflow::{Clip, Visible};
    let gpu = gpu::Gpu::new()?;
    let inline = Layout::Inline;
    let scene = Scene::default;
    #[rustfmt::skip]
    let steps: Vec<(&str, Scene, Bounds)> = vec![
        ("clipped", Scene { inner: Clip, ..scene() }, [50., 50., 90., 90.]),
        ("up to the frame", scene(), [50., 50., 140., 140.]),
        ("past the frame", Scene { frame: Visible, ..scene() }, [50., 50., 150., 150.]),
        ("clipped again", Scene { inner: Clip, frame: Visible, ..scene() }, [50., 50., 90., 90.]),
        ("rounded", Scene { radius: 20.0, ..scene() }, [50., 50., 140., 140.]),
        ("on a line", Scene { layout: inline.clone(), ..scene() }, [50., 50., 140., 140.]),
        ("positioned", Scene { content_at: Some([-40.0, -40.0]), ..scene() }, [20., 20., 110., 110.]),
        ("moved", Scene { frame: Visible, moved: 30.0, ..scene() }, [80., 50., 180., 150.]),
        ("moved in a frame", Scene { moved: 30.0, ..scene() }, [80., 50., 140., 140.]),
        ("scrolled", Scene { scroll: Some(30.0), ..scene() }, [50., 20., 140., 120.]),
        ("scrolled past the frame", Scene { scroll: Some(50.0), frame: Visible, ..scene() }, [50., 0., 150., 100.]),
        ("scrolled and clipped", Scene { inner: Clip, scroll: Some(30.0), ..scene() }, [50., 50., 90., 90.]),
        ("scrolled and rounded", Scene { radius: 20.0, scroll: Some(30.0), ..scene() }, [50., 20., 140., 120.]),
        ("scrolled and moved", Scene { frame: Visible, moved: 30.0, scroll: Some(30.0), ..scene() }, [80., 20., 180., 120.]),
        ("within the frame", Scene { at: [30.0, 30.0], scroll: Some(0.0), ..scene() }, [30., 30., 130., 130.]),
        ("scrolled out of the frame", Scene { at: [30.0, 30.0], scroll: Some(30.0), ..scene() }, [30., 20., 130., 100.]),
        ("out of the window", Scene { frame: Visible, at: [-80.0, 50.0], ..scene() }, [0., 50., 20., 150.]),
        ("out of the window on a line", Scene { frame: Visible, layout: inline, at: [50.0, -80.0], ..scene() }, [50., 0., 150., 20.]),
    ];
    // Once each on its own, and once one after the other.
    let mut kept = Viewport::new();
    for (name, scene, expected) in steps {
        let tree = scene.tree();
        for (how, view) in [("fresh", &mut Viewport::new()), ("kept", &mut kept)] {
            if let Some(offset) = scene.scroll {
                let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
                view.render_rsx_offscreen_for_test(
                    &tree,
                    device,
                    queue,
                    SIZE,
                    1.0,
                    Instant::now(),
                )?;
                scroll_to(view, &[0, 0], offset);
            }
            let [x, y] = scene.at;
            let right = x + scene.moved + 40.0;
            let scrollbar = scene.scroll.map(|_| [right - 20.0, y, right, y + 40.0]);
            check(&gpu, view, &tree, &[0, 0, 0], Some(expected), scrollbar)
                .map_err(|error| format!("{name}, {how}, {error}"))?;
        }
    }
    Ok(())
}

fn scroll_to(view: &Viewport, scroller: &[usize], offset: f32) {
    let arena = view.node_arena();
    let key = find(view, scroller);
    arena.mutate_element_ref_with_invalidation(key, |element, cx| {
        element.restore_scroll_offset((0.0, offset));
        cx.invalidate(element.local_dirty_flags());
    });
}

/// A row that has left the list still shows what hangs out of it, until that
/// has left too.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_scrolled_out_row_shows_what_hangs_out_of_it() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let content = [30, 0];
    let rows: Vec<RsxNode> = (0..100)
        .map(|row| {
            let content = (row == 30).then(|| {
                rsx! {
                    <Element style={{
                        width: px(50.0),
                        height: px(150.0),
                        background: Color::rgb(255, 0, 0),
                    }} />
                }
            });
            rsx! {
                <Element key={row} style={{
                    layout: Layout::flow().column(),
                    width: px(100.0),
                    height: px(20.0),
                    overflow: Overflow::Visible,
                    // Those further down are in front.
                    ignore_pointer: row != 30,
                }}>{content}</Element>
            }
        })
        .collect();
    let tree = rsx! {
        <Element style={{
            layout: Layout::flow().column().no_wrap(),
            width: px(200.0),
            height: px(200.0),
            scroll_direction: ScrollDirection::Vertical,
        }}>{rows}</Element>
    };
    let mut view = Viewport::new();
    check(&gpu, &mut view, &tree, &content, None, None)?;
    // The content starts at 600.
    for offset in [450.0, 600.0, 700.0, 740.0, 1200.0, 700.0, 0.0, 720.0] {
        scroll_to(&view, &[], offset);
        let (top, bottom) = (600.0 - offset, 750.0 - offset);
        let shown = (bottom > 0.0 && top < 200.0).then_some([0.0, top, 50.0, bottom]);
        check(&gpu, &mut view, &tree, &content, shown, None)
            .map_err(|error| format!("scrolled to {offset}, {error}"))?;
    }
    Ok(())
}

/// The rows of a long list show and are hit all over the window, and the
/// wheel scrolls it also from there.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_list_scrolls_past_its_own_box() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let row = |row: usize| {
        rsx! {
            <Element key={row} style={{
                width: px(100.0),
                height: px(20.0),
                background: Color::rgb(255, 0, 0),
            }} />
        }
    };
    let rows: Vec<RsxNode> = (0..200).map(row).collect();
    let tree = rsx! {
        <Element style={{ width: px(200.0), height: px(200.0) }}>
            <Element style={{
                position: at(50.0, 50.0),
                layout: Layout::flow().column().no_wrap(),
                width: px(40.0),
                height: px(40.0),
                scroll_direction: ScrollDirection::Vertical,
                overflow: Overflow::Visible,
            }}>{rows}</Element>
        </Element>
    };
    let mut view = Viewport::new();
    let scrollbar = Some([70.0, 50.0, 90.0, 90.0]);
    let list = [0];
    check(
        &gpu,
        &mut view,
        &tree,
        &list,
        Some([50.0, 50.0, 150.0, 200.0]),
        None,
    )?;
    let mut now = Instant::now();
    // The last goes all the way down.
    for delta in [30.0, 300.0, 1000.0, -900.0, 9000.0] {
        view.dispatch_platform_pointer_event(&PlatformPointerEvent::mouse(
            PlatformPointerEventKind::Move { x: 130.5, y: 85.5 },
        ));
        assert!(view.dispatch_pointer_wheel_event(0.0, delta));
        for _ in 0..60 {
            now += std::time::Duration::from_millis(16);
            let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
            view.render_rsx_offscreen_for_test(&tree, device, queue, SIZE, 1.0, now)?;
        }
        let arena = view.node_arena();
        let id = arena
            .get(find(&view, &list))
            .expect("list")
            .element
            .stable_id();
        let (_, offset) = get_scroll_offset_by_id(arena, arena.roots()[0], id).expect("offset");
        assert!(offset > 0.0);
        let shown = [50.0, 50.0 - offset, 150.0, 4050.0 - offset];
        check(&gpu, &mut view, &tree, &list, Some(shown), scrollbar)
            .map_err(|error| format!("scrolled to {offset}, {error}"))?;
    }
    Ok(())
}
