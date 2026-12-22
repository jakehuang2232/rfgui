//! A viewport-clipped popup that scrolls, opened inside a scroll container,
//! as a select's menu is.
use rfgui::style::{
    ClipMode, Color, Layout, Length, Opacity, Position, ScrollDirection, Transform, Translate,
};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::viewport::set_scroll_offset_by_id;
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

/// The popup paints outside the page's scroll raster, since it escapes the
/// page's clip, yet composites with the page's scroll.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_scrolling_popup_paints_inside_a_scroll_container() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let scene = rsx! {
        <Element style={{
            width: Length::px(200.),
            height: Length::px(200.),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: ScrollDirection::Vertical,
            background: Color::rgb(40, 40, 40),
        }}>
            <Element style={{ width: Length::px(120.) }}>
                <Element anchor="trigger" style={{
                    width: Length::px(120.),
                    height: Length::px(20.),
                    background: Color::rgb(90, 90, 90),
                }} />
                <Element style={{
                    position: Position::absolute()
                        .anchor("trigger")
                        .top(Length::percent(100.))
                        .left(Length::Zero)
                        .clip(ClipMode::Viewport),
                    width: Length::percent(100.),
                    height: Length::px(80.),
                    scroll_direction: ScrollDirection::Vertical,
                    background: Color::rgb(30, 160, 60),
                }}>
                    <Element style={{ width: Length::px(10.), height: Length::px(400.) }} />
                </Element>
            </Element>
            <Element style={{ width: Length::px(10.), height: Length::px(1000.) }} />
        </Element>
    };
    for dpr in [1_u32, 2] {
        let size = [200 * dpr, 200 * dpr];
        let frame = Viewport::new().render_rsx_offscreen_for_test(
            &scene,
            gpu.device.clone(),
            gpu.queue.clone(),
            size,
            dpr as f32,
            Instant::now(),
        )?;
        let pixels = gpu.read(&frame.texture, size)?;
        let at = |x: u32, y: u32| {
            let i = ((y * dpr) * size[0] + x * dpr) as usize * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2]]
        };
        // The popup spans (0, 20) to (120, 100), below the trigger.
        assert_ne!(at(60, 60), at(160, 60), "dpr {dpr}");
    }
    Ok(())
}

/// What is around the popup inside the scroll container.
#[derive(Clone, Copy, Debug)]
struct Around {
    moves: bool,
    fades: bool,
    /// Whether the innermost element paints itself. If not, all the popup's
    /// surfaces hold is the popup.
    paints: bool,
}

/// A popup 60px below `top`, partly outside its container.
fn popup_in_a_group(around: Around, top: f32, scrolls: bool) -> RsxNode {
    let direction = if scrolls {
        ScrollDirection::Vertical
    } else {
        ScrollDirection::None
    };
    let transform = || {
        if around.moves {
            Transform::new([Translate::x(Length::px(5.))])
        } else {
            Transform::default()
        }
    };
    let opacity = Opacity::new(if around.fades { 0.5 } else { 1.0 });
    let color = Color::rgba(0, 200, 0, if around.paints { 255 } else { 0 });
    rsx! {
        <Element style={{
            width: Length::px(120.),
            height: Length::px(100.),
            layout: Layout::flow().column().no_wrap(),
            scroll_direction: direction,
        }}>
            <Element style={{
                width: Length::px(100.),
                height: Length::px(600.),
                transform: transform(),
                opacity: opacity,
            }}>
                <Element style={{
                    position: Position::absolute().left(Length::px(10.)).top(Length::px(top)),
                    width: Length::px(50.),
                    height: Length::px(20.),
                    background: color,
                    transform: transform(),
                    opacity: opacity,
                }}>
                    <Element style={{
                        position: Position::absolute()
                            .left(Length::px(30.))
                            .top(Length::px(60.))
                            .clip(ClipMode::Viewport),
                        width: Length::px(90.),
                        height: Length::px(50.),
                        background: Color::rgb(255, 0, 0),
                    }} />
                </Element>
            </Element>
        </Element>
    }
}

/// What is around the popup composites into the page's scroll raster, and
/// the popup does not. It still moves, fades and scrolls with it.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_popup_leaves_the_scroll_container_with_the_groups_around_it() -> Result<(), String> {
    const SIZE: [u32; 2] = [200, 200];
    let gpu = gpu::Gpu::new()?;
    let render = |tree: &RsxNode, scrolled: f32| {
        let mut viewport = Viewport::new();
        let now = Instant::now();
        let frame = |viewport: &mut Viewport| {
            viewport.render_rsx_offscreen_for_test(
                tree,
                gpu.device.clone(),
                gpu.queue.clone(),
                SIZE,
                1.0,
                now,
            )
        };
        let mut output = frame(&mut viewport)?;
        if scrolled > 0.0 {
            let arena = viewport.node_arena();
            let root = arena.roots()[0];
            let id = arena.get(root).unwrap().element.stable_id();
            assert!(set_scroll_offset_by_id(arena, root, id, (0.0, scrolled)));
            output = frame(&mut viewport)?;
        }
        gpu.read(&output.texture, SIZE)
    };
    for bits in 0..8 {
        let around = Around {
            moves: bits & 1 != 0,
            fades: bits & 2 != 0,
            paints: bits & 4 != 0,
        };
        let expected = render(&popup_in_a_group(around, 20.0, false), 0.0)?;
        assert!(
            expected.chunks_exact(4).filter(|p| p[0] > 0).count() == 90 * 50,
            "{around:?}"
        );
        for scrolled in [0.0, 30.0] {
            let tree = popup_in_a_group(around, 20.0 + scrolled, true);
            let pixels = render(&tree, scrolled).map_err(|e| format!("{around:?}: {e}"))?;
            // The scroll bar is at the right edge of the container. One more
            // target in between may round once more.
            let differs = (0..SIZE[0] * SIZE[1]).find(|&at| {
                let at = at as usize * 4;
                let bar = (100..120).contains(&(at / 4 % SIZE[0] as usize));
                !bar && (at..at + 4).any(|i| pixels[i].abs_diff(expected[i]) > 1)
            });
            let differs = differs.map(|at| (at % SIZE[0], at / SIZE[0]));
            assert_eq!(differs, None, "{around:?} scrolled by {scrolled}");
        }
    }
    Ok(())
}
