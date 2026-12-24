use super::*;
use crate::view::frame_graph::schedule::rewrite::{ForwardingRefusal, SurfaceForwarding};

const PRESENT: u64 = 100;
const COLOR: ResourceId = ResourceId::Declared(0);
const DEPTH: ResourceId = ResourceId::Declared(1);

pub(super) fn cleared(alpha: f64) -> TargetClear {
    TargetClear {
        color: Some([0.1, 0.2, 0.3, alpha]),
        depth: Some(1.0),
        stencil: Some(0),
    }
}

/// A frame that clears and draws a root texture, then copies it to the
/// surface.
pub(super) fn root_scene() -> Scene {
    let mut scene = Scene::new();
    let color = scene.transient(color_desc());
    let depth = scene.transient(depth_stencil_desc());
    assert_eq!((color, depth), (COLOR, DEPTH));
    scene.target(
        ROOT,
        color,
        Some(depth),
        vec![
            ListEntry::Clear(cleared(1.0)),
            ListEntry::Command(Box::new(draw(1, READ, READ))),
            // A pass of its own.
            ListEntry::Command(Box::new(
                draw(2, READ, READ).with_permits(Permits::ORDER_BY_RESOURCES),
            )),
        ],
    );
    scene.sequence(vec![
        SequenceItem::Target(ROOT),
        SequenceItem::Pass(present(PRESENT, color)),
    ]);
    scene
}

fn present_work(scene: &mut Scene) -> &mut Work {
    match scene.input.sequence.last_mut() {
        Some(SequenceItem::Pass(work)) => work,
        _ => panic!("the present is last"),
    }
}

/// Makes the copy to the surface divide by alpha.
pub(super) fn unpremultiply(scene: &mut Scene) {
    present_work(scene).full_target_copy = Some(TargetCopy {
        source: COLOR,
        conversion: CopyConversion::Unpremultiply,
    });
}

/// Adds a pass between the root target and the present.
fn before_present(scene: &mut Scene, work: Work) {
    scene.input.sequence.insert(1, SequenceItem::Pass(work));
}

pub(super) fn redeclare(scene: &mut Scene, position: usize, desc: TextureDesc) {
    scene.input.resources[position].desc = ResourceDesc::Texture(desc);
}

#[test]
fn the_root_is_drawn_straight_into_the_surface() {
    let mut scene = root_scene();
    unpremultiply(&mut scene);
    // Presenting is itself an external output.
    let present = present_work(&mut scene);
    present.desc.side_effects = SideEffects::EXTERNAL_OUTPUT;
    present.request_pending = true;
    let schedule = scene.schedule();

    let forwarding = SurfaceForwarding {
        color: COLOR,
        depth_stencil: Some(DEPTH),
        rebound_passes: vec![0, 1],
        removed_pass: pass_of(&schedule, PRESENT),
        new_root: 1,
    };
    assert_eq!(schedule.rewrite, Ok(Rc::new(forwarding)));
    assert_eq!(steps(&schedule), [[0], [1]]);
    let resources: Vec<_> = schedule
        .plan
        .resource_spans
        .iter()
        .map(|span| span.resource)
        .collect();
    assert_eq!(
        resources,
        [ResourceId::SurfaceColor, ResourceId::SurfaceDepthStencil]
    );
    for step in &schedule.plan.steps {
        let ExecuteStep::Render(group) = step else {
            panic!("every step draws");
        };
        assert_eq!(group.ops.colors[0].resource, ResourceId::SurfaceColor);
        assert_eq!(group.ops.colors[0].store_op, AttachmentStoreOp::Store);
    }
}

#[test]
fn textures_allocated_with_different_sizes_fit_once_the_surface_replaces_them() {
    let mut scene = Scene::new();
    let small =
        |desc: TextureDesc| TextureDesc::new(50, 50, desc.format(), wgpu::TextureDimension::D2);
    let color = scene.transient(small(color_desc()));
    let depth = scene.transient(small(depth_stencil_desc()).with_exact_extent());
    let clears_depth = WriteAccess::Depth {
        load_op: AttachmentLoadOp::Clear(1.0),
        store_op: AttachmentStoreOp::Store,
    };
    scene.sequence(vec![
        SequenceItem::Pass(color_pass(1, color, clear()).writes(depth, clears_depth)),
        SequenceItem::Pass(present(PRESENT, color)),
    ]);
    assert!(scene.schedule().mismatches.contains_key(&0));

    let surface = scene.input.surface.as_mut().unwrap();
    (surface.width, surface.height) = (50, 50);
    let schedule = scene.schedule();
    assert!(schedule.rewrite.is_ok());
    assert!(schedule.mismatches.is_empty());
}

#[test]
fn translucent_clears_keep_the_copy_without_changing_the_structure() {
    let schedule_with = |alpha| {
        let mut scene = root_scene();
        unpremultiply(&mut scene);
        scene.change_entries(0, |entries| entries[0] = ListEntry::Clear(cleared(alpha)));
        scene.schedule()
    };
    let opaque = schedule_with(1.0);
    let translucent = schedule_with(0.5);

    assert!(opaque.rewrite.is_ok());
    assert_eq!(translucent.rewrite, Err(ForwardingRefusal::AlphaMayChange));
    let present = pass_of(&translucent, PRESENT);
    assert_eq!(translucent.plan.order.last(), Some(&present));
    assert_eq!(
        opaque.structure.constraints,
        translucent.structure.constraints
    );
}

#[test]
fn each_condition_keeps_the_copy() {
    use ForwardingRefusal as Refusal;

    let cases: [(Refusal, fn(&mut Scene)); 14] = [
        (Refusal::NoSurface, |scene| {
            // Without a surface there is nothing to copy to either.
            scene.input.surface = None;
            scene.input.sequence.pop();
        }),
        (Refusal::NoSingleSurfaceCopy, |scene| {
            present_work(scene).full_target_copy = None;
        }),
        (Refusal::CopyDoesMore, |scene| {
            let mask = scene.persistent(color_desc());
            let read = ResourceRead {
                resource: mask,
                usage: ResourceUsage::SampledRead,
            };
            present_work(scene).desc.resources.reads.push(read);
        }),
        (Refusal::SourceOutlivesCopy, |scene| {
            scene.input.resources[0].lifetime = ResourceLifetime::Persistent;
        }),
        (Refusal::SourceDiffersFromSurface, |scene| {
            redeclare(scene, 0, color_desc().with_origin(1, 0));
        }),
        (Refusal::SourceOrSurfaceShared, |scene| {
            let reader = compute(3).reads(COLOR, ResourceUsage::SampledRead);
            before_present(scene, reader.requested());
        }),
        (Refusal::WriterDrawsMore, |scene| {
            let second = scene.transient(color_desc());
            let writer = color_pass(3, COLOR, load()).writes(second, WriteAccess::Color(clear()));
            before_present(scene, writer);
        }),
        (Refusal::NotStartedByClear, |scene| {
            let clear = TargetClear {
                color: None,
                ..cleared(1.0)
            };
            scene.change_entries(0, |entries| entries[0] = ListEntry::Clear(clear));
        }),
        (Refusal::WriterNotCopied, |scene| {
            let replaced = draw(3, READ, READ).requested();
            scene.change_entries(0, |entries| {
                entries.insert(0, ListEntry::Command(Box::new(replaced)));
            });
        }),
        (Refusal::AlphaMayChange, |scene| {
            unpremultiply(scene);
            scene.change_entries(0, |entries| {
                if let ListEntry::Command(work) = &mut entries[1] {
                    work.alpha_effect = ColorAlphaEffect::Unknown;
                }
            });
        }),
        (Refusal::DepthStencilOutlivesWriters, |scene| {
            scene.input.resources[1].lifetime = ResourceLifetime::Persistent;
        }),
        (Refusal::DepthStencilDiffersFromSurface, |scene| {
            let desc = TextureDesc::new(
                64,
                64,
                wgpu::TextureFormat::Depth32FloatStencil8,
                wgpu::TextureDimension::D2,
            );
            redeclare(scene, 1, desc);
        }),
        (Refusal::DepthStencilShared, |scene| {
            let reader = compute(3).reads(DEPTH, ResourceUsage::SampledRead);
            before_present(scene, reader.requested());
        }),
        (Refusal::DepthStencilNotCleared, |scene| {
            let clear = TargetClear {
                stencil: None,
                ..cleared(1.0)
            };
            scene.change_entries(0, |entries| entries[0] = ListEntry::Clear(clear));
        }),
    ];
    for (refusal, change) in cases {
        let mut scene = root_scene();
        change(&mut scene);
        assert_eq!(scene.schedule().rewrite, Err(refusal));
    }
}
