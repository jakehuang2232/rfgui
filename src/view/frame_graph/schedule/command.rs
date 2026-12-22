//! What one unit of GPU work declares about itself.
//!
//! Obligations (resources and side effects) are always declared. Permits are
//! opt-in: anything a description leaves out is not allowed.

use bitflags::bitflags;

use super::input::ResourceId;
use crate::ui::Rect;
use crate::view::frame_graph::frame_graph::{
    AttachmentLoadOp, AttachmentStoreOp, GraphicsColorAttachmentOps, ResourceUsage,
    TextureAspectState,
};

/// The declaration made with a command. Scheduling reads nothing else about
/// what the command draws.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RenderCommandDesc {
    pub resources: CommandResources,
    pub side_effects: SideEffects,
    /// Conservative bounds of every pixel the command can write, in its
    /// segment's local coordinates. `None` means it may write anywhere.
    pub bounds: Option<Rect>,
    pub permits: Permits,
    /// Group effects the command can apply itself, without an isolated target.
    pub absorbs: EffectSet,
    /// Whether the command can draw into a target other than the surface.
    pub retargetable: bool,
    /// Identity for reusing earlier output. `None` redraws every frame.
    pub cache: Option<CacheIdentity>,
    /// Meaningful only together with `cache`.
    pub content: ContentVersion,
    /// Equal keys mean the commands may share a draw call. The key never
    /// affects how passes are split or merged.
    pub batch: Option<BatchKey>,
    /// Region the command covers completely, in its segment's local
    /// coordinates.
    pub opaque_region: Option<Rect>,
}

impl RenderCommandDesc {
    /// A description with no permits, no side effects and no optional claims.
    pub(crate) fn new(resources: CommandResources) -> Self {
        Self {
            resources,
            side_effects: SideEffects::empty(),
            bounds: None,
            permits: Permits::empty(),
            absorbs: EffectSet::empty(),
            retargetable: false,
            cache: None,
            content: ContentVersion::default(),
            batch: None,
            opaque_region: None,
        }
    }

    /// Permits that need `bounds` and were declared without them.
    pub(crate) fn dropped_permits(&self) -> Permits {
        if self.bounds.is_some() {
            Permits::empty()
        } else {
            self.permits & (Permits::CULL | Permits::REORDER)
        }
    }

    /// The declared permits that hold.
    pub(crate) fn effective_permits(&self) -> Permits {
        self.permits - self.dropped_permits()
    }
}

/// Stable identity the author gives a command whose output may be reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CacheIdentity(pub u64);

/// Changes whenever the command's own parameters change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ContentVersion(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BatchKey(pub u64);

/// Every resource a command reads or writes, and where it draws.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CommandResources {
    pub reads: Vec<ResourceRead>,
    pub writes: Vec<ResourceWrite>,
    pub target: CommandTarget,
}

/// One read. `DepthRead` and `StencilRead` attach the resource read-only;
/// every other usage binds or copies from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResourceRead {
    pub resource: ResourceId,
    pub usage: ResourceUsage,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResourceWrite {
    pub resource: ResourceId,
    pub access: WriteAccess,
}

/// How a write reaches the resource.
///
/// `keeps_contents` is false only when the write replaces everything the
/// resource held. A read-write storage binding is a storage write that keeps
/// its contents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WriteAccess {
    /// Color attachments are bound in the order they are declared.
    Color(GraphicsColorAttachmentOps),
    Depth {
        load_op: AttachmentLoadOp<f32>,
        store_op: AttachmentStoreOp,
    },
    Stencil {
        load_op: AttachmentLoadOp<u32>,
        store_op: AttachmentStoreOp,
    },
    Copy {
        keeps_contents: bool,
    },
    Storage {
        keeps_contents: bool,
    },
    Buffer {
        keeps_contents: bool,
    },
}

impl WriteAccess {
    pub(crate) fn usage(self) -> ResourceUsage {
        match self {
            Self::Color(_) => ResourceUsage::ColorAttachmentWrite,
            Self::Depth { .. } => ResourceUsage::DepthWrite,
            Self::Stencil { .. } => ResourceUsage::StencilWrite,
            Self::Copy { .. } => ResourceUsage::CopyDst,
            Self::Storage { .. } => ResourceUsage::StorageWrite,
            Self::Buffer { .. } => ResourceUsage::BufferWrite,
        }
    }

    /// Whether the resource still shows earlier contents after the write.
    pub(crate) fn keeps_contents(self) -> bool {
        match self {
            Self::Color(ops) => ops.load_op == AttachmentLoadOp::Load,
            Self::Depth { load_op, .. } => load_op == AttachmentLoadOp::Load,
            Self::Stencil { load_op, .. } => load_op == AttachmentLoadOp::Load,
            Self::Copy { keeps_contents }
            | Self::Storage { keeps_contents }
            | Self::Buffer { keeps_contents } => keeps_contents,
        }
    }

    /// Only an attachment can give up what is written to it.
    pub(crate) fn store_op(self) -> AttachmentStoreOp {
        match self {
            Self::Color(ops) => ops.store_op,
            Self::Depth { store_op, .. } | Self::Stencil { store_op, .. } => store_op,
            Self::Copy { .. } | Self::Storage { .. } | Self::Buffer { .. } => {
                AttachmentStoreOp::Store
            }
        }
    }
}

/// Where a command draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandTarget {
    /// Into the target whose list holds the command. The command always draws
    /// color; it also names the depth and stencil access its pipeline needs.
    /// A pipeline that increments or decrements stencil writes it.
    Inherited {
        depth: Option<TextureAspectState>,
        stencil: Option<TextureAspectState>,
    },
    /// Into resources the command declares itself.
    Own,
    /// Directly into the surface, which the command declares as a color write.
    Surface,
}

impl CommandTarget {
    /// The depth and stencil access an inherited target needs.
    pub(super) fn depth_stencil(self) -> (Option<TextureAspectState>, Option<TextureAspectState>) {
        match self {
            Self::Inherited { depth, stencil } => (depth, stencil),
            Self::Own | Self::Surface => (None, None),
        }
    }
}

bitflags! {
    /// Effects that no declared resource shows.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub(crate) struct SideEffects: u8 {
        /// What the work writes is used outside the graph.
        const EXTERNAL_OUTPUT = 1;
        /// The work does something its declaration does not describe.
        const OPAQUE_TO_GRAPH = 2;
    }

    /// Freedoms the author grants the scheduler.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub(crate) struct Permits: u8 {
        /// May be skipped when `bounds` is outside the visible area.
        const CULL = 1;
        /// May swap places with disjoint commands of the same list.
        const REORDER = 2;
        /// May share a render pass with its neighbours.
        const MERGE = 4;
        /// Order against other passes matters only through declared resources.
        /// Without it the work is a barrier for the whole frame.
        const ORDER_BY_RESOURCES = 8;
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub(crate) struct EffectSet: u8 {
        const TRANSLATE = 1;
        const AFFINE = 2;
        const PROJECTIVE = 4;
        const OPACITY = 8;
        const RECT_CLIP = 16;
        const ROUNDED_CLIP = 32;
    }
}
