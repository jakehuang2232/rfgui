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
#[ignore = "requires native hardware graphics adapter"]
fn an_uncaptured_error_reaches_the_inbox_instead_of_panicking() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let mut errors = GpuErrors::default();
    errors.watch(&device);
    let _ = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::MAX / 2,
        usage: wgpu::BufferUsages::UNIFORM,
        mapped_at_creation: false,
    });
    assert!(errors.take_error());
    Ok(())
}
