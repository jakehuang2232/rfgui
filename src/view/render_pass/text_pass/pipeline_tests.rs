use super::*;

/// The pipelines may be requested before anyone knows the format of the
/// window.
#[test]
#[ignore = "requires native hardware graphics adapter"]
fn pipelines_for_a_wrongly_guessed_format_are_replaced() -> Result<(), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|error| error.to_string())?;
    let (device, _queue) = pollster::block_on(adapter.request_device(&Default::default()))
        .map_err(|error| error.to_string())?;
    let scope = u64::MAX;
    let mut guessed = TextPipelines::default();
    guessed.prewarm(&device, wgpu::TextureFormat::Bgra8UnormSrgb, 1);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    prewarm_text_pipeline_for_scope(scope, &device, guessed, format, 1);
    with_text_resources(scope, |resources| {
        let built = &resources.pipelines.built;
        assert_eq!(built.len(), 4);
        for ((key, _), pipeline) in built {
            assert_eq!(key.format, format);
            assert!(pipeline.try_get().is_some());
        }
    });
    release_scope(scope);
    Ok(())
}
