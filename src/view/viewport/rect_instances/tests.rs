use super::*;
use crate::view::render_pass::draw_rect_pass::RECT_INSTANCE_STRIDE;

fn request_gpu() -> Result<(wgpu::Instance, wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        flags: wgpu::InstanceFlags::empty(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        display: None,
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|error| format!("rect instance test requires a GPU adapter: {error:?}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("rfgui rect instance stream test device"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        default_queue: wgpu::QueueDescriptor::default(),
        experimental_features: wgpu::ExperimentalFeatures::default(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    }))
    .map_err(|error| format!("failed to create rect instance test device: {error:?}"))?;
    Ok((instance, device, queue))
}

fn solid_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rect instance test layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(RECT_INSTANCE_STRIDE),
            },
            count: None,
        }],
    })
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn later_flushes_upload_only_the_tail_until_growth_replaces_the_buffer() -> Result<(), String> {
    let (_instance, device, queue) = request_gpu()?;
    let layout = solid_layout(&device);
    let instance = <RectInstance as bytemuck::Zeroable>::zeroed();
    let capacity = (RECT_INSTANCE_BUFFER_INITIAL_CAPACITY / RECT_INSTANCE_STRIDE) as usize;
    let mut viewport = Viewport::new();
    viewport.begin_offscreen_test_frame(
        device.clone(),
        queue.clone(),
        4,
        4,
        wgpu::TextureFormat::Rgba8Unorm,
    )?;
    let ((), work) = crate::ui::profile_ui_work(|| {
        assert_eq!(viewport.push_rect_instance(instance), 0);
        assert!(viewport.flush_rect_instance_uploads());
    });
    assert_eq!(work.rect_instance_uploads, 1);
    let (_, _, first) = viewport.rect_instance_stream_for_test();
    let first = first.expect("first flush allocates instance storage");
    assert_eq!(first.size(), RECT_INSTANCE_BUFFER_INITIAL_CAPACITY);
    let first_group = viewport
        .rect_bind_group(7, &layout, false)
        .expect("bind instance storage");

    // A second flush in the same frame copies only the new tail into the same
    // buffer, so bind groups resolved earlier stay valid.
    let ((), work) = crate::ui::profile_ui_work(|| {
        assert_eq!(viewport.push_rect_instance(instance), 1);
        assert!(viewport.flush_rect_instance_uploads());
        assert!(
            viewport.flush_rect_instance_uploads(),
            "nothing new to upload"
        );
    });
    assert_eq!(work.rect_instance_uploads, 1);
    let (len, is_flushed, buffer) = viewport.rect_instance_stream_for_test();
    assert_eq!((len, is_flushed), (2, true));
    assert_eq!(buffer.as_ref(), Some(&first));
    assert_eq!(
        viewport.rect_bind_group(7, &layout, false).as_ref(),
        Some(&first_group)
    );

    // Outgrowing the buffer (by more than one doubling) replaces it and
    // re-uploads the whole frame; cached bind groups are rebuilt.
    let ((), work) = crate::ui::profile_ui_work(|| {
        for expected in 2..capacity * 5 {
            assert_eq!(viewport.push_rect_instance(instance), expected as u32);
        }
        assert!(viewport.flush_rect_instance_uploads());
    });
    assert_eq!(work.rect_instance_uploads, 1);
    let (len, is_flushed, grown) = viewport.rect_instance_stream_for_test();
    assert_eq!((len, is_flushed), (capacity * 5, true));
    let grown = grown.expect("grown instance storage");
    assert_ne!(grown, first);
    assert_eq!(grown.size(), RECT_INSTANCE_BUFFER_INITIAL_CAPACITY * 8);
    let grown_group = viewport
        .rect_bind_group(7, &layout, false)
        .expect("bind grown instance storage");
    assert_ne!(grown_group, first_group);
    assert!(!viewport.has_gradient_stops_buffer_for_test());
    viewport.end_offscreen_test_frame()?;

    // The next frame restarts indices but keeps the grown buffer and its
    // bind groups.
    viewport.begin_offscreen_test_frame(
        device.clone(),
        queue.clone(),
        4,
        4,
        wgpu::TextureFormat::Rgba8Unorm,
    )?;
    let (len, _, buffer) = viewport.rect_instance_stream_for_test();
    assert_eq!(len, 0);
    assert_eq!(buffer.as_ref(), Some(&grown));
    assert_eq!(viewport.push_rect_instance(instance), 0);
    assert!(viewport.flush_rect_instance_uploads());
    assert_eq!(
        viewport.rect_instance_stream_for_test().2.as_ref(),
        Some(&grown)
    );
    assert_eq!(
        viewport.rect_bind_group(7, &layout, false).as_ref(),
        Some(&grown_group)
    );
    viewport.end_offscreen_test_frame()?;
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("GPU wait failed: {error:?}"))?;
    Ok(())
}

/// The buffer is read back, since a wrong upload shows nowhere else.
#[test]
#[ignore = "requires a native GPU adapter"]
fn kept_instances_stay_in_the_buffer_and_the_others_are_uploaded() -> Result<(), String> {
    let (_instance, device, queue) = request_gpu()?;
    let mut stream = FrameStream::<u32>::new("kept elements", 16, wgpu::BufferUsages::COPY_SRC);
    let mut belt = wgpu::util::StagingBelt::new(device.clone(), 256);
    let mut last: Vec<u32> = Vec::new();
    // The third frame has more than the buffer holds, the fifth fewer.
    let frames: [&[u32]; 5] = [
        &[1, 2, 3, 4],
        &[1, 9, 3, 4],
        &[1, 9, 5, 4, 6, 7],
        &[1, 9, 5, 4, 6, 7],
        &[1, 8],
    ];
    for (frame, elements) in frames.into_iter().enumerate() {
        let epoch = stream.epoch();
        stream.restart();
        for (index, &element) in elements.iter().enumerate() {
            let is_same = last.get(index) == Some(&element);
            assert_eq!(is_same && stream.keep(epoch, index), is_same);
            if !is_same {
                stream.push(element);
            }
        }
        assert!(!stream.keep(epoch, 0));
        assert!(!stream.keep(epoch.wrapping_sub(1), stream.len()));
        assert_eq!(stream.has_appended(), last != elements);
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut uploader = FrameStreamUploader {
            staging_belt: &mut belt,
            encoder: &mut encoder,
        };
        stream
            .flush(&device, &mut uploader, frame as u64)
            .ok_or("the elements do not fit")?;
        let size = elements.len() as u64 * 4;
        let copy = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let buffer = stream.ensure_buffer(&device, frame as u64);
        encoder.copy_buffer_to_buffer(&buffer, 0, &copy, 0, size);
        belt.finish();
        queue.submit([encoder.finish()]);
        belt.recall();
        copy.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| format!("GPU wait failed: {error:?}"))?;
        let mapped = copy
            .slice(..)
            .get_mapped_range()
            .map_err(|error| format!("mapping failed: {error:?}"))?;
        assert_eq!(bytemuck::cast_slice::<_, u32>(&mapped), elements);
        last = elements.to_vec();
    }
    // Those that are lost do not come back.
    let epoch = stream.epoch();
    stream.forget();
    assert!(!stream.keep(epoch, 0));
    Ok(())
}
