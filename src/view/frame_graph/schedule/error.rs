use super::input::{ResourceId, TargetId, Unit, WorkId};
use crate::view::frame_graph::PersistentTextureKey;
use crate::view::frame_graph::frame_graph::ResourceUsage;

/// How an attachment differs from the first one of its pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachmentMismatch {
    SampleCount(ResourceId),
    Extent(ResourceId),
}

/// Why an input has no schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScheduleError {
    UnknownResource(ResourceId),
    UnknownTarget(TargetId),
    DuplicateResource(ResourceId),
    DuplicateTarget(TargetId),
    DuplicateStableKey(PersistentTextureKey),
    /// Two targets draw into the same color or depth/stencil texture.
    SharedAttachment(ResourceId),
    /// More than one generator writes the resource.
    MultipleGenerators(ResourceId),
    /// The top-level sequence names a target that is already declared.
    TargetDeclaredTwice(TargetId),
    /// The target is composited, directly or indirectly, into itself.
    TargetCycle(TargetId),
    /// The generator needs its own output to run.
    GeneratorCycle(WorkId),
    /// The resource's kind, or the direction of the access, rules the usage
    /// out.
    UsageMismatch {
        resource: ResourceId,
        usage: ResourceUsage,
    },
    /// One unit of work uses the resource in two ways a pass cannot combine,
    /// such as sampling the texture it draws into.
    ConflictingUsage {
        unit: Unit,
        resource: ResourceId,
    },
    /// Work outside any list draws into an inherited target.
    InheritedOutsideList(WorkId),
    /// A command drawing into its list's target declares attachments itself.
    AttachmentInInheritedTarget(WorkId),
    /// Compute or transfer work declares attachments.
    AttachmentOutsideGraphicsPass(WorkId),
    /// Graphics work declares no attachment.
    NoAttachment(WorkId),
    /// The declared target and the declared surface writes disagree.
    SurfaceTargetMismatch(WorkId),
    /// A command or clear uses depth or stencil the target does not have.
    MissingDepthStencil(TargetId),
    /// The texture's format does not have the aspect it is attached as.
    AttachmentFormat(ResourceId),
    /// A target's color and depth/stencil textures cannot be attached
    /// together.
    MismatchedTarget(TargetId, AttachmentMismatch),
    /// The pass already has another depth/stencil texture.
    AttachmentPairing(ResourceId),
    /// Live work reads contents nothing writes.
    MissingWriter {
        reader: Unit,
        resource: ResourceId,
    },
    /// The order constraints contradict each other.
    CyclicOrder,
}
