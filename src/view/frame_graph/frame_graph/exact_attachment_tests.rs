use super::*;

fn allocations(
    exact: bool,
    sharing: TextureSharing,
    second_size: [u32; 2],
) -> (AllocationId, AllocationId) {
    let mut graph = FrameGraph::new();
    for size in [[48, 120], second_size] {
        let desc = TextureDesc::new(
            size[0],
            size[1],
            wgpu::TextureFormat::Depth32FloatStencil8,
            wgpu::TextureDimension::D2,
        );
        graph.textures.push(if exact {
            desc.with_exact_extent()
        } else {
            desc
        });
    }
    let resources = (0..2)
        .map(|index| CompiledResource {
            handle: ResourceHandle::Texture(TextureHandle(index)),
            stable_key: None,
            kind: ResourceKind::Texture,
            allocation_class: AllocationClass::Texture,
            lifetime: ResourceLifetime::Transient,
            first_use_pass_index: index as usize,
            last_use_pass_index: index as usize,
            producer_passes: Vec::new(),
            consumer_passes: Vec::new(),
            allocation_id: None,
            allocation_owner: AllocationOwner::AllocatorManaged,
            external_binding: None,
        })
        .collect::<Vec<_>>();
    let (_, ids, _) = build_allocation_plan(
        &resources,
        &[],
        &[],
        &TextureBindings::default(),
        |handle| graph.slot_desc(handle, sharing),
        |_| None,
    );
    (ids[&TextureHandle(0)], ids[&TextureHandle(1)])
}

#[test]
fn exact_attachments_share_only_identical_extents() {
    let (first, smaller) = allocations(true, TextureSharing::Fitting, [20, 16]);
    assert_ne!(
        first, smaller,
        "depth must not inherit a larger attachment extent"
    );
    let (first, same) = allocations(true, TextureSharing::Fitting, [48, 120]);
    assert_eq!(
        first, same,
        "disjoint exact attachments can still share storage"
    );
    let (first, smaller) = allocations(false, TextureSharing::Fitting, [20, 16]);
    assert_eq!(
        first, smaller,
        "ordinary scratch allocation keeps larger-fit reuse"
    );
}

#[test]
fn textures_sharing_by_extent_keep_the_extent_they_would_have_alone() {
    // Both are allocated as 64 by 128.
    let (first, same) = allocations(false, TextureSharing::SameExtent, [33, 65]);
    assert_eq!(first, same);
    let (first, smaller) = allocations(false, TextureSharing::SameExtent, [20, 16]);
    assert_ne!(first, smaller);
}
