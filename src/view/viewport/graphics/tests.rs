use super::{GpuMemory, GraphicsSettings};

#[test]
fn only_an_app_that_asks_for_it_gets_small_blocks_of_memory() {
    let hints = |memory| {
        let transparent = false;
        let settings = GraphicsSettings {
            transparent,
            memory,
        };
        settings.device().memory_hints
    };
    let standard = hints(GpuMemory::default());
    assert!(matches!(standard, wgpu::MemoryHints::Performance));
    let low = hints(GpuMemory::Low);
    assert!(matches!(low, wgpu::MemoryHints::MemoryUsage));
}
