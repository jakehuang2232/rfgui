//! Exercise retained deadlines through the real RSX entry and GPU submission.
use rfgui::time::{Duration, Instant};
use rfgui::ui::{RsxNode, RsxTagDescriptor, next_timer_deadline, run_due_timers};
use rfgui::view::Viewport;

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

/// Whether a frame was asked for since the last call.
fn take_redraw(viewport: &mut Viewport) -> bool {
    let asked = viewport.redraw_requested();
    viewport.flush_platform();
    asked
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn caret_deadlines_submit_only_blink_frames() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    for dpr in [1_u32, 2] {
        let root = RsxNode::tagged(
            "TextArea",
            RsxTagDescriptor::for_tag::<rfgui::view::TextArea>(),
        )
        .with_prop("content", "M".to_string());
        let mut viewport = Viewport::new();
        let start = Instant::now();
        let size = [120 * dpr, 60 * dpr];
        let render = |viewport: &mut Viewport, now| {
            viewport.render_rsx_offscreen_for_test(
                &root,
                gpu.device.clone(),
                gpu.queue.clone(),
                size,
                dpr as f32,
                now,
            )
        };
        render(&mut viewport, start)?;
        let owner = viewport.node_arena().roots()[0];
        viewport.set_focused_node_id(Some(owner));
        let visible = render(&mut viewport, start)?;
        let visible_pixels = gpu.read(&visible.texture, size)?;
        // Focus dispatch may request a follow-up for event handlers.
        viewport.flush_platform();
        let mut frames = 0;
        for millis in 1..=1_590 {
            let now = start + Duration::from_millis(millis);
            run_due_timers(now);
            if !viewport.redraw_requested() {
                continue;
            }
            frames += 1;
            assert!(take_redraw(&mut viewport));
            let frame = render(&mut viewport, now)?;
            let pixels = gpu.read(&frame.texture, size)?;
            if millis == 1_060 {
                assert_eq!(pixels, visible_pixels, "visible caret must return");
            } else {
                assert_ne!(pixels, visible_pixels, "hidden caret must change pixels");
            }
            assert!(
                !take_redraw(&mut viewport),
                "painted blink must not queue a redundant frame: DPR {dpr}"
            );
            assert_eq!(
                next_timer_deadline(),
                Some(now + Duration::from_millis(530))
            );
        }
        assert_eq!(frames, 3, "no frames between blink deadlines");
        viewport.set_host_focus(false);
        assert_eq!(
            next_timer_deadline(),
            None,
            "occluded host must drop caret wake"
        );
        let inactive = render(&mut viewport, start + Duration::from_millis(1_600))?;
        assert_ne!(gpu.read(&inactive.texture, size)?, visible_pixels);
        assert_eq!(next_timer_deadline(), None);
        viewport.set_host_focus(true);
        let resumed = render(&mut viewport, start + Duration::from_millis(1_610))?;
        assert_eq!(gpu.read(&resumed.texture, size)?, visible_pixels);
        assert_eq!(
            next_timer_deadline(),
            Some(start + Duration::from_millis(2_140))
        );
        viewport.set_focused_node_id(None);
        render(&mut viewport, start + Duration::from_millis(1_620))?;
        assert_eq!(next_timer_deadline(), None);
    }
    Ok(())
}
