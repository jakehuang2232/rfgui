//! Describes the graph's declared passes and command lists to the scheduler.

use super::*;
use crate::view::frame_graph::render_command::ListEntries;
use crate::view::frame_graph::schedule::command::{
    CommandResources, CommandTarget, Permits, RenderCommandDesc, ResourceRead, ResourceWrite,
    SideEffects, WriteAccess,
};
use crate::view::frame_graph::schedule::input::{
    ListEntry, ResourceDecl, ResourceDesc, ScheduleInput, SequenceItem, TargetClear, TargetCopy,
    TargetId, TargetList, Work,
};

/// Keeps the ids of commands apart from those of passes, which are indices.
const COMMAND_ID: u64 = 1 << 63;

impl FrameGraph {
    /// What the passes declared in `setup`, in the order they were added, and
    /// the lists where they were placed among them.
    pub(super) fn schedule_input(&self) -> Result<ScheduleInput, FrameGraphError> {
        let mut works: Vec<_> = self
            .passes
            .iter()
            .enumerate()
            .map(|(index, node)| self.pass_work(index, node))
            .collect();
        for sink in &self.external_sinks {
            let work = match sink.target {
                ExternalSinkTarget::Pass(pass) => works.get_mut(pass.0).ok_or(
                    FrameGraphError::MissingOutput("external sink references an unknown pass"),
                )?,
                // The last writer leaves what the sink takes.
                ExternalSinkTarget::Resource(handle) => {
                    let resource = self.resource_id(handle);
                    works
                        .iter_mut()
                        .rev()
                        .find(|work| {
                            let writes = &work.desc.resources.writes;
                            writes.iter().any(|write| write.resource == resource)
                        })
                        .ok_or(FrameGraphError::MissingInput(
                            "external sink source has no producer",
                        ))?
                }
            };
            work.desc.side_effects |= SideEffects::EXTERNAL_OUTPUT;
            work.request_pending = true;
        }

        let mut generators = Vec::new();
        let mut sequence = Vec::new();
        let mut placements = self.command_lists.placements.iter().peekable();
        for (index, work) in works.into_iter().enumerate() {
            while let Some((_, target)) = placements.next_if(|(before, _)| *before <= index) {
                sequence.push(SequenceItem::Target(*target));
            }
            if self.command_lists.generators.contains(&index) {
                generators.push(work);
            } else {
                sequence.push(SequenceItem::Pass(work));
            }
        }
        sequence.extend(placements.map(|&(_, target)| SequenceItem::Target(target)));

        let textures = self.textures.iter().cloned().map(ResourceDesc::Texture);
        let buffers = self.buffers.iter().map(|_| ResourceDesc::Buffer);
        let metadata = self.texture_metadata.iter().chain(&self.buffer_metadata);
        Ok(ScheduleInput {
            surface: self.surface_desc,
            resources: textures
                .chain(buffers)
                .zip(metadata)
                .zip(0..)
                .map(|((desc, metadata), id)| ResourceDecl {
                    id,
                    desc,
                    lifetime: metadata.lifetime,
                    stable_key: metadata.stable_key,
                })
                .collect(),
            targets: self.target_lists(),
            generators,
            sequence,
        })
    }

    fn target_lists(&self) -> Vec<TargetList> {
        let lists = &self.command_lists;
        let texture = |TextureHandle(id)| ResourceId::Declared(id);
        lists
            .targets
            .iter()
            .zip(0..)
            .map(|(list, id)| {
                let depth_stencil = list.depth_stencil;
                let clear = TargetClear {
                    color: Some(list.clear),
                    depth: depth_stencil.map(|_| 1.0),
                    stencil: depth_stencil.map(|_| 0),
                };
                let commands = (0..list.len()).map(|position| {
                    if let Some((depth, stencil, mask)) = list.plain_access(position) {
                        return ListEntry::Plain {
                            depth: depth_stencil.map(|_| depth),
                            stencil: depth_stencil.map(|_| stencil),
                            mask,
                        };
                    }
                    let work = Box::new(Work {
                        id: WorkId(COMMAND_ID | u64::from(id) << 32 | position as u64),
                        kind: PassKind::Graphics,
                        desc: list.describe(position),
                        request_pending: false,
                        alpha_effect: ColorAlphaEffect::PreservesOpaque,
                        full_target_copy: None,
                    });
                    match list.child(position, &lists.targets_by_color) {
                        Some(child) => ListEntry::Composite { child, work },
                        None => ListEntry::Command(work),
                    }
                });
                let new = || {
                    let entries = std::iter::once(ListEntry::Clear(clear)).chain(commands);
                    Rc::<[_]>::from_iter(entries)
                };
                let last = list.entries.take().filter(|last| last.clear == clear);
                let last = last.unwrap_or_else(|| {
                    let entries = new();
                    // Any other entry names what only this graph has.
                    let is_plain = |entry: &_| matches!(entry, ListEntry::Plain { .. });
                    ListEntries {
                        clear,
                        is_lasting: entries[1..].iter().all(is_plain),
                        entries,
                    }
                });
                let entries = Rc::clone(&last.entries);
                if last.is_lasting {
                    list.entries.set(Some(last));
                }
                TargetList {
                    id: TargetId(id),
                    color: texture(list.color),
                    depth_stencil: depth_stencil.map(texture),
                    entries,
                }
            })
            .collect()
    }

    pub(super) fn pass_work(&self, index: usize, node: &PassNode) -> Work {
        let graphics = match &node.descriptor.details {
            PassDetails::Graphics(graphics) => Some(graphics),
            PassDetails::Compute(_) | PassDetails::Transfer(_) => None,
        };
        let mut resources = CommandResources {
            reads: Vec::new(),
            writes: Vec::new(),
            target: CommandTarget::Own,
        };
        if let Some(graphics) = graphics {
            add_attachments(graphics, &mut resources);
        }
        self.add_bindings(&node.usages, &mut resources);

        let mut desc = RenderCommandDesc::new(resources);
        let mergeable = graphics
            .is_some_and(|graphics| graphics.merge_policy == GraphicsPassMergePolicy::Mergeable);
        desc.permits.set(Permits::MERGE, mergeable);
        desc.permits.set(
            Permits::ORDER_BY_RESOURCES,
            node.declarations.ordered_by_resources,
        );
        desc.side_effects
            .set(SideEffects::OPAQUE_TO_GRAPH, node.declarations.always_runs);
        Work {
            id: WorkId(index as u64),
            kind: node.descriptor.kind,
            desc,
            request_pending: node.declarations.always_runs,
            alpha_effect: graphics.map_or(ColorAlphaEffect::Unknown, |graphics| {
                graphics.color_alpha_effect
            }),
            full_target_copy: graphics
                .and_then(|graphics| graphics.full_target_copy)
                .map(|copy| TargetCopy {
                    source: ResourceId::Declared(copy.source.0),
                    conversion: copy.conversion,
                }),
        }
    }

    /// Everything a pass uses other than its attachments.
    fn add_bindings(&self, usages: &[PassResourceUsage], resources: &mut CommandResources) {
        // `prepare` fills a buffer in the pass that creates it, unless the GPU
        // does. Uploads run before every pass, so what else the pass does with
        // it adds nothing to the write.
        let is_uploaded = |handle: ResourceHandle| {
            matches!(handle, ResourceHandle::Buffer(_))
                && usages
                    .iter()
                    .any(|usage| usage.resource == handle && usage.usage == ResourceUsage::Produced)
                && !usages.iter().any(|usage| {
                    usage.resource == handle
                        && matches!(
                            usage.usage,
                            ResourceUsage::CopyDst | ResourceUsage::StorageWrite
                        )
                })
        };
        for usage in usages {
            let resource = self.resource_id(usage.resource);
            if is_uploaded(usage.resource) {
                if usage.usage == ResourceUsage::Produced {
                    resources.writes.push(ResourceWrite {
                        resource,
                        access: WriteAccess::Buffer {
                            keeps_contents: false,
                        },
                    });
                }
                continue;
            }
            // The builders cannot say that a write replaces everything.
            let keeps_contents = true;
            let access = match usage.usage {
                // Creating a texture gives it no contents, and attachments
                // come from the descriptor.
                ResourceUsage::Produced
                | ResourceUsage::ColorAttachmentWrite
                | ResourceUsage::DepthRead
                | ResourceUsage::DepthWrite
                | ResourceUsage::StencilRead
                | ResourceUsage::StencilWrite => continue,
                ResourceUsage::BufferWrite => WriteAccess::Buffer { keeps_contents },
                ResourceUsage::CopyDst => WriteAccess::Copy { keeps_contents },
                ResourceUsage::StorageWrite => WriteAccess::Storage { keeps_contents },
                ResourceUsage::SampledRead
                | ResourceUsage::CopySrc
                | ResourceUsage::UniformRead
                | ResourceUsage::VertexRead
                | ResourceUsage::IndexRead
                | ResourceUsage::StorageRead => {
                    resources.reads.push(ResourceRead {
                        resource,
                        usage: usage.usage,
                    });
                    continue;
                }
            };
            resources.writes.push(ResourceWrite { resource, access });
        }
    }
}

fn add_attachments(graphics: &GraphicsPassDescriptor, resources: &mut CommandResources) {
    for color in &graphics.color_attachments {
        let resource = match color.target {
            AttachmentTarget::Surface => {
                resources.target = CommandTarget::Surface;
                ResourceId::SurfaceColor
            }
            AttachmentTarget::Texture(handle) => ResourceId::Declared(handle.0),
        };
        resources.writes.push(ResourceWrite {
            resource,
            access: WriteAccess::Color(GraphicsColorAttachmentOps {
                load_op: color.load_op,
                store_op: color.store_op,
            }),
        });
    }
    let Some(attachment) = graphics.depth_stencil_attachment else {
        return;
    };
    let resource = match attachment.target {
        AttachmentTarget::Surface => ResourceId::SurfaceDepthStencil,
        AttachmentTarget::Texture(handle) => ResourceId::Declared(handle.0),
    };
    let depth = attachment.depth.map(|depth| {
        let access = WriteAccess::Depth {
            load_op: depth.load_op,
            store_op: depth.store_op,
        };
        (depth.usage, access)
    });
    let stencil = attachment.stencil.map(|stencil| {
        let access = WriteAccess::Stencil {
            load_op: stencil.load_op,
            store_op: stencil.store_op,
        };
        (stencil.usage, access)
    });
    for (usage, access) in depth.into_iter().chain(stencil) {
        if matches!(usage, ResourceUsage::DepthRead | ResourceUsage::StencilRead) {
            resources.reads.push(ResourceRead { resource, usage });
        } else {
            resources.writes.push(ResourceWrite { resource, access });
        }
    }
}
