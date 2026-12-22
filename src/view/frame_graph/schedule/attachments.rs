//! The attachments of a logical pass, as declared and as they will load.

use super::command::{CommandTarget, WriteAccess};
use super::error::{AttachmentMismatch, ScheduleError};
use super::input::{Aspects, InputIndex, ResourceId, TargetClear, Work};
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, AttachmentStoreOp, GraphicsColorAttachmentOps, ResourceUsage,
    TextureAspectState,
};

/// What a texture holds when nothing has drawn into it yet.
const EMPTY_COLOR: [f64; 4] = [0.0; 4];
const EMPTY_DEPTH: f32 = 1.0;
const EMPTY_STENCIL: u32 = 0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorAttachment {
    pub resource: ResourceId,
    pub declared: GraphicsColorAttachmentOps,
    /// `declared.load_op`, or a clear when there was nothing to load.
    pub load_op: AttachmentLoadOp<[f64; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AspectAttachment<V> {
    pub declared_load_op: AttachmentLoadOp<V>,
    /// `declared_load_op`, or a clear when there was nothing to load.
    pub load_op: AttachmentLoadOp<V>,
    /// `Discard` gives up contents that would otherwise outlive the frame.
    pub declared_store_op: AttachmentStoreOp,
    pub access: TextureAspectState,
}

impl<V: Copy> AspectAttachment<V> {
    fn new(
        load_op: AttachmentLoadOp<V>,
        store_op: AttachmentStoreOp,
        access: TextureAspectState,
    ) -> Self {
        Self {
            declared_load_op: load_op,
            load_op,
            declared_store_op: store_op,
            access,
        }
    }

    /// An aspect of a list's target: loaded, or cleared to `clear`.
    fn in_list(clear: Option<V>, access: Option<TextureAspectState>) -> Option<Self> {
        let store = AttachmentStoreOp::Store;
        match (clear, access) {
            (Some(value), _) => Some(Self::new(
                AttachmentLoadOp::Clear(value),
                store,
                TextureAspectState::Write,
            )),
            (None, Some(access)) => Some(Self::new(AttachmentLoadOp::Load, store, access)),
            (None, None) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DepthStencilAttachment {
    pub resource: ResourceId,
    pub depth: Option<AspectAttachment<f32>>,
    pub stencil: Option<AspectAttachment<u32>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PassAttachments {
    pub colors: Vec<ColorAttachment>,
    pub depth_stencil: Option<DepthStencilAttachment>,
    pub sample_count: u32,
    /// Set when the attachments do not fit together. The pass cannot be drawn,
    /// but keeps its place so that the rest of the frame is.
    pub mismatch: Option<AttachmentMismatch>,
}

/// What two passes must agree on to share a render pass, going only by what
/// they declared. How they store and resolve is derived from who reads the
/// result, so it never keeps passes apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AttachmentShape {
    colors: Vec<ResourceId>,
    depth_stencil: Option<ResourceId>,
    /// Whether depth and stencil are attached.
    aspects: (bool, bool),
    sample_count: u32,
}

impl PassAttachments {
    /// The attachments of a list entry that draws into its target.
    pub(super) fn for_target(
        index: &InputIndex<'_>,
        target: usize,
        clear: TargetClear,
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
    ) -> Self {
        let list = &index.input.targets[target];
        let load_op = clear
            .color
            .map_or(AttachmentLoadOp::Load, AttachmentLoadOp::Clear);
        let depth = AspectAttachment::in_list(clear.depth, depth);
        let stencil = AspectAttachment::in_list(clear.stencil, stencil);
        Self {
            colors: vec![ColorAttachment {
                resource: list.color,
                declared: GraphicsColorAttachmentOps {
                    load_op,
                    store_op: AttachmentStoreOp::Store,
                },
                load_op,
            }],
            depth_stencil: list
                .depth_stencil
                .filter(|_| depth.is_some() || stencil.is_some())
                .map(|resource| DepthStencilAttachment {
                    resource,
                    depth,
                    stencil,
                }),
            sample_count: index.resources[index.target_slots[target].color].sample_count,
            mismatch: None,
        }
    }

    /// The attachments work outside a list's target declares, or `None` when
    /// it declares none.
    pub(super) fn for_work(
        index: &InputIndex<'_>,
        work: &Work,
    ) -> Result<Option<Self>, ScheduleError> {
        let mut colors = Vec::new();
        let mut depth_stencil: Option<DepthStencilAttachment> = None;
        let mut first_slot = None;
        let mut mismatch = None;
        let mut attach = |resource: ResourceId| -> Result<(), ScheduleError> {
            let slot = index.slot(resource)?;
            let first_slot = *first_slot.get_or_insert(slot);
            mismatch = mismatch.or_else(|| index.attachment_mismatch(first_slot, slot));
            Ok(())
        };
        let mut attach_depth_stencil = |resource: ResourceId,
                                        depth: Option<AspectAttachment<f32>>,
                                        stencil: Option<AspectAttachment<u32>>|
         -> Result<(), ScheduleError> {
            attach(resource)?;
            let attachment = depth_stencil.get_or_insert(DepthStencilAttachment {
                resource,
                depth: None,
                stencil: None,
            });
            if attachment.resource != resource {
                return Err(ScheduleError::AttachmentPairing(resource));
            }
            attachment.depth = attachment.depth.or(depth);
            attachment.stencil = attachment.stencil.or(stencil);
            Ok(())
        };
        for write in &work.desc.resources.writes {
            match write.access {
                WriteAccess::Depth { load_op, store_op } => {
                    let depth = AspectAttachment::new(load_op, store_op, TextureAspectState::Write);
                    attach_depth_stencil(write.resource, Some(depth), None)?;
                }
                WriteAccess::Stencil { load_op, store_op } => {
                    let stencil =
                        AspectAttachment::new(load_op, store_op, TextureAspectState::Write);
                    attach_depth_stencil(write.resource, None, Some(stencil))?;
                }
                _ => {}
            }
        }
        for read in &work.desc.resources.reads {
            let store = AttachmentStoreOp::Store;
            let access = TextureAspectState::Read;
            match read.usage {
                ResourceUsage::DepthRead => {
                    let depth = AspectAttachment::new(AttachmentLoadOp::Load, store, access);
                    attach_depth_stencil(read.resource, Some(depth), None)?;
                }
                ResourceUsage::StencilRead => {
                    let stencil = AspectAttachment::new(AttachmentLoadOp::Load, store, access);
                    attach_depth_stencil(read.resource, None, Some(stencil))?;
                }
                _ => {}
            }
        }
        for write in &work.desc.resources.writes {
            if let WriteAccess::Color(ops) = write.access {
                attach(write.resource)?;
                colors.push(ColorAttachment {
                    resource: write.resource,
                    declared: ops,
                    load_op: ops.load_op,
                });
            }
        }
        let Some(first_slot) = first_slot else {
            return Ok(None);
        };
        Ok(Some(Self {
            colors,
            depth_stencil,
            sample_count: index.resources[first_slot].sample_count,
            mismatch,
        }))
    }

    /// Turns the loads of `aspects` of `resource` into clears, because there
    /// is nothing to load.
    pub(super) fn clear_empty(&mut self, resource: ResourceId, aspects: Aspects) {
        if aspects.contains(Aspects::COLOR) {
            for color in &mut self.colors {
                if color.resource == resource {
                    color.load_op = AttachmentLoadOp::Clear(EMPTY_COLOR);
                }
            }
        }
        let Some(attachment) = self
            .depth_stencil
            .as_mut()
            .filter(|attachment| attachment.resource == resource)
        else {
            return;
        };
        if aspects.contains(Aspects::DEPTH)
            && let Some(depth) = &mut attachment.depth
        {
            depth.load_op = AttachmentLoadOp::Clear(EMPTY_DEPTH);
        }
        if aspects.contains(Aspects::STENCIL)
            && let Some(stencil) = &mut attachment.stencil
        {
            stencil.load_op = AttachmentLoadOp::Clear(EMPTY_STENCIL);
        }
    }

    /// Widens the depth and stencil access to include that of a command
    /// joining the pass.
    pub(super) fn include_access(&mut self, target: CommandTarget) {
        let (depth, stencil) = target.depth_stencil();
        let Some(attachment) = &mut self.depth_stencil else {
            return;
        };
        if depth == Some(TextureAspectState::Write)
            && let Some(attached) = &mut attachment.depth
        {
            attached.access = TextureAspectState::Write;
        }
        if stencil == Some(TextureAspectState::Write)
            && let Some(attached) = &mut attachment.stencil
        {
            attached.access = TextureAspectState::Write;
        }
    }

    /// Whether anything is cleared when the pass begins. Such a pass can only
    /// be the first one in a render pass.
    pub(super) fn clears(&self) -> bool {
        fn is_clear<V>(load_op: &AttachmentLoadOp<V>) -> bool {
            matches!(load_op, AttachmentLoadOp::Clear(_))
        }
        self.colors.iter().any(|color| is_clear(&color.load_op))
            || self.depth_stencil.is_some_and(|attachment| {
                attachment
                    .depth
                    .is_some_and(|depth| is_clear(&depth.load_op))
                    || attachment
                        .stencil
                        .is_some_and(|stencil| is_clear(&stencil.load_op))
            })
    }

    /// Whether depth and stencil are attached.
    pub(super) fn aspects(&self) -> (bool, bool) {
        self.depth_stencil.map_or((false, false), |attachment| {
            (attachment.depth.is_some(), attachment.stencil.is_some())
        })
    }

    pub(super) fn attaches(&self, resource: ResourceId) -> bool {
        self.colors.iter().any(|color| color.resource == resource)
            || self
                .depth_stencil
                .is_some_and(|attachment| attachment.resource == resource)
    }

    pub(super) fn shape(&self) -> AttachmentShape {
        AttachmentShape {
            colors: self.colors.iter().map(|color| color.resource).collect(),
            depth_stencil: self.depth_stencil.map(|attachment| attachment.resource),
            aspects: self.aspects(),
            sample_count: self.sample_count,
        }
    }

    /// Points the attachments using `from` at `to`.
    pub(super) fn rebind(&mut self, from: ResourceId, to: ResourceId) {
        for color in &mut self.colors {
            if color.resource == from {
                color.resource = to;
            }
        }
        if let Some(attachment) = &mut self.depth_stencil
            && attachment.resource == from
        {
            attachment.resource = to;
        }
    }
}
