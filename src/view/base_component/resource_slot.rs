use rustc_hash::FxHashSet;
use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use super::{DirtyFlags, Element, ElementTrait, Image, Svg};
use crate::ui::{
    FromPropValue, GlobalNodePath, Observed, PropValue, RootedPatch, RsxElementNode, RsxNode,
    TreeOrigin,
};
use crate::view::fiber_work::{
    ApplyContext, DescriptorContext, PropApplyOutcome, UpdateFailure, apply_fiber_works,
    translate_rooted_patches_all_or_nothing,
};
use crate::view::image_resource::{ImageSnapshot, acquire_image_resource, snapshot_image};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::renderer_adapter::{
    commit_descriptor_tree, convert_slot_desc, slot_path, style_cascade_at_parent,
};
use crate::view::svg_resource::{
    SvgDocumentSnapshot, acquire_svg_document, release_svg_document, snapshot_svg_document,
};
use crate::view::{ImageSource, SvgSource};

/// Carries the [`ResourceSlots`] of an element to its host.
pub(crate) const RESOURCE_SLOTS_PROP: &str = "resource_slots";

/// What an `<Image>` or `<Svg>` shows, as far as it decides which slot does.
#[derive(Clone, PartialEq)]
pub(crate) enum SlotSource {
    Image(Rc<ImageSource>),
    Svg(Rc<SvgSource>),
}

impl SlotSource {
    /// `None` for an element that decides nothing about the nodes in its props.
    pub(crate) fn of(element: &RsxElementNode) -> Option<Self> {
        let tag = element.tag_descriptor?.type_id;
        let is_image = tag == TypeId::of::<crate::view::tags::Image>();
        if !is_image && tag != TypeId::of::<crate::view::tags::Svg>() {
            return None;
        }
        let source = element.props.iter().find(|(name, _)| *name == "source");
        let Some((_, PropValue::Shared(source))) = source else {
            return None;
        };
        if is_image {
            source.value().downcast().ok().map(Self::Image)
        } else {
            source.value().downcast().ok().map(Self::Svg)
        }
    }

    /// The slot a host starts with for this source.
    fn first_slot(&self) -> ActiveSlot {
        match self {
            Self::Image(source) => {
                let image = acquire_image_resource(source);
                match snapshot_image(image.asset_id()) {
                    Some(ImageSnapshot::Ready(_)) => ActiveSlot::None,
                    Some(ImageSnapshot::Error(_)) => ActiveSlot::Error,
                    Some(ImageSnapshot::Loading) | None => ActiveSlot::Loading,
                }
            }
            Self::Svg(source) => {
                let document = acquire_svg_document(source);
                let snapshot = snapshot_svg_document(document);
                release_svg_document(document);
                match snapshot {
                    Some(SvgDocumentSnapshot::Error(_)) => ActiveSlot::Error,
                    // A document that is ready has yet to be rasterized.
                    _ => ActiveSlot::Loading,
                }
            }
        }
    }
}

/// Which slot shows, between the host that finds out and the render that puts
/// components in it. The render that reads it runs again when it changes.
pub(crate) struct ResourceSlots {
    source: RefCell<SlotSource>,
    active: Observed<ActiveSlot>,
}

impl PartialEq for ResourceSlots {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl ResourceSlots {
    pub(crate) fn new(source: SlotSource) -> Self {
        Self {
            active: Observed::new(source.first_slot()),
            source: RefCell::new(source),
        }
    }

    /// The host takes over the source of this render before it next reports.
    pub(crate) fn follow(&self, source: SlotSource) {
        if *self.source.borrow() != source {
            self.active.assume(source.first_slot());
            self.source.replace(source);
        }
    }

    pub(crate) fn shows(&self, name: &str) -> bool {
        ActiveSlot::of_prop(name) == Some(self.active.get())
    }

    fn from_prop(value: &PropValue) -> Option<Rc<Self>> {
        match value {
            PropValue::Shared(shared) => shared.value().downcast().ok(),
            _ => None,
        }
    }
}

/// What a host remembers of its slots besides their nodes.
#[derive(Default)]
pub(crate) struct SlotInputs {
    path: Vec<u64>,
    global_path: Option<GlobalNodePath>,
    /// What the nodes in each slot were built from.
    loading: Option<RsxNode>,
    error: Option<RsxNode>,
    /// Set when a slot holds components.
    shown: Option<Rc<ResourceSlots>>,
}

impl SlotInputs {
    pub(super) fn at(path: Vec<u64>, global_path: Option<GlobalNodePath>) -> Self {
        Self {
            path,
            global_path,
            ..Self::default()
        }
    }

    pub(super) fn cold(
        node: &RsxElementNode,
        path: &[u64],
        global_path: Option<GlobalNodePath>,
    ) -> Self {
        let mut inputs = Self::at(path.to_vec(), global_path);
        for (name, value) in node.props.iter() {
            match value {
                PropValue::Node(node) => {
                    if let Some(slot) = ActiveSlot::of_prop(name) {
                        inputs.set_tree(slot, Some(slot_tree(node.clone())));
                    }
                }
                _ if *name == RESOURCE_SLOTS_PROP => inputs.set_shown(Some(value)),
                _ => {}
            }
        }
        inputs
    }

    fn tree(&self, slot: ActiveSlot) -> Option<&RsxNode> {
        match slot {
            ActiveSlot::Loading => self.loading.as_ref(),
            ActiveSlot::Error => self.error.as_ref(),
            ActiveSlot::None => None,
        }
    }

    pub(super) fn set_tree(&mut self, slot: ActiveSlot, tree: Option<RsxNode>) {
        match slot {
            ActiveSlot::Loading => self.loading = tree,
            ActiveSlot::Error => self.error = tree,
            ActiveSlot::None => {}
        }
    }

    pub(super) fn set_shown(&mut self, value: Option<&PropValue>) {
        self.shown = value.and_then(ResourceSlots::from_prop);
    }

    pub(super) fn report(&self, active: ActiveSlot) {
        if let Some(shown) = &self.shown {
            shown.active.set(active);
        }
    }
}

/// The content of a slot below a root that stands for its wrapper element, so
/// that any two of them reconcile.
pub(crate) fn slot_tree(content: RsxNode) -> RsxNode {
    RsxNode::element("ResourceSlot").with_child(content)
}

/// A host with a `loading` and an `error` slot.
pub(crate) trait SlotHost {
    fn active_slot(&self) -> ActiveSlot;
    /// The nodes in a slot, whether it shows or not.
    fn slot_roots(&self, slot: ActiveSlot) -> &[NodeKey];
    fn slot_inputs(&self) -> &SlotInputs;
    fn slot_inputs_mut(&mut self) -> &mut SlotInputs;
    fn replace_slot(
        &mut self,
        arena: &mut NodeArena,
        owner: NodeKey,
        slot: ActiveSlot,
        roots: &[NodeKey],
    ) -> Result<(), SlotReplacementError>;
}

/// Builds a slot of a host anew from its prop, or empties it without one.
pub(super) fn apply_slot_prop(
    host: &mut impl SlotHost,
    arena: &mut NodeArena,
    owner: NodeKey,
    ctx: &ApplyContext<'_>,
    name: &'static str,
    value: Option<PropValue>,
) -> PropApplyOutcome {
    let Some(slot) = ActiveSlot::of_prop(name) else {
        return PropApplyOutcome::UnknownProp;
    };
    let mut roots = Vec::new();
    let mut tree = None;
    if let Some(value) = value {
        let Ok(content) = RsxNode::from_prop_value(value) else {
            return PropApplyOutcome::DecodeFailed(name);
        };
        let inherited = style_cascade_at_parent(
            arena,
            owner,
            ctx.viewport_style,
            ctx.viewport_width,
            ctx.viewport_height,
        );
        let next = slot_tree(content);
        let inputs = host.slot_inputs();
        let Ok(descriptor) = convert_slot_desc(
            &next,
            &inputs.path,
            inputs.global_path.as_ref(),
            &inherited,
            name,
        ) else {
            return PropApplyOutcome::DecodeFailed(name);
        };
        roots.push(commit_descriptor_tree(arena, Some(owner), descriptor));
        tree = Some(next);
    }
    if let Err(error) = host.replace_slot(arena, owner, slot, &roots) {
        for root in roots {
            arena.remove_subtree(root);
        }
        eprintln!("[resource slot] rejected invalid {name} replacement: {error:?}");
        return PropApplyOutcome::RequiresColdRebuild(name);
    }
    host.slot_inputs_mut().set_tree(slot, tree);
    PropApplyOutcome::Applied
}

fn slot_host(element: &dyn ElementTrait) -> Option<&dyn SlotHost> {
    let element = element.as_any();
    if let Some(image) = element.downcast_ref::<Image>() {
        return Some(image);
    }
    element.downcast_ref::<Svg>().map(|svg| svg as _)
}

/// The nodes that a host keeps out of its children while their slot is hidden.
pub(crate) fn hidden_slot_roots(element: &dyn ElementTrait) -> Vec<NodeKey> {
    let Some(host) = slot_host(element) else {
        return Vec::new();
    };
    [ActiveSlot::Loading, ActiveSlot::Error]
        .into_iter()
        .filter(|slot| *slot != host.active_slot())
        .flat_map(|slot| host.slot_roots(slot).iter().copied())
        .collect()
}

/// Brings the nodes in a slot in line with `content`, as reconciling does for
/// children, so that what stays keeps its node. `false` when the slot has to
/// be built anew instead.
pub(crate) fn update_slot(
    arena: &mut NodeArena,
    ctx: ApplyContext<'_>,
    owner: NodeKey,
    name: &str,
    content: &RsxNode,
) -> Result<bool, UpdateFailure> {
    let Some(slot) = ActiveSlot::of_prop(name) else {
        return Ok(false);
    };
    let next = slot_tree(content.clone());
    let works = {
        let Some(node) = arena.get(owner) else {
            return Ok(false);
        };
        let Some(host) = slot_host(&**node.element) else {
            return Ok(false);
        };
        let inputs = host.slot_inputs();
        let (Some(previous), &[root]) = (inputs.tree(slot), host.slot_roots(slot)) else {
            return Ok(false);
        };
        let children = arena.children_of(owner);
        let shows_nothing = host.active_slot() == ActiveSlot::None;
        if children != node.element.children() || (shows_nothing && !children.is_empty()) {
            return Ok(false);
        }
        let patches = crate::ui::reconcile(Some(previous), &next)
            .into_iter()
            .map(|patch| RootedPatch {
                root_index: 0,
                patch,
            })
            .collect();
        let (path, global_path) = slot_path(name, &inputs.path, inputs.global_path.as_ref());
        translate_rooted_patches_all_or_nothing(
            patches,
            arena.stable_id_index(),
            arena,
            &[root],
            &[previous],
            &[&next],
            Some(&DescriptorContext {
                new_rsx_root: &next,
                old_rsx_root: Some(previous),
                origin: TreeOrigin {
                    path: &path,
                    global_path: global_path.as_ref(),
                },
                inherited_style: ctx.viewport_style,
                viewport_width: ctx.viewport_width,
                viewport_height: ctx.viewport_height,
            }),
        )
    };
    let Some(works) = works.filter(|works| works.iter().all(|work| work.is_committable(arena)))
    else {
        return Ok(false);
    };
    apply_fiber_works(arena, ctx, works)?;
    arena.with_element_taken_classified(owner, |element, _| {
        let element = element.as_any_mut();
        let inputs = if let Some(image) = element.downcast_mut::<Image>() {
            image.slot_inputs_mut()
        } else if let Some(svg) = element.downcast_mut::<Svg>() {
            svg.slot_inputs_mut()
        } else {
            return ((), None);
        };
        inputs.set_tree(slot, Some(next));
        ((), None)
    });
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveSlot {
    None,
    Loading,
    Error,
}

impl ActiveSlot {
    /// The slot that a prop of the host fills.
    pub(super) fn of_prop(name: &str) -> Option<Self> {
        match name {
            "loading" => Some(Self::Loading),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotReplacementError {
    MissingOwner,
    DuplicateRoot(NodeKey),
    MissingRoot(NodeKey),
    WrongParent {
        root: NodeKey,
        actual: Option<NodeKey>,
    },
    AliasedRoot(NodeKey),
    ChildrenMirrorMismatch,
    UnexpectedActiveChildren,
}

pub(super) fn attach_slot_cold(
    active_slot: ActiveSlot,
    target: &mut Vec<NodeKey>,
    roots: Vec<NodeKey>,
) {
    assert_eq!(
        active_slot,
        ActiveSlot::None,
        "cold slot attachment requires an inactive host"
    );
    assert!(
        target.is_empty(),
        "cold slot attachment must not replace an existing slot"
    );
    *target = roots;
}

pub(super) fn sync_active_slot(
    arena: &mut NodeArena,
    owner: Option<NodeKey>,
    element: &mut Element,
    loading_slot: &mut Vec<NodeKey>,
    error_slot: &mut Vec<NodeKey>,
    active_slot: &mut ActiveSlot,
    next_slot: ActiveSlot,
) {
    if *active_slot == next_slot {
        return;
    }

    let next_children = match next_slot {
        ActiveSlot::None => Vec::new(),
        ActiveSlot::Loading => std::mem::take(loading_slot),
        ActiveSlot::Error => std::mem::take(error_slot),
    };
    let previous_children = element.replace_children(arena, next_children);
    if let Some(owner) = owner {
        arena.set_children(owner, element.children().to_vec());
    }
    match *active_slot {
        ActiveSlot::None => {}
        ActiveSlot::Loading => *loading_slot = previous_children,
        ActiveSlot::Error => *error_slot = previous_children,
    }
    *active_slot = next_slot;
}

pub(super) fn replace_slot(
    arena: &mut NodeArena,
    owner: NodeKey,
    element: &mut Element,
    loading_slot: &mut Vec<NodeKey>,
    error_slot: &mut Vec<NodeKey>,
    active_slot: &mut ActiveSlot,
    target_slot: ActiveSlot,
    new_roots: &[NodeKey],
) -> Result<(), SlotReplacementError> {
    // All fallible validation precedes topology mutation. Callers may safely
    // retain the current slot tree when this returns `Err`.
    if !arena.contains_key(owner) {
        return Err(SlotReplacementError::MissingOwner);
    }

    let arena_children = arena.children_of(owner);
    if arena_children != element.children() {
        return Err(SlotReplacementError::ChildrenMirrorMismatch);
    }
    if *active_slot == ActiveSlot::None && !arena_children.is_empty() {
        return Err(SlotReplacementError::UnexpectedActiveChildren);
    }

    let (target_roots, other_roots) = match target_slot {
        ActiveSlot::Loading => (
            if *active_slot == ActiveSlot::Loading {
                element.children()
            } else {
                loading_slot.as_slice()
            },
            if *active_slot == ActiveSlot::Error {
                element.children()
            } else {
                error_slot.as_slice()
            },
        ),
        ActiveSlot::Error => (
            if *active_slot == ActiveSlot::Error {
                element.children()
            } else {
                error_slot.as_slice()
            },
            if *active_slot == ActiveSlot::Loading {
                element.children()
            } else {
                loading_slot.as_slice()
            },
        ),
        ActiveSlot::None => unreachable!("None is not a replaceable resource slot"),
    };

    let exact_noop = new_roots == target_roots;
    let target_roots: FxHashSet<NodeKey> = target_roots.iter().copied().collect();
    let other_roots: FxHashSet<NodeKey> = other_roots.iter().copied().collect();
    let mut unique_roots = FxHashSet::default();
    for &root in new_roots {
        if !unique_roots.insert(root) {
            return Err(SlotReplacementError::DuplicateRoot(root));
        }
        if !arena.contains_key(root) {
            return Err(SlotReplacementError::MissingRoot(root));
        }
        let actual_parent = arena.parent_of(root);
        if actual_parent != Some(owner) {
            return Err(SlotReplacementError::WrongParent {
                root,
                actual: actual_parent,
            });
        }
        if (!exact_noop && target_roots.contains(&root)) || other_roots.contains(&root) {
            return Err(SlotReplacementError::AliasedRoot(root));
        }
    }
    if exact_noop {
        return Ok(());
    }

    // Topology changes only here or in the pre-layout sync above. Resource
    // preparation after layout has no arena access and cannot enter this path.
    sync_active_slot(
        arena,
        Some(owner),
        element,
        loading_slot,
        error_slot,
        active_slot,
        ActiveSlot::None,
    );

    let target = match target_slot {
        ActiveSlot::Loading => loading_slot,
        ActiveSlot::Error => error_slot,
        ActiveSlot::None => unreachable!("None is not a replaceable resource slot"),
    };
    let old_roots = std::mem::take(target);
    for old_root in old_roots {
        arena.remove_subtree(old_root);
    }
    *target = new_roots.to_vec();
    element.mark_layout_dirty();
    arena.mark_dirty(owner, DirtyFlags::ALL);
    Ok(())
}

#[cfg(test)]
mod tests;
