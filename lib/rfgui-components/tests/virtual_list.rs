//! Exercise the normal app rebuild, reconciliation, scroll and layout paths.
use rfgui::{
    app::{App, AppContext},
    platform::HeadlessBackend,
    style::Length,
    ui::{RsxNode, UiWorkProfile, profile_ui_work, rsx},
    view::{Element, Viewport, viewport::set_scroll_offset_by_id},
};
use rfgui_components::{VirtualList, VirtualRowBuilder};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<usize>>>;

struct List {
    count: usize,
    log: Log,
    overscan: usize,
}

impl App for List {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let log = self.log.clone();
        let build: VirtualRowBuilder = Rc::new(move |index| {
            log.borrow_mut().push(index);
            rsx! { <Element style={{width:Length::px(100.),height:Length::px(20.)}}/> }
        });
        rsx! {<VirtualList item_count={self.count} row_height={20.} height={100.} overscan={self.overscan} render_row={build}/>}
    }
}

fn frame(view: &mut Viewport) -> UiWorkProfile {
    profile_ui_work(|| {
        view.render_frame(HeadlessBackend::default().services());
        view.layout_for_test();
    })
    .1
}

fn list(count: usize) -> (Viewport, Log, UiWorkProfile) {
    let log = Log::default();
    let mut view = Viewport::new();
    view.set_size(160, 100);
    view.set_app(Box::new(List {
        count,
        log: log.clone(),
        overscan: 2,
    }));
    let profile = frame(&mut view);
    (view, log, profile)
}

fn scroll(view: &Viewport, y: f32) {
    view.with_ui_runtime(|| {
        let arena = view.node_arena();
        let root = arena.roots()[0];
        let id = arena.get(root).unwrap().element.stable_id();
        assert!(set_scroll_offset_by_id(arena, root, id, (0., y)));
    });
}

#[test]
fn initial_mount_and_layout_do_not_scale_with_item_count() {
    for count in [100, 10_000, 100_000] {
        let (mut view, log, profile) = list(count);
        eprintln!(
            "count={count} built={:?} nodes={} measure={} place={}",
            log.borrow(),
            view.node_arena().len(),
            profile.measure_calls,
            profile.place_calls
        );
        assert_eq!(log.take(), (0..7).collect::<Vec<_>>());
        assert_eq!(view.node_arena().len(), 16);
        assert!(profile.measure_calls > 0 && profile.measure_calls <= 32);
        assert!(profile.place_calls > 0 && profile.place_calls <= 32);
        frame(&mut view);
        assert!(log.borrow().is_empty());
    }
}

#[test]
fn jumps_mount_the_destination_without_intermediate_rows() {
    for incremental in [true, false] {
        check_jumps(incremental);
    }
}

fn check_jumps(incremental: bool) {
    let (mut view, log, _) = list(100_000);
    view.set_use_incremental_commit(incremental);
    log.take();
    scroll(&view, 20.);
    frame(&mut view);
    assert!(log.take().is_empty());
    for (y, indices) in [
        (1_000_003., 49_998..50_008),
        (1_999_900., 99_993..100_000),
        (0., 0..7),
    ] {
        scroll(&view, y);
        let p = frame(&mut view);
        eprintln!(
            "y={y} built={:?} nodes={} measure={} place={}",
            log.borrow(),
            view.node_arena().len(),
            p.measure_calls,
            p.place_calls
        );
        assert_eq!(log.take(), indices.clone().collect::<Vec<_>>());
        assert_eq!(view.node_arena().len(), 2 + 2 * indices.len());
        let arena = view.node_arena();
        let root = arena.roots()[0];
        assert_eq!(arena.get(root).unwrap().element.get_scroll_offset().1, y);
        let content = arena.children_of(root)[0];
        let first = arena.children_of(content)[0];
        let b = arena.get(first).unwrap().element.box_model_snapshot();
        // Layout stores content coordinates; the hit test applies the scroll transform.
        assert_eq!(b.y, indices.start as f32 * 20.);
        let row = arena.children_of(content)[(y / 20.).floor() as usize - indices.start];
        let leaf = arena.children_of(row)[0];
        view.set_pointer_position_viewport(35., 5.);
        view.dispatch_pointer_move_event();
        assert_eq!(view.hovered_node_id(), Some(leaf));
    }
}

#[test]
fn eager_and_windowed_layout_do_the_expected_amount_of_work() {
    for count in [100, 1_000] {
        let mut view = Viewport::new();
        view.set_size(160, 100);
        // Same builder and wrappers. Force the whole data source into the
        // mounted interval to measure the cost of eagerly creating each row.
        let log = Log::default();
        view.set_app(Box::new(List {
            count,
            log: log.clone(),
            overscan: count,
        }));
        let eager = frame(&mut view);
        let (_, _, windowed) = list(count);
        eprintln!(
            "eager {count}: nodes={} measure={} place={}",
            view.node_arena().len(),
            eager.measure_calls,
            eager.place_calls
        );
        assert_eq!(log.borrow().len(), count);
        assert_eq!(view.node_arena().len(), 2 + 2 * count);
        assert!(eager.measure_calls >= 2 * count && eager.place_calls >= 2 * count);
        assert!(
            windowed.measure_calls < eager.measure_calls
                && windowed.place_calls < eager.place_calls
        );
    }
}

#[test]
fn overlapping_rows_keep_identity_and_removed_rows_retire() {
    let (mut view, log, _) = list(100_000);
    log.take();
    let mounted = |view: &Viewport| {
        let arena = view.node_arena();
        let content = arena.children_of(arena.roots()[0])[0];
        arena.children_of(content).to_vec()
    };
    let before = mounted(&view);
    scroll(&view, 80.);
    frame(&mut view);
    let after = mounted(&view);
    assert_eq!(log.take(), (2..11).collect::<Vec<_>>());
    assert_eq!(before[2..], after[..5]);
    assert!(view.node_arena().get(before[0]).is_none());
    for page in 1..=50 {
        scroll(&view, page as f32 * 30_000.);
        let work = frame(&mut view);
        assert_eq!(log.take().len(), 9);
        assert_eq!(view.node_arena().len(), 20);
        assert!(work.measure_calls <= 40 && work.place_calls <= 60);
    }
}

#[test]
fn zero_overscan_commits_a_one_pixel_move_and_reuses_the_same_row_until_needed() {
    let mut view = Viewport::new();
    let log = Log::default();
    view.set_size(160, 100);
    view.set_app(Box::new(List {
        count: 100_000,
        log: log.clone(),
        overscan: 0,
    }));
    frame(&mut view);
    assert_eq!(log.take(), (0..5).collect::<Vec<_>>());
    scroll(&view, 1.);
    frame(&mut view);
    assert_eq!(log.take(), (0..6).collect::<Vec<_>>());
    scroll(&view, 12.);
    frame(&mut view);
    assert!(log.take().is_empty());
    scroll(&view, 22.);
    frame(&mut view);
    assert_eq!(log.take(), (1..7).collect::<Vec<_>>());
}

#[test]
fn thumb_drag_updates_only_the_owning_viewport() {
    use rfgui::view::viewport::PointerButton::Left;
    let (mut a, log_a, _) = list(100_000);
    let (mut b, log_b, _) = list(100_000);
    // The scrollbar can be grabbed once scrolling has brought it up.
    scroll(&a, 1.);
    frame(&mut a);
    log_a.take();
    log_b.take();
    a.set_pointer_position_viewport(154., 8.);
    a.dispatch_pointer_move_event();
    a.set_pointer_button_pressed(Left, true);
    a.dispatch_pointer_down_event(Left);
    assert_eq!(a.pointer_capture_node_id(), Some(a.node_arena().roots()[0]));
    a.set_pointer_position_viewport(154., 110.);
    a.dispatch_pointer_move_event();
    frame(&mut b);
    frame(&mut a);
    assert!(log_b.take().is_empty());
    assert_eq!(log_a.take(), (99_993..100_000).collect::<Vec<_>>());
    a.set_pointer_button_pressed(Left, false);
    a.dispatch_pointer_up_event(Left);
    assert_eq!(a.pointer_capture_node_id(), None);
}

#[test]
fn last_scroll_request_wins_and_a_shorter_list_does_not_keep_a_stale_anchor() {
    let (mut view, log, _) = list(100_000);
    log.take();
    scroll(&view, 600_000.);
    scroll(&view, 0.);
    frame(&mut view);
    assert!(log.take().is_empty());
    scroll(&view, 1_999_900.);
    frame(&mut view);
    assert_eq!(log.take(), (99_993..100_000).collect::<Vec<_>>());
    for (count, expected) in [(3, 0..3), (0, 0..0), (100_000, 0..7)] {
        view.set_app(Box::new(List {
            count,
            log: log.clone(),
            overscan: 2,
        }));
        frame(&mut view);
        assert_eq!(log.take(), expected.collect::<Vec<_>>());
        let arena = view.node_arena();
        assert_eq!(
            arena
                .get(arena.roots()[0])
                .unwrap()
                .element
                .get_scroll_offset()
                .1,
            0.
        );
    }
}

#[path = "retained_controls/gpu.rs"]
mod gpu;

#[test]
#[ignore = "requires a native GPU"]
fn visible_pixels_follow_jumps_and_animated_wheel_without_a_full_height_texture()
-> Result<(), String> {
    use rfgui::{
        style::Color,
        time::{Duration, Instant},
        ui::render_root,
    };
    let gpu = gpu::Gpu::new()?;
    let mut view = Viewport::new();
    view.set_size(160, 100);
    let start = Instant::now();
    let build: VirtualRowBuilder = Rc::new(|index| {
        let color = if index % 2 == 0 {
            Color::rgb(255, 0, 0)
        } else {
            Color::rgb(0, 0, 255)
        };
        rsx! {<Element style={{width:Length::px(100.),height:Length::px(20.),background:color}}/>}
    });
    let paint = |view: &mut Viewport, ms| -> Result<Vec<u8>, String> {
        let tree = view.with_ui_runtime(|| render_root(||rsx! {
            <VirtualList item_count={100_000} row_height={20.} height={100.} overscan={2} render_row={build.clone()}/>
        }));
        let frame = view.render_rsx_offscreen_for_test(
            &tree,
            gpu.device.clone(),
            gpu.queue.clone(),
            [160, 100],
            1.,
            start + Duration::from_millis(ms),
        )?;
        assert!(
            frame
                .persistent_targets
                .iter()
                .all(|(_, size)| size[1] < 2_000_000)
        );
        assert_eq!(view.omitted_paint_count_for_test(), 0);
        gpu.read(&frame.texture, [160, 100])
    };
    let check = |pixels: &[u8], y: usize| {
        for line in 0..100 {
            let pixel = (line * 160 + 35) * 4;
            let expected = if (y + line) / 20 % 2 == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            let rgba = &pixels[pixel..pixel + 4];
            let foreground = if expected[0] == 255 { 0 } else { 2 };
            let edge = matches!((line + y) % 20, 0 | 19);
            if !edge {
                assert_eq!(rgba, expected, "offset={y}, line={line}");
            } else {
                assert!(
                    rgba[foreground] > rgba[2 - foreground] && rgba[3] > 190,
                    "edge offset={y}, line={line}: {rgba:?}"
                );
            }
        }
    };
    check(&paint(&mut view, 0)?, 0);
    for (i, y) in [1_000_003, 1_999_900, 0].into_iter().enumerate() {
        scroll(&view, y as f32);
        check(&paint(&mut view, (i as u64 + 1) * 16)?, y);
    }
    view.set_pointer_position_viewport(35., 10.);
    assert!(view.dispatch_pointer_wheel_event(0., 333.));
    for ms in [64, 144, 272, 384, 400] {
        let pixels = paint(&mut view, ms)?;
        for line in 0..100 {
            let p = (line * 160 + 35) * 4;
            assert!(
                pixels[p + 3] > 190 && pixels[p].max(pixels[p + 2]) > 150,
                "blank at {ms} ms, line {line}: {:?}",
                &pixels[p..p + 4]
            );
        }
        if ms == 400 {
            check(&pixels, 333);
        }
    }
    Ok(())
}

#[path = "virtual_list/dynamic.rs"]
mod dynamic;

#[path = "virtual_list/identity.rs"]
mod identity;

#[path = "virtual_list/navigation.rs"]
mod navigation;

#[path = "virtual_list/performance.rs"]
mod performance;
