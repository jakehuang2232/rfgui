//! The attachments of a logical pass, as declared and as they will load.
//!
//! What they are cleared to is not part of it: see
//! [`ClearValues`](super::values::ClearValues).

use super::error::ScheduleError;
use super::input::{Aspects, InputIndex, ResourceId};
use super::outline::WorkOutline;
use super::summary::Drawing;
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, AttachmentStoreOp, ResourceUsage, TextureAspectState,
};

/// Whether an attachment is loaded or cleared, without the value.
pub(crate) type LoadKind = AttachmentLoadOp<()>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorAttachment {
    pub resource: ResourceId,
    pub declared_load_op: LoadKind,
    /// `declared_load_op`, or a clear when there was nothing to load.
    pub load_op: LoadKind,
    /// `Discard` gives up contents that would otherwise outlive the frame.
    pub declared_store_op: AttachmentStoreOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AspectAttachment {
    pub declared_load_op: LoadKind,
    /// `declared_load_op`, or a clear when there was nothing to load.
    pub load_op: LoadKind,
    /// `Discard` gives up contents that would otherwise outlive the frame.
    pub declared_store_op: AttachmentStoreOp,
    pub access: TextureAspectState,
}

impl AspectAttachment {
    fn new(clears: bool, store_op: AttachmentStoreOp, access: TextureAspectState) -> Self {
        let load_op = load_kind(clears);
        Self {
            declared_load_op: load_op,
            load_op,
            declared_store_op: store_op,
            access,
        }
    }

    /// An aspect of a list's target, if it is cleared or used.
    fn in_list(clears: bool, access: Option<TextureAspectState>) -> Option<Self> {
        let access = if clears {
            Some(TextureAspectState::Write)
        } else {
            access
        };
        access.map(|access| Self::new(clears, AttachmentStoreOp::Store, access))
    }
}

fn load_kind(clears: bool) -> LoadKind {
    if clears {
        AttachmentLoadOp::Clear(())
    } else {
        AttachmentLoadOp::Load
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DepthStencilAttachment {
    pub resource: ResourceId,
    pub depth: Option<AspectAttachment>,
    pub stencil: Option<AspectAttachment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PassAttachments {
    pub colors: Vec<ColorAttachment>,
    pub depth_stencil: Option<DepthStencilAttachment>,
    pub sample_count: u32,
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
    /// The attachments of a run that draws into its list's target.
    pub(super) fn for_target(index: &InputIndex<'_>, target: usize, drawing: &Drawing) -> Self {
        let list = &index.outline.targets[target];
        let load_op = load_kind(drawing.clears(Aspects::COLOR));
        let depth = AspectAttachment::in_list(drawing.clears(Aspects::DEPTH), drawing.depth);
        let stencil = AspectAttachment::in_list(drawing.clears(Aspects::STENCIL), drawing.stencil);
        Self {
            colors: vec![ColorAttachment {
                resource: list.color,
                declared_load_op: load_op,
                load_op,
                declared_store_op: AttachmentStoreOp::Store,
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
        }
    }

    /// The attachments work outside a list's target declares, or `None` when
    /// it declares none.
    pub(super) fn for_work(
        index: &InputIndex<'_>,
        work: &WorkOutline,
    ) -> Result<Option<Self>, ScheduleError> {
        let mut colors = Vec::new();
        let mut depth_stencil: Option<DepthStencilAttachment> = None;
        let mut attach_depth_stencil = |resource: ResourceId,
                                        depth: Option<AspectAttachment>,
                                        stencil: Option<AspectAttachment>|
         -> Result<(), ScheduleError> {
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
        for write in &work.writes {
            let clears = !write.keeps_contents;
            let aspect =
                || AspectAttachment::new(clears, write.store_op, TextureAspectState::Write);
            match write.usage {
                ResourceUsage::DepthWrite => {
                    attach_depth_stencil(write.resource, Some(aspect()), None)?;
                }
                ResourceUsage::StencilWrite => {
                    attach_depth_stencil(write.resource, None, Some(aspect()))?;
                }
                ResourceUsage::ColorAttachmentWrite => colors.push(ColorAttachment {
                    resource: write.resource,
                    declared_load_op: load_kind(clears),
                    load_op: load_kind(clears),
                    declared_store_op: write.store_op,
                }),
                _ => {}
            }
        }
        for read in &work.reads {
            let aspect = AspectAttachment::in_list(false, Some(TextureAspectState::Read));
            match read.usage {
                ResourceUsage::DepthRead => attach_depth_stencil(read.resource, aspect, None)?,
                ResourceUsage::StencilRead => attach_depth_stencil(read.resource, None, aspect)?,
                _ => {}
            }
        }
        let attachments = Self {
            colors,
            depth_stencil,
            sample_count: 1,
        };
        let Some(first) = attachments.resources().next() else {
            return Ok(None);
        };
        Ok(Some(Self {
            sample_count: index.resources[index.slot(first)?].sample_count,
            ..attachments
        }))
    }

    /// Every attached texture, depth/stencil first.
    pub(super) fn resources(&self) -> impl Iterator<Item = ResourceId> + '_ {
        let depth_stencil = self.depth_stencil.map(|attachment| attachment.resource);
        depth_stencil
            .into_iter()
            .chain(self.colors.iter().map(|color| color.resource))
    }

    /// Turns the loads of `aspects` of `resource` into clears, because there
    /// is nothing to load.
    pub(super) fn clear_empty(&mut self, resource: ResourceId, aspects: Aspects) {
        if aspects.contains(Aspects::COLOR) {
            for color in &mut self.colors {
                if color.resource == resource {
                    color.load_op = AttachmentLoadOp::Clear(());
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
            depth.load_op = AttachmentLoadOp::Clear(());
        }
        if aspects.contains(Aspects::STENCIL)
            && let Some(stencil) = &mut attachment.stencil
        {
            stencil.load_op = AttachmentLoadOp::Clear(());
        }
    }

    /// Widens the depth and stencil access to include that of a run joining
    /// the pass.
    pub(super) fn include_access(
        &mut self,
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
    ) {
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
        let aspects = self.depth_stencil.iter().flat_map(|attachment| {
            [attachment.depth, attachment.stencil]
                .into_iter()
                .flatten()
                .map(|aspect| aspect.load_op)
        });
        self.colors
            .iter()
            .map(|color| color.load_op)
            .chain(aspects)
            .any(|load_op| load_op == AttachmentLoadOp::Clear(()))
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
