use super::super::tests::{add_pass, surface_desc, texture_desc};
use super::*;
use crate::view::frame_graph::schedule::cache::ScheduleReuse;
use crate::view::frame_graph::slot::OutSlot;
use crate::view::frame_graph::texture_resource::TextureResource;

const ALL_LAYERS: ScheduleReuse = ScheduleReuse {
    lists_summarized: 0,
    runs_walked: 0,
    structure: true,
    plan: true,
    allocation: true,
};

/// Clears a transient layer, then draws it and two textures from earlier
/// frames into the surface.
fn frame(layer: TextureDesc, layer_color: [f64; 4], kept: [u64; 2]) -> FrameGraph {
    let mut graph = FrameGraph::new();
    graph.set_surface_desc(Some(surface_desc()));
    let layer: OutSlot<TextureResource, ()> = graph.declare_texture(layer);
    let kept = kept.map(|key| {
        let key = PersistentTextureKey::Generic(key);
        graph.declare_persistent_texture_internal::<()>(texture_desc(8), key)
    });
    add_pass(&mut graph, move |builder| {
        builder.write_color(&layer, GraphicsColorAttachmentOps::clear(layer_color));
    });
    add_pass(&mut graph, move |builder| {
        for texture in [&layer, &kept[0], &kept[1]] {
            builder.read_texture(&mut Default::default(), texture);
        }
        builder.write_surface_color(GraphicsColorAttachmentOps::clear([0.0; 4]));
    });
    graph
}

fn compile(cache: &mut ScheduledCache, mut graph: FrameGraph) -> (Schedule, Rc<CompiledGraph>) {
    graph.set_up_passes().unwrap();
    let input = graph.schedule_input().unwrap();
    let schedule = cache.schedules.schedule(&input).unwrap();
    let compiled = cache.allocate(&graph, &schedule);
    (schedule, compiled)
}

#[test]
fn moving_and_recoloring_a_layer_keeps_the_allocations() {
    let mut cache = ScheduledCache::default();
    let (_, first) = compile(&mut cache, frame(texture_desc(8), [0.0; 4], [1, 2]));
    let moved = texture_desc(8).with_origin(5, 6);
    let (schedule, second) = compile(&mut cache, frame(moved, [0.5; 4], [1, 2]));

    assert_eq!(cache.schedules.reuse, ALL_LAYERS);
    assert!(Rc::ptr_eq(&first, &second));
    assert_eq!(schedule.clear_values[0].color(0), [0.5; 4]);
}

#[test]
fn textures_are_allocated_again_when_only_their_identity_or_size_changes() {
    let color = [0.0; 4];
    for (layer, kept) in [
        // The same textures, declared in the other order.
        (texture_desc(8), [2, 1]),
        (texture_desc(16), [1, 2]),
        (texture_desc(8).with_label("layer"), [1, 2]),
    ] {
        let mut cache = ScheduledCache::default();
        compile(&mut cache, frame(texture_desc(8), color, [1, 2]));
        let (_, compiled) = compile(&mut cache, frame(layer, color, kept));

        let reuse = ScheduleReuse {
            allocation: false,
            ..ALL_LAYERS
        };
        assert_eq!(cache.schedules.reuse, reuse);
        let keys = [1, 2].map(|handle| compiled.texture_stable_keys[&TextureHandle(handle)]);
        assert_eq!(keys, kept.map(PersistentTextureKey::Generic));
    }
}
