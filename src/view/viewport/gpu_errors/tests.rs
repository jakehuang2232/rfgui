use super::*;

/// What `submit_and_present_frame` does at its end, after a frame that raised
/// an error or did not.
fn submit(viewport: &mut Viewport, raises_error: bool) {
    viewport.receive_gpu_errors();
    if raises_error {
        viewport.gpu.errors.inbox.error(&wgpu::Error::Validation {
            source: "test".into(),
            description: "test".into(),
        });
    }
    viewport.frame.render_required = false;
    viewport.frame.consecutive_aborts = 0;
    viewport.check_submitted_frame();
}

#[test]
fn an_error_every_frame_repeats_stops_causing_redraws() {
    let mut viewport = Viewport::new();
    for attempt in 1..=ErrorRetries::LIMIT {
        submit(&mut viewport, true);
        assert!(viewport.frame.render_required);
        assert_eq!(viewport.frame.consecutive_aborts, attempt);
    }
    // Neither of these may be left set: together they schedule a redraw.
    submit(&mut viewport, true);
    assert!(!viewport.frame.render_required);
    assert_eq!(viewport.frame.consecutive_aborts, 0);

    // One frame without an error, noticed at the start of the next, makes a
    // new error worth retrying.
    submit(&mut viewport, false);
    submit(&mut viewport, true);
    assert!(viewport.frame.render_required);
    assert_eq!(viewport.frame.consecutive_aborts, 1);
}

#[test]
fn a_lost_device_ends_its_generation_without_asking_for_a_frame() {
    let mut viewport = Viewport::new();
    viewport.frame.render_required = false;
    let generation = viewport.gpu.errors.device_generation();
    viewport
        .gpu
        .errors
        .inbox
        .device_lost(wgpu::DeviceLostReason::Unknown, "test");

    viewport.receive_gpu_errors();
    assert_eq!(viewport.gpu.errors.device_generation(), generation + 1);
    assert!(!viewport.frame.render_required);
}

#[test]
fn missing_work_is_tried_again_until_nothing_is_missing() {
    let mut viewport = Viewport::new();
    for attempt in 1..=2 * ErrorRetries::LIMIT {
        viewport.note_missing_work();
        submit(&mut viewport, false);
        assert!(viewport.frame.render_required);
        assert_eq!(viewport.frame.consecutive_aborts, attempt);
    }
    submit(&mut viewport, false);
    assert!(!viewport.frame.render_required);
    assert_eq!(viewport.frame.consecutive_aborts, 0);
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn an_uncaptured_error_reaches_the_inbox_instead_of_panicking() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let mut errors = GpuErrors::default();
    errors.receive(DeviceReports::of(&device));
    let _ = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::MAX / 2,
        usage: wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    });
    assert!(errors.take_error());
    Ok(())
}

/// Hosts attach again when they find no surface, which takes the device with
/// it.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_viewport_lets_go_of_a_lost_device() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let mut viewport = Viewport::new();
    viewport.gpu.errors.receive(DeviceReports::of(&device));
    viewport.gpu.device = Some(device.clone());
    viewport.gpu.queue = Some(queue);

    viewport.receive_gpu_errors();
    assert!(viewport.gpu.device.is_some());
    device.destroy();
    let _ = device.poll(wgpu::PollType::Poll);
    viewport.receive_gpu_errors();
    assert!(viewport.gpu.device.is_none() && viewport.gpu.queue.is_none());
    Ok(())
}
