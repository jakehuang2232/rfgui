//! Takes in passes from outside that only draw one texture. They are checked
//! on their own first: an input the scheduler refuses has no schedule at all,
//! and theirs must not cost the frame.

use super::*;
use crate::view::frame_graph::schedule::cache::ScheduleCache;
use crate::view::frame_graph::schedule::command::{
    CommandResources, CommandTarget, RenderCommandDesc, ResourceRead, SideEffects, WriteAccess,
};
use crate::view::frame_graph::schedule::input::{
    ResourceDecl, ResourceDesc, ScheduleInput, SequenceItem, Work,
};
use crate::view::frame_graph::slot::OutSlot;
use crate::view::frame_graph::texture_resource::TextureResource;

/// Stands for what reads the texture in the end.
const READER: WorkId = WorkId(u64::MAX);

/// How much a graph held at some point.
pub(crate) struct GraphMark {
    passes: usize,
    textures: usize,
    buffers: usize,
}

impl FrameGraph {
    pub(crate) fn mark(&self) -> GraphMark {
        GraphMark {
            passes: self.passes.len(),
            textures: self.textures.len(),
            buffers: self.buffers.len(),
        }
    }

    /// Removes the passes and resources added since `start`.
    pub(crate) fn roll_back(&mut self, start: GraphMark) {
        self.passes.truncate(start.passes);
        self.textures.truncate(start.textures);
        self.texture_metadata.truncate(start.textures);
        self.buffers.truncate(start.buffers);
        self.buffer_metadata.truncate(start.buffers);
    }

    /// Makes generators of the passes added since `start`, which are to draw
    /// `output` from nothing but what was declared since then. Returns what
    /// is wrong with them otherwise.
    pub(crate) fn adopt_generators(
        &mut self,
        start: &GraphMark,
        output: OutSlot<TextureResource, ()>,
    ) -> Result<(), String> {
        let added = start.passes..self.passes.len();
        let set_up = catch_unwind(AssertUnwindSafe(|| self.set_up(added.clone())));
        let errors = set_up.map_err(|payload| {
            let reason = panic_message(&*payload);
            format!("setting up its passes failed ({reason})")
        })?;
        if let Some(error) = errors.first() {
            return Err(format!("its passes are not valid: {error:?}"));
        }
        for node in &mut self.passes[added.clone()] {
            // Setting it up again would declare everything twice.
            node.is_set_up = true;
            node.declarations.ordered_by_resources = true;
            validate_pass_descriptor(&node.descriptor, &self.textures)
                .map_err(|error| format!("its passes are not valid: {error:?}"))?;
        }
        let output = output.handle().ok_or("it has no output")?;
        let input = self.generators_alone(start, output);
        // Each texture has one writer, so there is nothing yet to go on from.
        for work in &input.generators {
            let writes = &work.desc.resources.writes;
            let loads = writes.iter().find(|write| {
                let access = write.access;
                let is_attachment = matches!(
                    access,
                    WriteAccess::Color(_) | WriteAccess::Depth { .. } | WriteAccess::Stencil { .. }
                );
                is_attachment && access.keeps_contents()
            });
            if let Some(write) = loads {
                return Err(self.describe_refusal(&ScheduleError::MissingWriter {
                    reader: Unit::Work(work.id),
                    resource: write.resource,
                }));
            }
        }
        ScheduleCache::default()
            .schedule(&input)
            .map_err(|error| self.describe_refusal(&error))?;
        self.command_lists.generators.extend(added);
        Ok(())
    }

    /// A frame with nothing but the passes added since `start` and one that
    /// reads `output`.
    fn generators_alone(&self, start: &GraphMark, output: TextureHandle) -> ScheduleInput {
        let textures = (start.textures..self.textures.len()).map(|id| TextureHandle(id as u32));
        let textures = std::iter::once(output).chain(textures).map(|handle| {
            let desc = self.textures[handle.0 as usize].clone();
            (ResourceHandle::Texture(handle), ResourceDesc::Texture(desc))
        });
        let buffers = (start.buffers..self.buffers.len())
            .map(|id| ResourceHandle::Buffer(BufferHandle(id as u32)))
            .map(|handle| (handle, ResourceDesc::Buffer));
        let declare = |(handle, desc)| {
            let ResourceId::Declared(id) = self.resource_id(handle) else {
                unreachable!("only the surface is not declared");
            };
            ResourceDecl {
                id,
                desc,
                // Also the output: what an earlier frame left in it does not
                // count.
                lifetime: ResourceLifetime::Transient,
                stable_key: None,
            }
        };
        let mut reader = RenderCommandDesc::new(CommandResources {
            reads: vec![ResourceRead {
                resource: self.resource_id(ResourceHandle::Texture(output)),
                usage: ResourceUsage::SampledRead,
            }],
            writes: Vec::new(),
            target: CommandTarget::Own,
        });
        reader.side_effects = SideEffects::EXTERNAL_OUTPUT;
        let works = self.passes.iter().enumerate().skip(start.passes);
        ScheduleInput {
            resources: textures.chain(buffers).map(declare).collect(),
            generators: works
                .map(|(index, node)| self.pass_work(index, node))
                .collect(),
            sequence: vec![SequenceItem::Pass(Work {
                id: READER,
                kind: PassKind::Compute,
                desc: reader,
                request_pending: true,
                alpha_effect: ColorAlphaEffect::Unknown,
                full_target_copy: None,
            })],
            ..ScheduleInput::default()
        }
    }

    fn describe_refusal(&self, error: &ScheduleError) -> String {
        let pass = |WorkId(id): WorkId| {
            let node = self.passes.get(id as usize);
            node.map_or("a pass", |node| node.descriptor.name)
        };
        let resource = |resource| match self.resource_handle(resource) {
            Some(ResourceHandle::Texture(handle)) => {
                let label = self.texture(handle).and_then(TextureDesc::label);
                format!("the texture {:?}", label.unwrap_or_default())
            }
            Some(ResourceHandle::Buffer(_)) => "a buffer".into(),
            None => "the surface".into(),
        };
        match *error {
            ScheduleError::MissingWriter {
                reader: Unit::Work(READER),
                ..
            } => "no pass draws its output".into(),
            ScheduleError::MissingWriter {
                reader: Unit::Work(reader),
                resource: read,
            } => format!(
                "{} uses {} before anything is in it",
                pass(reader),
                resource(read)
            ),
            ScheduleError::MultipleGenerators(written) => {
                format!("more than one pass writes {}", resource(written))
            }
            ScheduleError::GeneratorCycle(id) => format!("{} needs its own output", pass(id)),
            ScheduleError::UnknownResource(ResourceId::Declared(_)) => {
                "a pass uses a resource that is not its source's".into()
            }
            ScheduleError::UnknownResource(_) => "a pass uses the surface".into(),
            ref other => format!("its passes have no order: {other:?}"),
        }
    }
}
