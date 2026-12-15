//! Exercise focus through the production frame admission, recording and replay paths.
use rfgui::style::{Color, Layout, Length, Padding, ScrollDirection};
use rfgui::time::Instant;
use rfgui::ui::{FocusRing, RsxNode, rsx};
use rfgui::view::viewport::PointerButton;
use rfgui::view::{Element, TextArea, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

fn redraw(
    gpu: &gpu::Gpu,
    v: &mut Viewport,
    tree: &RsxNode,
    dpr: u32,
    now: Instant,
) -> Result<Option<Vec<u8>>, String> {
    let size = [128 * dpr, 112 * dpr];
    v.render_rsx_redraw_offscreen_for_test(
        tree,
        gpu.device.clone(),
        gpu.queue.clone(),
        size,
        dpr as f32,
        now,
    )?
    .map(|texture| gpu.read(&texture, size))
    .transpose()
}

fn pixel(pixels: &[u8], dpr: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * dpr * 128 * dpr + x * dpr) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn focus_rings_replay_match_fresh_pixels_and_idle_without_submission() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let ring = FocusRing::new(Color::rgb(0, 0, 255), 3);
    let group = FocusRing::new(Color::rgb(255, 0, 0), 3);
    let tree = rsx! {
        <Element focus_within_ring={group} style={{
            layout:Layout::flow().column(), width:Length::px(120.),height:Length::px(104.),
            background:Color::rgb(255,255,255),padding:Padding::uniform(Length::px(8.)),gap:Length::px(8.)
        }}>
            <Element focusable focus_ring={ring} style={{width:Length::px(96.),height:Length::px(32.)}} />
            <Element focusable focus_ring={ring} style={{width:Length::px(96.),height:Length::px(32.)}} />
        </Element>
    };
    for dpr in [1, 2] {
        let mut v = Viewport::new();
        let now = Instant::now();
        let idle = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        assert_eq!(pixel(&idle, dpr, 1, 21), WHITE);
        assert!(v.focus_next());
        let first = redraw(&gpu, &mut v, &tree, dpr, now)?.expect("focus must submit");
        assert_eq!(pixel(&first, dpr, 1, 21), RED);
        assert_eq!(pixel(&first, dpr, 9, 21), BLUE);
        assert_eq!(pixel(&first, dpr, 15, 21), WHITE);
        assert!(v.focus_next());
        let second = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        assert_eq!(pixel(&second, dpr, 9, 21), WHITE);
        assert_eq!(pixel(&second, dpr, 9, 58), BLUE);
        for (i, (before, after)) in first
            .chunks_exact(4)
            .zip(second.chunks_exact(4))
            .enumerate()
        {
            if before != after {
                let (x, y) = ((i as u32 % (128 * dpr)) / dpr, i as u32 / (128 * dpr * dpr));
                assert!(
                    (8..104).contains(&x) && ((8..40).contains(&y) || (48..80).contains(&y)),
                    "outside control {x},{y}"
                );
            }
        }
        let mut fresh = Viewport::new();
        fresh.render_rsx(&tree).unwrap();
        assert!(fresh.focus_previous());
        let reference = redraw(&gpu, &mut fresh, &tree, dpr, now)?.unwrap();
        assert!(reference == second, "reused and cold DPR {dpr}");
        v.drain_platform_requests();
        let before = v.renderer_performance_sample().2;
        let acquires = v.frame_acquisition_count_for_test();
        for _ in 0..20 {
            v.request_redraw();
            v.drain_platform_requests();
            assert!(redraw(&gpu, &mut v, &tree, dpr, now)?.is_none());
        }
        assert_eq!(v.renderer_performance_sample().2, before);
        assert_eq!(v.frame_acquisition_count_for_test(), acquires);
        v.set_host_focus(false);
        assert!(redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap() == idle);
        v.set_host_focus(true);
        assert!(redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap() == second);
        v.set_pointer_position_viewport(22., 58.);
        v.dispatch_pointer_down_event(PointerButton::Left);
        let pointer = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        assert_eq!(pixel(&pointer, dpr, 9, 58), WHITE);
        assert_eq!(pixel(&pointer, dpr, 1, 58), RED);
    }
    Ok(())
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn editor_focus_ring_moves_with_the_scroller_and_respects_its_clip() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let ring = FocusRing::new(Color::rgb(0, 0, 255), 3);
    let tree = rsx! {
        <Element style={{width:Length::px(100.),height:Length::px(70.),layout:Layout::flow().column(),
            scroll_direction:ScrollDirection::Vertical, background:Color::rgb(255,255,255)}}>
            <Element style={{width:Length::px(96.),layout:Layout::flow().column()}}>
                <Element style={{width:Length::px(96.), height:Length::px(120.)}} />
                <TextArea focus_ring={ring} style={{width:Length::px(90.),height:Length::px(36.)}} />
                <Element style={{width:Length::px(96.), height:Length::px(70.)}} />
            </Element>
        </Element>
    };
    for dpr in [1, 2] {
        let mut v = Viewport::new();
        let now = Instant::now();
        let idle = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        assert!(v.focus_next());
        let focused = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        // The text engine resolves the actual one-line height. Nearest
        // alignment puts its bottom on the scrollport's lower edge.
        let owner = v.focused_node_id().unwrap();
        let bounds = v
            .node_arena()
            .get(owner)
            .unwrap()
            .element
            .box_model_snapshot();
        assert_eq!(bounds.y, 120.);
        assert!(bounds.height > 8. && bounds.height < 70.);
        let top = 70 - bounds.height.round() as u32 - 6;
        assert_eq!(
            pixel(&focused, dpr, 44, top + 1),
            BLUE,
            "top of revealed editor"
        );
        assert_eq!(
            pixel(&focused, dpr, 44, 68),
            BLUE,
            "bottom of revealed editor"
        );
        let arena = v.node_arena();
        let root = arena.roots()[0];
        let id = arena.get(root).unwrap().element.stable_id();
        rfgui::view::viewport::set_scroll_offset_by_id(arena, root, id, (0., bounds.y - 63.));
        let moved = redraw(&gpu, &mut v, &tree, dpr, now)?.unwrap();
        assert_eq!(pixel(&moved, dpr, 44, 61), BLUE);
        assert_eq!(pixel(&moved, dpr, 44, top + 1), WHITE);
        let clipped = 63 + bounds.height.round() as u32 + 1;
        assert_eq!(
            pixel(&moved, dpr, 44, clipped),
            pixel(&idle, dpr, 44, clipped)
        );
    }
    Ok(())
}
