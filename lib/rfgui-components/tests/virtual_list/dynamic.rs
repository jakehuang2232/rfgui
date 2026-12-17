use super::*;
use rfgui::view::Text;
use rfgui_components::DynamicVirtualList;
use std::cell::Cell;

struct Dynamic {
    count: usize,
    revision: u64,
    estimate: f32,
    build: VirtualRowBuilder,
}

impl App for Dynamic {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        rsx! {<DynamicVirtualList item_count={self.count} estimated_row_height={self.estimate}
        height={100.} revision={self.revision} render_row={self.build.clone()}/>}
    }
}

fn mount(
    view: &mut Viewport,
    count: usize,
    estimate: f32,
    revision: u64,
    build: &VirtualRowBuilder,
) {
    view.set_app(Box::new(Dynamic {
        count,
        estimate,
        revision,
        build: build.clone(),
    }));
    frame(view);
}

fn geometry(view: &Viewport) -> (f32, Vec<(f32, f32)>) {
    let arena = view.node_arena();
    let root = arena.roots()[0];
    let y = arena.get(root).unwrap().element.get_scroll_offset().1;
    let rows = arena
        .children_of(root)
        .iter()
        .map(|&key| {
            let rect = arena.get(key).unwrap().element.box_model_snapshot();
            (rect.y, rect.height)
        })
        .collect();
    (y, rows)
}

fn block(height: f32) -> RsxNode {
    rsx! {<Element style={{width:Length::percent(100.),height:Length::px(height)}}/>}
}

fn viewport() -> Viewport {
    let mut view = Viewport::new();
    view.set_size(160, 100);
    view
}

#[test]
fn variable_rows_cover_the_scrollport_after_measurement_and_hit_the_right_item() {
    let mut view = viewport();
    let log = Log::default();
    let seen = log.clone();
    let build: VirtualRowBuilder = Rc::new(move |i| {
        seen.borrow_mut().push(i);
        block(if i % 2 == 0 { 10. } else { 30. })
    });
    mount(&mut view, 100_000, 20., 0, &build);
    let (y, rows) = geometry(&view);
    assert_eq!(y, 0.);
    assert_eq!(rows[..4], [(0., 10.), (10., 30.), (40., 10.), (50., 30.)]);
    assert_eq!(log.take(), (0..7).collect::<Vec<_>>());
    scroll(&view, 1_000_000.);
    frame(&mut view);
    let (y, rows) = geometry(&view);
    let mounted = log.take();
    assert!(mounted.len() <= 11 && mounted.contains(&50_000));
    for pair in rows.windows(2) {
        assert_eq!(pair[0].0 + pair[0].1, pair[1].0);
    }
    let (idx, _) = rows
        .iter()
        .enumerate()
        .find(|(_, (top, h))| *top <= y + 4. && y + 4. < *top + *h)
        .unwrap();
    view.set_pointer_position_viewport(16., 4.);
    view.dispatch_pointer_move_event();
    let arena = view.node_arena();
    let row = arena.children_of(arena.roots()[0])[idx];
    assert_eq!(view.hovered_node_id(), Some(arena.children_of(row)[0]));
    frame(&mut view);
    assert!(log.take().is_empty());
}

#[test]
fn measured_window_follows_the_last_request_in_a_batch() {
    for incremental in [true, false] {
        let mut view = viewport();
        view.set_use_incremental_commit(incremental);
        let log = Log::default();
        let seen = log.clone();
        let build: VirtualRowBuilder = Rc::new(move |i| {
            seen.borrow_mut().push(i);
            block(20.)
        });
        mount(&mut view, 100_000, 20., 0, &build);
        log.take();
        scroll(&view, 800_000.);
        scroll(&view, 0.);
        frame(&mut view);
        assert!(log.take().is_empty());
        assert_eq!(geometry(&view).0, 0.);
        scroll(&view, 600_000.);
        scroll(&view, 1_000_007.);
        frame(&mut view);
        assert_eq!(log.take(), (49_998..50_008).collect::<Vec<_>>());
        assert_eq!(geometry(&view).0, 1_000_007.);
        frame(&mut view);
        assert!(log.take().is_empty());
    }
}

#[test]
fn changing_a_row_above_the_view_keeps_the_partial_anchor_stable() {
    let mut view = viewport();
    let above = Rc::new(Cell::new(20.));
    let height = above.clone();
    let build: VirtualRowBuilder =
        Rc::new(move |i| block(if i == 49 { height.get() } else { 20. }));
    mount(&mut view, 100_000, 20., 0, &build);
    scroll(&view, 1_007.);
    frame(&mut view);
    let (y, rows) = geometry(&view);
    assert_eq!(y, 1007.);
    assert_eq!(rows[2].0 - y, -7.);
    above.set(57.);
    mount(&mut view, 100_000, 20., 0, &build);
    let (y, rows) = geometry(&view);
    assert_eq!(rows[1].1, 57.);
    assert_eq!(y, 1044.);
    assert_eq!(rows[2].0 - y, -7.);
    frame(&mut view);
    assert_eq!(geometry(&view).0, 1044.);
    scroll(&view, 0.);
    frame(&mut view);
    scroll(&view, 1044.);
    frame(&mut view);
    assert_eq!(geometry(&view).0, 1044.);
}

#[test]
fn wrapping_text_remeasures_on_width_change() {
    rfgui::view::register_font_bytes(include_bytes!(
        "../../../../examples/assets/NotoSans-Regular.ttf"
    ));
    rfgui::view::set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
    let mut view = viewport();
    let build: VirtualRowBuilder =
        Rc::new(|_| rsx! {<Text>"The quick brown fox jumps over the lazy dog"</Text>});
    mount(&mut view, 100_000, 40., 0, &build);
    let wide = geometry(&view).1[0].1;
    view.set_size(75, 100);
    frame(&mut view);
    let narrow = geometry(&view).1[0].1;
    assert!(narrow > wide && wide > 1., "wide={wide}, narrow={narrow}");
    view.set_size(160, 100);
    frame(&mut view);
    assert_eq!(geometry(&view).1[0].1, wide);
}

#[test]
fn overestimates_expand_until_the_screen_is_full_and_then_stop() {
    let mut view = viewport();
    let build: VirtualRowBuilder = Rc::new(|_| block(10.));
    mount(&mut view, 100_000, 80., 0, &build);
    // One correction using the measured density, even with an 8x overestimate.
    frame(&mut view);
    let (_, rows) = geometry(&view);
    assert!((10..=13).contains(&rows.len()), "{rows:?}");
    assert_eq!(frame(&mut view).component_renders, 0);
    mount(&mut view, 2, 80., 0, &build);
    assert_eq!(geometry(&view).1.len(), 2);
    assert_eq!(frame(&mut view).component_renders, 0);
    mount(&mut view, 0, 80., 0, &build);
    assert!(geometry(&view).1.is_empty());
}

#[test]
fn end_remains_reachable_after_tall_and_short_tail_measurements() {
    for tail in [5., 40.] {
        let mut view = viewport();
        let build: VirtualRowBuilder =
            Rc::new(move |i| block(if i >= 99_990 { tail } else { 20. }));
        mount(&mut view, 100_000, 20., 0, &build);
        scroll(&view, 1_999_900.);
        for _ in 0..8 {
            frame(&mut view);
        }
        let (y, rows) = geometry(&view);
        let (last, h) = *rows.last().unwrap();
        assert_eq!(h, tail);
        assert_eq!(last + h - y, 100., "end offset={y}, last row={last}");
        assert!(rows.first().unwrap().0 <= y);
        assert_eq!(frame(&mut view).component_renders, 0);
    }
}

#[test]
fn revision_and_width_changes_discard_offscreen_measurements() {
    let mut view = viewport();
    let tall = Rc::new(Cell::new(true));
    let state = tall.clone();
    let build: VirtualRowBuilder =
        Rc::new(move |i| block(if i == 0 && state.get() { 60. } else { 20. }));
    mount(&mut view, 100_000, 20., 0, &build);
    scroll(&view, 1_040.);
    frame(&mut view);
    let (y, rows) = geometry(&view);
    assert_eq!(y, 1040.);
    assert_eq!(rows[2].0, 1040.);
    tall.set(false);
    mount(&mut view, 100_000, 20., 1, &build);
    let (y, rows) = geometry(&view);
    assert_eq!(y, 1000.);
    assert_eq!(rows[2].0, 1000.);
    tall.set(true);
    scroll(&view, 0.);
    frame(&mut view);
    scroll(&view, 1040.);
    frame(&mut view);
    view.set_size(85, 100);
    frame(&mut view);
    let (y, rows) = geometry(&view);
    assert_eq!(y, 1000.);
    assert_eq!(rows[2].0, 1000.);
}

#[test]
#[ignore = "requires a native GPU"]
fn measured_rows_paint_at_correct_positions_after_jump_and_reflow() -> Result<(), String> {
    use rfgui::{
        style::Color,
        time::{Duration, Instant},
        ui::render_root,
    };
    let gpu = gpu::Gpu::new()?;
    let mut view = viewport();
    let start = Instant::now();
    let extra = Rc::new(Cell::new(0.));
    let delta = extra.clone();
    let build: VirtualRowBuilder = Rc::new(move |i| {
        let h = if i == 49 { 20. + delta.get() } else { 20. };
        let bg = if i == 50 || i == 50_000 {
            Color::rgb(255, 0, 0)
        } else {
            Color::rgb(0, 0, 255)
        };
        rsx! {<Element style={{width:Length::percent(100.),height:Length::px(h),background:bg}}/>}
    });
    for i in 0..4 {
        if i == 1 {
            scroll(&view, 1_007.);
        }
        if i == 2 {
            extra.set(37.);
        }
        if i == 3 {
            scroll(&view, 1_000_044.);
        }
        let tree = view.with_ui_runtime(||render_root(|| rsx! {
            <DynamicVirtualList item_count={100_000} estimated_row_height={20.} height={100.}
                overscan={2} render_row={build.clone()}/>
        }));
        let f = view.render_rsx_offscreen_for_test(
            &tree,
            gpu.device.clone(),
            gpu.queue.clone(),
            [160, 100],
            1.,
            start + Duration::from_millis(i * 16),
        )?;
        let pixels = gpu.read(&f.texture, [160, 100])?;
        assert_eq!(view.omitted_paint_count_for_test(), 0);
        if i == 2 {
            assert_eq!(geometry(&view).0, 1044.);
        }
        if i == 3 {
            assert_eq!(geometry(&view).0, 1_000_044.);
            assert!(
                f.persistent_targets
                    .iter()
                    .all(|(_, size)| size[1] < 1_000_000)
            );
        }
        if i > 0 {
            for y in [3, 10, 16, 38, 75, 96] {
                let p = (y * 160 + 40) * 4;
                let expected = if y < 13 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                };
                assert_eq!(pixels[p..p + 4], expected, "frame={i}, y={y}");
            }
        }
    }
    Ok(())
}
