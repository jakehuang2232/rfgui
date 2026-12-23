use super::*;
use std::future::{pending, ready};

fn out_of_memory() -> wgpu::Error {
    wgpu::Error::OutOfMemory {
        source: "test".into(),
    }
}

fn validation(description: &str) -> wgpu::Error {
    wgpu::Error::Validation {
        source: "test".into(),
        description: description.into(),
    }
}

fn reports(result: impl Future<Output = Option<wgpu::Error>> + 'static) -> CreationErrors {
    CreationErrors {
        unreported: vec![Box::pin(result)],
    }
}

fn identity(entry_id: u32, device_generation: u64, generation: u64) -> AllocationIdentity {
    AllocationIdentity {
        device_generation,
        slot: AllocationSlot::RenderTarget(entry_id),
        generation,
    }
}

#[test]
fn a_late_error_applies_only_to_the_allocation_that_raised_it() {
    let failed = || reports(ready(Some(out_of_memory())));
    let mut creations = PendingCreations(vec![
        (identity(0, 2, 10), failed()),
        // The slot was reused.
        (identity(1, 2, 11), failed()),
        // The device was replaced, and its numbers happen to match.
        (identity(2, 1, 12), failed()),
        // The slot was emptied.
        (identity(3, 2, 13), failed()),
        (identity(4, 2, 14), reports(ready(None))),
        (identity(5, 2, 15), reports(pending())),
    ]);
    let current = |slot| match slot {
        AllocationSlot::RenderTarget(0) => Some(identity(0, 2, 10)),
        AllocationSlot::RenderTarget(1) => Some(identity(1, 2, 20)),
        AllocationSlot::RenderTarget(2) => Some(identity(2, 2, 12)),
        AllocationSlot::RenderTarget(4) => Some(identity(4, 2, 14)),
        AllocationSlot::RenderTarget(5) => Some(identity(5, 2, 15)),
        _ => None,
    };

    let failures = creations.take_failures(current);
    assert_eq!(failures, [(identity(0, 2, 10), CreationError::OutOfMemory)]);
    let waiting: Vec<_> = creations.0.iter().map(|(identity, _)| *identity).collect();
    assert_eq!(waiting, [identity(5, 2, 15)]);
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn a_texture_the_device_rejects_does_not_stay_in_the_pool() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let mut viewport = Viewport::new();
    viewport.gpu.device = Some(device);

    // No device supports three samples. Without an error scope this panics.
    let desc = TextureDesc::new(
        4,
        4,
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureDimension::D2,
    );
    let unsupported = desc.clone().with_sample_count(3);
    assert!(matches!(
        viewport.create_offscreen_render_target(AllocationId(0), unsupported, false),
        Err(CreationError::Rejected(_))
    ));
    let pool = &viewport.frame.offscreen_render_target_pool;
    assert_eq!(pool.generation(0), None);

    // The allocation is free for the next attempt.
    assert_eq!(
        viewport.create_offscreen_render_target(AllocationId(0), desc, false),
        Ok(())
    );
    Ok(())
}

#[test]
fn running_out_of_memory_is_reported_before_what_follows_from_it() {
    let mut errors = CreationErrors {
        unreported: vec![
            Box::pin(ready(Some(out_of_memory()))),
            Box::pin(ready(Some(validation("invalid texture")))),
        ],
    };
    assert_eq!(errors.poll(), Poll::Ready(Some(CreationError::OutOfMemory)));
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn after_a_late_error_nothing_is_used_before_it_is_known_to_exist() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let mut viewport = Viewport::new();
    viewport.gpu.device = Some(device);
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let desc = TextureDesc::new(4, 4, format, wgpu::TextureDimension::D2);
    let key = PersistentTextureKey::SceneTarget(1);
    let create =
        |viewport: &mut Viewport| viewport.create_persistent_render_target(key, desc.clone());
    let report = |viewport: &mut Viewport, errors| {
        let pool = &viewport.frame.offscreen_render_target_pool;
        let slot = AllocationSlot::RenderTarget(pool.persistent_entry(key).unwrap());
        let identity = viewport.current_allocation(slot).unwrap();
        viewport.gpu.errors.pending_creations_mut().0 = vec![(identity, errors)];
    };

    assert_eq!(create(&mut viewport), Ok(()));
    report(&mut viewport, reports(pending()));
    // Frames do not wait for the browser.
    assert_eq!(create(&mut viewport), Ok(()));
    report(&mut viewport, reports(ready(Some(out_of_memory()))));
    assert_eq!(viewport.discard_late_failures().len(), 1);

    // Native backends know at once, so this one is as good.
    assert_eq!(create(&mut viewport), Ok(()));
    report(&mut viewport, reports(pending()));
    assert_eq!(create(&mut viewport), Err(CreationError::Unconfirmed));
    report(&mut viewport, reports(ready(None)));
    assert_eq!(viewport.discard_late_failures(), []);
    assert_eq!(create(&mut viewport), Ok(()));
    Ok(())
}
