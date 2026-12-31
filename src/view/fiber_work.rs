//! Fiber work-unit model, `Patch -> FiberWork` translation, and
//! incremental commit application.
//!
//! # Why this exists
//!
//! The React-alignment refactor splits the retained tree into a Fiber
//! layer (logical nodes, identity, props diff) sitting on top of the
//! existing `NodeArena` host instances. Reconciler output today is a
//! `Vec<Patch>` that walks *index paths* from the RSX root. The Fiber
//! layer wants *keyed work units* anchored on `NodeKey` / `stable_id`
//! so the commit phase can be scheduled, batched, and (later)
//! interrupted.
//!
//! The current viewport path enables incremental commit by default for
//! work that can be translated and applied safely, and falls back to a
//! full rebuild otherwise. This module provides:
//!
//! 1. `FiberWork` — a parallel representation of patches anchored on
//!    arena keys.
//! 2. `patch_to_fiber_work` — a best-effort translator. Returns `None`
//!    for patch variants whose faithful translation requires context
//!    the caller does not have; those fall through to the full rebuild
//!    path.
//! 3. `apply_fiber_works` — the committer for Create/Delete/Move/
//!    Replace/Update/SetText work that is safe for the current arena.

use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

use crate::style::Style;
use crate::ui::{Patch, PropValue, RsxElementNode, RsxNode};
use crate::view::base_component::{hidden_slot_roots, update_slot};
use crate::view::node_arena::{NodeArena, NodeKey};
use crate::view::renderer_adapter::{
    ElementDescriptor, arena_insert_children, arena_move_children, arena_remove_child,
    arena_remove_children, commit_descriptor_tree, resolve_path,
};

/// Context needed to translate descriptor-producing patches
/// (`InsertChild`, and eventually `ReplaceRoot` / `ReplaceNode`) into
/// `FiberWork::Create`. Passed `None` when the caller only wants the
/// subset that does not build new subtrees.
///
/// Fields mirror the inputs to
/// [`renderer_adapter::rsx_to_descriptors_scoped_with_context`] so the
/// translator can reuse the cold-path converter verbatim.
/// 軌 A #9: viewport-level context threaded into the apply path so
/// setters that depend on inherited cascade (Text/TextArea
/// `font_size` em/rem/%/vw/vh) can rebuild an `StyleCascadeContext`
/// from the arena ancestors.
///
/// Mirrors the inputs to
/// `renderer_adapter::style_cascade_at_parent` so the Update
/// dispatchers can reuse the cold-path resolver verbatim.
#[derive(Clone, Copy)]
pub struct ApplyContext<'a> {
    pub viewport_style: &'a Style,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

pub struct DescriptorContext<'a> {
    /// The RSX root *after* this reconcile step — so the translator
    /// can walk `parent_path` to find the freshly-authored child.
    pub new_rsx_root: &'a RsxNode,
    /// 軌 1 #6: the RSX root *before* this reconcile step. Patches name
    /// nodes by their path in it, so descriptor-producing translators
    /// follow `parent_path` through both trees, and give up where the
    /// old node has no counterpart. With `None`, for callers without an
    /// old tree on hand (unit tests), paths are taken to be the same.
    pub old_rsx_root: Option<&'a RsxNode>,
    /// Where both roots sit, for a tree that continues the paths of another.
    pub origin: crate::ui::TreeOrigin<'a>,
    /// Viewport-level base style for the cascade. Currently passed
    /// straight into `rsx_to_descriptors_scoped_with_context`; when
    /// M5 ships inherited-cascade reconstruction this becomes the
    /// parent's accumulated style instead.
    pub inherited_style: &'a Style,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

mod arena_paths;
mod new_paths;
pub(crate) use arena_paths::ArenaPathIndex;

#[cfg(test)]
pub(crate) enum ArenaPathResolution {
    Arena(Vec<usize>),
    Invalid,
}

#[cfg(test)]
pub(crate) fn rsx_to_arena_path(root: &RsxNode, rsx_path: &[usize]) -> ArenaPathResolution {
    match ArenaPathIndex::new(root).translate(rsx_path) {
        Some(path) => ArenaPathResolution::Arena(path.to_vec()),
        None => ArenaPathResolution::Invalid,
    }
}

fn walk_rsx_by_index_path<'a>(root: &'a RsxNode, index_path: &[usize]) -> Option<&'a RsxNode> {
    let mut node = root;
    for &i in index_path {
        let children = node.children()?;
        node = children.get(i)?;
    }
    Some(node)
}

/// The path in the new tree of the node a patch names by its path in the old
/// one. Without an old tree the two coincide.
fn new_rsx_path(
    ctx: &DescriptorContext<'_>,
    paths: Option<&mut ArenaPathIndex<'_>>,
    per_root_new_rsx: Option<&RsxNode>,
    old_path: &[usize],
) -> Option<Vec<usize>> {
    let new_root = per_root_new_rsx.unwrap_or(ctx.new_rsx_root);
    match (paths, ctx.old_rsx_root) {
        (Some(paths), _) => paths.in_new(new_root, old_path),
        (None, Some(old_root)) => ArenaPathIndex::new(old_root).in_new(new_root, old_path),
        (None, None) => Some(old_path.to_vec()),
    }
}

/// A single unit of reconciliation work, keyed on arena handles rather
/// than RSX path indices.
///
/// Not `Clone` / `Debug` on purpose — `ElementDescriptor` is neither,
/// and the commit pipeline always consumes works by-move.
pub enum FiberWork {
    /// Insert `descriptor` as the `index`-th child of `parent` (or as a
    /// new root when `parent` is `None`).
    Create {
        parent: Option<NodeKey>,
        index: usize,
        descriptor: ElementDescriptor,
    },
    /// Apply a prop diff to an existing element through the incremental
    /// setter layer.
    Update {
        key: NodeKey,
        changed: Vec<(&'static str, PropValue)>,
        removed: Vec<&'static str>,
    },
    /// Replace a text-node or TextArea host's content.
    SetText { key: NodeKey, text: String },
    /// Reorder child within `parent`.
    Move {
        parent: NodeKey,
        key: NodeKey,
        from: usize,
        to: usize,
    },
    /// Remove a subtree.
    Delete {
        parent: Option<NodeKey>,
        key: NodeKey,
    },
    /// Wholesale replace the arena root *set* with a freshly-built
    /// descriptor list. Emitted for `Patch::ReplaceAllRoots` only —
    /// every old root subtree is dropped and the new descriptors
    /// committed as roots in order; `ui_root_keys` is refreshed by the
    /// apply caller from `arena.roots()` after. The descriptor list has
    /// N >= 1 entries — Fragment roots produce multiple.
    ReplaceAllRoots { descriptors: Vec<ElementDescriptor> },
    /// Replace the arena roots one RSX root committed as — `remove`,
    /// starting at `position` — with freshly-built descriptors. Either
    /// side may hold none (an empty Fragment root) or several (a Fragment
    /// of elements). Emitted when the reconciler's root-level identity or
    /// tag changes for a single root (`Patch::ReplaceRoot`). Sibling roots
    /// keep their NodeKeys and any GPU resources cached against them.
    ///
    /// `position` is where the run sits once every earlier work of the
    /// batch has applied, including a leading `ReorderRoots`; applying
    /// checks that `remove` is still there.
    ReplaceRoots {
        position: usize,
        remove: Vec<NodeKey>,
        descriptors: Vec<ElementDescriptor>,
    },
    /// Wholesale replace the `index`-th child of `parent` with N
    /// freshly-built descriptors (N >= 1; Fragment new-node yields
    /// multiple). Emitted when the reconciler's mid-tree identity
    /// or tag changes (`Patch::ReplaceNode`). The old child subtree
    /// is removed and the N new descriptors are inserted at
    /// `index..index+N`.
    ReplaceNode {
        parent: NodeKey,
        index: usize,
        descriptors: Vec<ElementDescriptor>,
    },
    /// 軌 1 #5: insert N descriptors as consecutive children of
    /// `parent` starting at `index_start`. Emitted when an
    /// `InsertChild` patch's RSX child expands into a Fragment with
    /// multiple top-level descriptors. The single-descriptor case
    /// still goes through `Create` for clarity.
    CreateMany {
        parent: NodeKey,
        index_start: usize,
        descriptors: Vec<ElementDescriptor>,
    },
    /// 軌 1 #4: rearrange the arena's root list according to `mapping`,
    /// where `new_arena_roots[i] == old_arena_roots[mapping[i]]`.
    /// No NodeKeys are minted or destroyed — retained-surface / Persistent
    /// GPU resources cached against existing root NodeKeys survive.
    /// Emitted when `reconcile_multi` detects that the new root set is a
    /// permutation of the old (e.g. window-manager Z-order swap on a
    /// Fragment-at-root scene).
    ReorderRoots { mapping: Vec<usize> },
}

// ---------------------------------------------------------------------------
// Patch → FiberWork translation
// ---------------------------------------------------------------------------

/// Translate a single reconciler `Patch` into a `FiberWork`.
///
/// Returns `None` when the translator cannot faithfully produce a
/// work unit from the patch alone — callers should interpret `None` as
/// "fall back to the full-rebuild path" rather than silently skipping
/// the patch.
///
/// Specifically this falls back on:
/// - `ReplaceRoot` / `ReplaceNode` — these carry a whole `RsxNode`
///   subtree that needs the full inherited-style/global-path context
///   to be converted into an `ElementDescriptor`. That context is
///   plumbed by `render_rsx`, not by this translator, so we bail.
/// - `InsertChild` without descriptor context — same reason: needs the
///   descriptor pipeline with the parent's inherited style.
///
/// `_root` is passed through to `resolve_path`; callers typically pass
/// `arena.roots()[0]` for single-root scenes.
#[cfg(test)]
pub fn patch_to_fiber_work(
    patch: Patch,
    _id_to_key: &FxHashMap<u64, NodeKey>,
    arena: &NodeArena,
    root: NodeKey,
    ctx: Option<&DescriptorContext<'_>>,
) -> Option<FiberWork> {
    patch_to_fiber_work_with_rsx(patch, _id_to_key, arena, root, ctx, None, None)
}

/// Track 1 #10 extension: same as `patch_to_fiber_work` but accepts
/// the per-root OLD rsx tree so the dispatcher can:
/// (a) translate rsx-space paths to arena-space via
///     `ArenaPathIndex` before `resolve_path`, and
/// (b) find where the nodes on rsx-space paths are in the new tree.
///
/// When `per_root_old_rsx` is `None`, behaves exactly like the old
/// entry point (no translation; paths assumed arena-aligned).
#[cfg(test)]
pub fn patch_to_fiber_work_with_rsx(
    patch: Patch,
    _id_to_key: &FxHashMap<u64, NodeKey>,
    arena: &NodeArena,
    root: NodeKey,
    ctx: Option<&DescriptorContext<'_>>,
    per_root_old_rsx: Option<&RsxNode>,
    per_root_new_rsx: Option<&RsxNode>,
) -> Option<FiberWork> {
    let mut paths = per_root_old_rsx.map(ArenaPathIndex::new);
    patch_to_fiber_work_with_rsx_at_root(
        patch,
        _id_to_key,
        arena,
        root,
        ctx,
        paths.as_mut(),
        per_root_new_rsx,
        None,
    )
}

fn patch_to_fiber_work_with_rsx_at_root(
    patch: Patch,
    _id_to_key: &FxHashMap<u64, NodeKey>,
    arena: &NodeArena,
    root: NodeKey,
    ctx: Option<&DescriptorContext<'_>>,
    mut paths: Option<&mut ArenaPathIndex<'_>>,
    per_root_new_rsx: Option<&RsxNode>,
    new_root: Option<&[usize]>,
) -> Option<FiberWork> {
    // When per-root rsx is available, map rsx paths → arena paths for
    // the `resolve_path` calls below. Finding a node in the new tree
    // still takes the rsx path.
    match patch {
        Patch::ReplaceRoot(new_node) => {
            // Need DescriptorContext — without it we can't build the
            // new subtree's descriptor. Callers lacking context (unit
            // tests, ad-hoc translation) fall back.
            let descriptors = replace_root_descriptors(ctx?, new_root, &new_node)?;
            let roots = arena.roots();
            // An empty Fragment would leave the arena root-less, which the
            // dispatch loop can't handle.
            if descriptors.is_empty() && roots.len() == 1 {
                return None;
            }
            // Single-root replacement: `root` is the currently-live
            // NodeKey for this patch's root. Sibling roots must survive,
            // so never route this through the root-set wipe.
            Some(FiberWork::ReplaceRoots {
                position: roots.iter().position(|&key| key == root)?,
                remove: vec![root],
                descriptors,
            })
        }
        Patch::ReorderRoots(mapping) => {
            // 軌 1 #4: pure index permutation of arena.roots. No GPU
            // resources or NodeKeys touched.
            Some(FiberWork::ReorderRoots { mapping })
        }
        Patch::ReplaceAllRoots(new_nodes) => {
            // 軌 1 #4 Fragment-at-root: wholesale root-set swap. Convert
            // each new root RsxNode into descriptors (each one may itself
            // expand to N via nested Fragment), flatten, feed to the
            // multi-descriptor ReplaceAllRoots apply path which
            // clears + pushes N.
            let ctx = ctx?;
            let inherited = crate::view::renderer_adapter::StyleCascadeContext::from_viewport_style(
                ctx.inherited_style,
                ctx.viewport_width,
                ctx.viewport_height,
            );
            // Conversion runs over `ctx.new_rsx_root` (so sibling
            // ordinals and global paths match the cold path), but the
            // patch carries its own root list. Verify the two describe
            // the same root set before trusting the walk — same
            // identity gate the single-subtree arms apply.
            let authored_roots: &[RsxNode] = match ctx.new_rsx_root {
                RsxNode::Fragment(fragment) => fragment.children.as_slice(),
                other => std::slice::from_ref(other),
            };
            if authored_roots.len() != new_nodes.len()
                || authored_roots
                    .iter()
                    .zip(new_nodes.iter())
                    .any(|(authored, patched)| authored.identity() != patched.identity())
            {
                return None;
            }
            let all = crate::view::renderer_adapter::rsx_subtree_to_descriptors_with_inherited(
                ctx.new_rsx_root,
                ctx.origin,
                &[],
                &inherited,
            )
            .ok()?;
            if all.is_empty() {
                return None;
            }
            Some(FiberWork::ReplaceAllRoots { descriptors: all })
        }
        Patch::ReplaceNode {
            path,
            node: new_node,
        } => {
            let (parent_key, descriptors) = replacement_descriptors(
                &path,
                &new_node,
                arena,
                root,
                ctx,
                paths.as_deref_mut(),
                per_root_new_rsx,
                new_root,
                &StyleUpdates::default(),
            )?;
            // 軌 1 #5: Fragment new-node → N descriptors at the replaced
            // slot. Unlike a root replacement, an empty Fragment here is a
            // valid unmount: translate it to Delete so a conditional child
            // disappearing does not force a whole-scene cold rebuild.
            if descriptors.is_empty() {
                // Resolve the target the same way the sibling `Update` arm
                // does, then take its parent from the arena. Deriving the
                // parent by splitting the translated path instead can name a
                // different node than `parent_key`: `old_rsx_arena_path` is an
                // rsx-to-arena translation that may not preserve length, so
                // splitting after translating is not the same as translating
                // the already-split parent. When the target is itself an
                // arena root the split leaves an empty parent path, which
                // resolves back to the root and selects one of its children.
                let key = resolve_path(
                    arena,
                    root,
                    old_rsx_arena_path(paths.as_deref_mut(), &path)?,
                )?;
                return Some(FiberWork::Delete {
                    parent: arena.parent_of(key),
                    key,
                });
            }
            Some(FiberWork::ReplaceNode {
                parent: parent_key,
                index: *path.last()?,
                descriptors,
            })
        }
        Patch::UpdateElementProps {
            path,
            changed,
            removed,
        } => {
            let arena_path = old_rsx_arena_path(paths.as_deref_mut(), &path)?;
            let key = resolve_path(arena, root, arena_path)?;
            Some(FiberWork::Update {
                key,
                changed: changed.into_vec(),
                removed,
            })
        }
        Patch::SetText { path, text } => {
            // The RSX reconciler emits `SetText` on an `RsxNode::Text`
            // leaf — which, when the leaf is an Element `<Text>`'s
            // child string, has no separate arena node. Instead the
            // Text host swallows the content into its `.content`.
            //
            // If the full path resolves, use it (this is the
            // stand-alone text-leaf root case). Otherwise, try the
            // parent path: if the parent arena node is a Text or
            // TextArea host, route the SetText to *that* key so
            // `apply_set_text_work` can call `set_text` on the host.
            let arena_path = old_rsx_arena_path(paths.as_deref_mut(), &path)?;
            if let Some(key) = resolve_path(arena, root, arena_path) {
                Some(FiberWork::SetText { key, text })
            } else if !arena_path.is_empty() {
                let parent_arena_path = &arena_path[..arena_path.len() - 1];
                let parent_key = resolve_path(arena, root, parent_arena_path)?;
                Some(FiberWork::SetText {
                    key: parent_key,
                    text,
                })
            } else {
                None
            }
        }
        Patch::InsertChild {
            parent_path,
            index,
            node: _new_node,
        } => {
            let mut parent = InsertionParent::resolve(
                &parent_path,
                arena,
                root,
                ctx,
                paths.as_deref_mut(),
                per_root_new_rsx,
                new_root,
                &StyleUpdates::default(),
            )?;
            let mut descriptors = parent.child_descriptors(index)?;
            let parent_key = parent.key;
            // Single-descriptor case → Create. Multi-descriptor (Fragment
            // expansion) → 軌 1 #5 CreateMany, inserted as consecutive
            // children starting at `index`.
            match descriptors.len() {
                0 => None,
                1 => {
                    let descriptor = descriptors.pop().unwrap();
                    Some(FiberWork::Create {
                        parent: Some(parent_key),
                        index,
                        descriptor,
                    })
                }
                _ => Some(FiberWork::CreateMany {
                    parent: parent_key,
                    index_start: index,
                    descriptors,
                }),
            }
        }
        // A lone patch has no image of its child list, so its index is
        // taken as the arena index; batches translate through
        // `translate_rooted_patches_all_or_nothing`, which keeps one.
        Patch::RemoveChild { parent_path, index } => {
            let parent_arena_path = old_rsx_arena_path(paths.as_deref_mut(), &parent_path)?;
            let parent = resolve_path(arena, root, parent_arena_path)?;
            let key = arena.child_key_at(parent, index)?;
            Some(FiberWork::Delete {
                parent: Some(parent),
                key,
            })
        }
        Patch::MoveChild {
            parent_path,
            from,
            to,
        } => {
            let parent_arena_path = old_rsx_arena_path(paths.as_deref_mut(), &parent_path)?;
            let parent = resolve_path(arena, root, parent_arena_path)?;
            let key = arena.child_key_at(parent, from)?;
            Some(FiberWork::Move {
                parent,
                key,
                from,
                to,
            })
        }
    }
}

/// `rsx_path` through the per-root old tree, as a path through the arena.
/// Without an old tree the two coincide.
fn old_rsx_arena_path<'a>(
    paths: Option<&'a mut ArenaPathIndex<'_>>,
    rsx_path: &'a [usize],
) -> Option<&'a [usize]> {
    match paths {
        None => Some(rsx_path),
        Some(index) => index.translate(rsx_path),
    }
}

/// The descriptors a `Patch::ReplaceRoot` commits for the new root at
/// `new_root`: one, several for a Fragment, none for an empty one.
fn replace_root_descriptors(
    ctx: &DescriptorContext<'_>,
    new_root: Option<&[usize]>,
    new_node: &RsxNode,
) -> Option<Vec<ElementDescriptor>> {
    let inherited = crate::view::renderer_adapter::StyleCascadeContext::from_viewport_style(
        ctx.inherited_style,
        ctx.viewport_width,
        ctx.viewport_height,
    );
    let full_path = full_new_rsx_path(Some(ctx), new_root, &[])?;
    let target = walk_rsx_by_index_path(ctx.new_rsx_root, &full_path)?;
    if target.identity() != new_node.identity() {
        return None;
    }
    crate::view::renderer_adapter::rsx_subtree_to_descriptors_with_inherited(
        ctx.new_rsx_root,
        ctx.origin,
        &full_path,
        &inherited,
    )
    .ok()
}

/// How many arena roots a root of the authored tree commits as: a
/// Fragment's children are flattened into the root list, so an empty one
/// commits none.
pub(crate) fn arena_root_count(node: &RsxNode) -> usize {
    match node {
        RsxNode::Fragment(fragment) => fragment.children.iter().map(arena_root_count).sum(),
        _ => 1,
    }
}

/// Which arena roots each authored root commits as.
pub(crate) struct RootRuns<'a> {
    roots: Vec<&'a RsxNode>,
    /// `starts[i]..starts[i + 1]` is root i's run in the arena's root list:
    /// one for an element, none for an empty Fragment, several for a Fragment
    /// of elements.
    starts: Vec<usize>,
}

/// The authored node of one arena root.
pub(crate) struct RootNode<'a> {
    pub(crate) node: &'a RsxNode,
    /// Its index in the arena's root list.
    pub(crate) index: usize,
    /// How much of the path only leads through Fragments to it.
    pub(crate) depth: usize,
}

impl<'a> RootRuns<'a> {
    pub(crate) fn new(roots: &[&'a RsxNode]) -> Self {
        let mut starts = Vec::with_capacity(roots.len() + 1);
        starts.push(0);
        let mut next = 0;
        for root in roots {
            next += arena_root_count(root);
            starts.push(next);
        }
        Self {
            roots: roots.to_vec(),
            starts,
        }
    }

    /// How many arena roots there are in all.
    pub(crate) fn len(&self) -> usize {
        self.starts[self.roots.len()]
    }

    fn run(&self, root: usize) -> Option<std::ops::Range<usize>> {
        Some(*self.starts.get(root)?..*self.starts.get(root + 1)?)
    }

    /// The arena root that holds what is at `path` in `root`. `None` when the
    /// path ends at a Fragment, whose children are arena roots themselves.
    pub(crate) fn at(&self, root: usize, path: &[usize]) -> Option<RootNode<'a>> {
        let mut node = *self.roots.get(root)?;
        let mut index = self.starts[root];
        let mut depth = 0;
        while let RsxNode::Fragment(fragment) = node {
            let child = *path.get(depth)?;
            node = fragment.children.get(child)?;
            let before = &fragment.children[..child];
            index += before.iter().map(arena_root_count).sum::<usize>();
            depth += 1;
        }
        Some(RootNode { node, index, depth })
    }
}

/// Where a patch applies: what it changes, or whose child list.
fn patch_path(patch: &Patch) -> &[usize] {
    match patch {
        Patch::UpdateElementProps { path, .. } => path,
        Patch::SetText { path, .. } | Patch::ReplaceNode { path, .. } => path,
        Patch::InsertChild { parent_path, .. }
        | Patch::RemoveChild { parent_path, .. }
        | Patch::MoveChild { parent_path, .. } => parent_path,
        Patch::ReplaceRoot(_) | Patch::ReplaceAllRoots(_) | Patch::ReorderRoots(_) => &[],
    }
}

/// Makes the path of `patch` start `depth` levels further in.
fn enter_path(patch: &mut Patch, depth: usize) {
    match patch {
        Patch::UpdateElementProps { path, .. } => drop(path.drain(..depth)),
        Patch::SetText { path, .. } | Patch::ReplaceNode { path, .. } => drop(path.drain(..depth)),
        Patch::InsertChild { parent_path, .. }
        | Patch::RemoveChild { parent_path, .. }
        | Patch::MoveChild { parent_path, .. } => drop(parent_path.drain(..depth)),
        Patch::ReplaceRoot(_) | Patch::ReplaceAllRoots(_) | Patch::ReorderRoots(_) => {}
    }
}

/// A path relative to one root as a path from `ctx.new_rsx_root`. `new_root`
/// leads to that root: its index in the root set, then the way through the
/// Fragments that hold it.
fn full_new_rsx_path(
    ctx: Option<&DescriptorContext<'_>>,
    new_root: Option<&[usize]>,
    relative_path: &[usize],
) -> Option<Vec<usize>> {
    let ctx = ctx?;
    let Some(new_root) = new_root else {
        return Some(relative_path.to_vec());
    };
    let root = match (ctx.new_rsx_root, new_root) {
        (RsxNode::Fragment(fragment), [index, ..]) if *index < fragment.children.len() => new_root,
        (RsxNode::Fragment(_), _) => return None,
        (_, [0, root @ ..]) => root,
        _ => return None,
    };
    Some([root, relative_path].concat())
}

/// The styles that the works translated so far give to elements. New nodes
/// are converted before any work applies, but inherit what holds after it.
/// The reconciler lists the props of an element before its children.
#[derive(Default)]
struct StyleUpdates {
    styles: FxHashMap<NodeKey, Rc<Style>>,
    /// How many of the works are in it.
    works_read: usize,
}

impl StyleUpdates {
    fn read(&mut self, works: &[FiberWork]) {
        use crate::view::renderer_adapter::as_element_style;

        for work in &works[self.works_read..] {
            let FiberWork::Update {
                key,
                changed,
                removed,
            } = work
            else {
                continue;
            };
            let changed = changed.iter().find(|(name, _)| *name == "style");
            if let Some((name, value)) = changed {
                // The element keeps its style where the new one is not valid.
                if let Ok(style) = as_element_style(value, name) {
                    self.styles.insert(*key, style);
                }
            } else if removed.contains(&"style") {
                self.styles.insert(*key, Style::shared_empty());
            }
        }
        self.works_read = works.len();
    }

    /// What a new child of `parent` inherits, by replaying the style of its
    /// ancestors as `build_container_element_shell` does on the cold path.
    fn inherited_below(
        &self,
        arena: &NodeArena,
        parent: NodeKey,
        ctx: &DescriptorContext<'_>,
    ) -> crate::view::renderer_adapter::StyleCascadeContext {
        use crate::view::renderer_adapter::{StyleCascadeContext, style_cascade_with_updates};

        let viewport = StyleCascadeContext::from_viewport_style(
            ctx.inherited_style,
            ctx.viewport_width,
            ctx.viewport_height,
        );
        style_cascade_with_updates(arena, parent, viewport, |key| {
            self.styles.get(&key).map(Rc::as_ref)
        })
    }
}

/// Where the `InsertChild` patches of one child list put their children.
struct InsertionParent<'a> {
    key: NodeKey,
    /// The parent in the new tree.
    node: &'a RsxNode,
    identities: crate::ui::ChildIdentities<'a>,
    inherited: crate::view::renderer_adapter::StyleCascadeContext,
}

impl<'a> InsertionParent<'a> {
    fn resolve(
        parent_path: &[usize],
        arena: &NodeArena,
        root: NodeKey,
        ctx: Option<&DescriptorContext<'a>>,
        mut paths: Option<&mut ArenaPathIndex<'_>>,
        per_root_new_rsx: Option<&'a RsxNode>,
        new_root: Option<&[usize]>,
        style_updates: &StyleUpdates,
    ) -> Option<Self> {
        // M5 #5/#6: descriptors for a freshly-inserted child come from the
        // cold-path converter. No DescriptorContext → fall back. Callers that
        // don't have a NEW rsx root on hand (unit tests, the convenience
        // wrapper `patches_to_fiber_works`) thus keep the pre-M5 behaviour.
        let ctx = ctx?;

        // 1) Resolve the arena parent. parent_path is rsx-space from the
        //    reconciler; translate it so Fragment mid-tree parents land on the
        //    right arena key.
        let parent_arena_path = old_rsx_arena_path(paths.as_deref_mut(), parent_path)?;
        let key = resolve_path(arena, root, parent_arena_path)?;

        // 2) Find the parent in the NEW rsx tree.
        //    Track 1 #10 fix: walk the per-root rsx when the caller provided
        //    it. ctx.{old,new}_rsx_root is the FULL (fragment-at-root) tree,
        //    but reconcile_multi emits paths relative to each root_index
        //    subtree; walking from the full root misaligns by one level for
        //    root_index > 0.
        let new_path = new_rsx_path(ctx, paths, per_root_new_rsx, parent_path)?;
        let walk_new_root = per_root_new_rsx.unwrap_or(ctx.new_rsx_root);
        let node = walk_rsx_by_index_path(walk_new_root, &new_path)?;

        // 3) M6 cascade: text children inherit font_size / color / etc.
        //    from their ancestors.
        let inherited = style_updates.inherited_below(arena, key, ctx);
        let full_path = full_new_rsx_path(Some(ctx), new_root, &new_path)?;
        let identities =
            crate::ui::ChildIdentities::by_index_path(ctx.new_rsx_root, ctx.origin, &full_path)
                .ok()?;
        Some(Self {
            key,
            node,
            identities,
            inherited,
        })
    }

    /// What the parent's new child at `index` commits as: one descriptor,
    /// several for a fragment, none for an empty one.
    fn child_descriptors(&mut self, index: usize) -> Option<Vec<ElementDescriptor>> {
        let child = self.node.children()?.get(index)?;
        let (target, path, global_path) = self.identities.child(index).ok()?;
        if target.identity() != child.identity() {
            return None;
        }
        crate::view::renderer_adapter::rsx_to_descriptors_with_identity_context(
            target,
            path,
            global_path,
            &self.inherited,
        )
        .ok()
    }
}

/// The arena parent of a `ReplaceNode` patch and the descriptors its new
/// node commits as: one, several for a fragment, none for an empty one.
fn replacement_descriptors(
    path: &[usize],
    new_node: &RsxNode,
    arena: &NodeArena,
    root: NodeKey,
    ctx: Option<&DescriptorContext<'_>>,
    mut paths: Option<&mut ArenaPathIndex<'_>>,
    per_root_new_rsx: Option<&RsxNode>,
    new_root: Option<&[usize]>,
    style_updates: &StyleUpdates,
) -> Option<(NodeKey, Vec<ElementDescriptor>)> {
    let ctx = ctx?;
    // Non-empty path: reconciler emits ReplaceRoot for path==[].
    let (_, parent_path) = path.split_last()?;
    let parent_arena_path = old_rsx_arena_path(paths.as_deref_mut(), parent_path)?;
    let parent_key = resolve_path(arena, root, parent_arena_path)?;
    // The new subtree sees the same ancestor style the cold path would.
    let inherited = style_updates.inherited_below(arena, parent_key, ctx);
    let new_path = new_rsx_path(ctx, paths, per_root_new_rsx, path)?;
    let full_path = full_new_rsx_path(Some(ctx), new_root, &new_path)?;
    let target = walk_rsx_by_index_path(ctx.new_rsx_root, &full_path)?;
    if target.identity() != new_node.identity() {
        return None;
    }
    let descriptors = crate::view::renderer_adapter::rsx_subtree_to_descriptors_with_inherited(
        ctx.new_rsx_root,
        ctx.origin,
        &full_path,
        &inherited,
    )
    .ok()?;
    Some((parent_key, descriptors))
}

/// Translate `patches` into works. Returns `None` at the first patch that
/// cannot be translated: skipping it would leave the arena inconsistent with
/// the new RSX, so the caller has to rebuild everything instead. Each
/// `RootedPatch` is dispatched against `roots[root_index]`. Used by the
/// viewport multi-root incremental path (軌 1 #4 Fragment-at-root).
///
/// `ReplaceAllRoots` is routed through any arena root (its apply side
/// clears + rebuilds all roots regardless), so a missing or stale
/// `root_index` there is fine; every other variant strictly requires the
/// right per-root key.
pub fn translate_rooted_patches_all_or_nothing(
    patches: Vec<crate::ui::RootedPatch>,
    id_to_key: &FxHashMap<u64, NodeKey>,
    arena: &NodeArena,
    roots: &[NodeKey],
    old_roots: &[&RsxNode],
    new_roots: &[&RsxNode],
    ctx: Option<&DescriptorContext<'_>>,
) -> Option<Vec<FiberWork>> {
    let mut out = Vec::with_capacity(patches.len());
    let runs = RootRuns::new(old_roots);
    if runs.len() != roots.len() {
        return None;
    }
    // Root replacements earlier in the batch shift the runs after them;
    // the reconciler emits them in root order.
    let mut root_count = roots.len();
    let mut last_replaced: Option<(usize, usize)> = None;
    // Reconciler emits patches keyed by *new* root_index. When a
    // ReorderRoots patch leads the batch, subsequent patches reference
    // post-reorder indices but the arena still holds the OLD root order
    // at translate time. Track the active permutation so the per-pair
    // dispatcher resolves to the right currently-live NodeKey.
    let mut permutation: Option<Vec<usize>> = None;
    let mut slots = child_slots::ChildSlotTracker::default();
    let mut style_updates = StyleUpdates::default();
    let mut path_indices = FxHashMap::<usize, ArenaPathIndex<'_>>::default();
    // The arena root and path of each subtree that a fallback builds anew.
    let mut rebuilt: Vec<(NodeKey, Vec<usize>)> = Vec::new();
    for mut rp in patches {
        let old_index = |root_index: usize| match &permutation {
            Some(perm) => perm.get(root_index).copied(),
            None => Some(root_index),
        };
        // The way to the arena root in the new tree. The patch gives the old
        // one, which is the same: had a Fragment on it gained, lost or moved
        // a child, the patch for that would name no arena root, and the
        // whole batch would be given up.
        let mut new_root = smallvec::SmallVec::<[usize; 4]>::from_slice(&[rp.root_index]);
        // A root that is replaced, or an arena root inside of a Fragment.
        let replaced = match &rp.patch {
            Patch::ReplaceRoot(node) => Some((runs.run(old_index(rp.root_index)?)?, node)),
            Patch::ReplaceNode { path, node } => {
                let old = runs.at(old_index(rp.root_index)?, path)?;
                (old.depth == path.len()).then(|| {
                    new_root.extend_from_slice(path);
                    (old.index..old.index + 1, node)
                })
            }
            _ => None,
        };
        if let Some((run, new_node)) = replaced {
            let descriptors = replace_root_descriptors(ctx?, Some(&new_root), new_node)?;
            // Runs already contain the flattened prefix. A permutation
            // is only admitted for unit runs, in their new order.
            let start = if permutation.is_some() {
                rp.root_index
            } else {
                run.start
            };
            // An empty run starts where the next one does.
            let order = (rp.root_index, start);
            if last_replaced.is_some_and(|last| last >= order) {
                return None;
            }
            last_replaced = Some(order);
            let position = start + root_count - roots.len();
            root_count = root_count + descriptors.len() - run.len();
            // An empty root set leaves nothing for the dispatch loop.
            if root_count == 0 {
                return None;
            }
            out.push(FiberWork::ReplaceRoots {
                position,
                remove: roots[run].to_vec(),
                descriptors,
            });
            continue;
        }
        let (root, mut paths) = match &mut rp.patch {
            Patch::ReplaceAllRoots(_) => (roots.first().copied().unwrap_or_default(), None),
            Patch::ReorderRoots(mapping) => {
                // The permutation moves whole roots, so every root must
                // hold exactly one arena root. Those at the end that hold
                // none may stay there, as the place of a context menu does.
                let mut moved = mapping.len();
                while moved > 0 && mapping[moved - 1] == moved - 1 && runs.run(moved - 1)?.is_empty()
                {
                    moved -= 1;
                }
                if !(0..moved).all(|index| runs.run(index).is_some_and(|run| run.len() == 1))
                    || mapping.iter().any(|&index| index >= old_roots.len())
                {
                    return None;
                }
                permutation = Some(mapping.clone());
                mapping.truncate(moved);
                (roots.first().copied().unwrap_or_default(), None)
            }
            _ => {
                let path = patch_path(&rp.patch);
                let old = runs.at(old_index(rp.root_index)?, path)?;
                new_root.extend_from_slice(&path[..old.depth]);
                enter_path(&mut rp.patch, old.depth);
                let paths = path_indices
                    .entry(old.index)
                    .or_insert_with(|| ArenaPathIndex::new(old.node));
                (roots[old.index], Some(paths))
            }
        };
        // Rewrite patch paths from rsx-space (reconciler emits paths
        // through Fragment nodes) to arena-space (Fragment children
        // are flattened into the parent's arena child list). Without
        // this translation `resolve_path` walks the wrong arena
        // children for any subtree whose ancestors contain mid-tree
        // Fragments.
        let per_root_old_rsx = paths.as_ref().map(|index| index.root);
        // The new subtree already has what later patches for it change.
        if rebuilt
            .iter()
            .any(|(at, path)| *at == root && patch_path(&rp.patch).starts_with(path))
        {
            continue;
        }
        // NEW-side per-root tree (post-reorder index). InsertChild finds
        // its parent there; patch paths are root_index-relative,
        // so use per-root NEW subtree, not ctx.new_rsx_root (full root).
        let per_root_new_rsx: Option<&RsxNode> = match &rp.patch {
            Patch::ReplaceAllRoots(_) | Patch::ReorderRoots(_) | Patch::ReplaceRoot(_) => None,
            _ => walk_rsx_by_index_path(new_roots.get(rp.root_index)?, &new_root[1..]),
        };
        // Track 1 #10 fix: do NOT pre-translate paths. The dispatcher
        // (`patch_to_fiber_work_with_rsx`) needs the rsx-space path
        // for NEW-tree walks (InsertChild) and internally maps
        // rsx → arena via `ArenaPathIndex` for `resolve_path`.
        let mut translate = |patch: &Patch, out: &[FiberWork]| -> Option<Vec<FiberWork>> {
            if matches!(patch, Patch::InsertChild { .. } | Patch::ReplaceNode { .. }) {
                style_updates.read(out);
            }
            // Structural patches go through the slot image of their child
            // list, which knows the arena run each rsx child holds.
            if let Some(old_paths) = paths.as_deref_mut()
                && matches!(
                    patch,
                    Patch::InsertChild { .. }
                        | Patch::RemoveChild { .. }
                        | Patch::MoveChild { .. }
                        | Patch::ReplaceNode { .. }
                )
            {
                let mut scope = child_slots::RootScope {
                    arena,
                    root,
                    ctx,
                    old_paths,
                    new_rsx: per_root_new_rsx,
                    new_root: Some(&new_root),
                    style_updates: &style_updates,
                };
                return slots.translate(patch, &mut scope);
            }
            patch_to_fiber_work_with_rsx_at_root(
                patch.clone(),
                id_to_key,
                arena,
                root,
                ctx,
                paths.as_deref_mut(),
                per_root_new_rsx,
                Some(&new_root),
            )
            .map(|work| vec![work])
        };
        match translate(&rp.patch, &out) {
            Some(works) => out.extend(works),
            None => {
                // Per-patch fallback: convert to `ReplaceNode` at the
                // failing subtree. Keeps other roots / siblings on the
                // incremental path; only the one subtree rebuilds.
                let fallback =
                    fallback_replace_node_patch(&rp.patch, per_root_old_rsx, per_root_new_rsx)?;
                let works = translate(&fallback, &out)?;
                out.extend(works);
                rebuilt.push((root, patch_path(&fallback).to_vec()));
            }
        }
    }
    Some(out)
}

fn fallback_replace_node_patch(
    patch: &Patch,
    per_root_old_rsx: Option<&RsxNode>,
    per_root_new_rsx: Option<&RsxNode>,
) -> Option<Patch> {
    let new_root = per_root_new_rsx?;
    let path: Vec<usize> = match patch {
        Patch::UpdateElementProps { path, .. } => path.to_vec(),
        Patch::SetText { path, .. } => path.clone(),
        Patch::InsertChild { parent_path, .. }
        | Patch::RemoveChild { parent_path, .. }
        | Patch::MoveChild { parent_path, .. } => parent_path.clone(),
        _ => return None,
    };
    // The old slot takes the node that the one at `path` became. Siblings may
    // have put it at another index: what is at `path` in the new tree can be
    // a different row, which would then be there twice.
    let new_path = ArenaPathIndex::new(per_root_old_rsx?).in_new(new_root, &path)?;
    let new_at_path = walk_rsx_by_index_path(new_root, &new_path)?;
    Some(Patch::ReplaceNode {
        path,
        node: new_at_path.clone(),
    })
}

/// 軌 1 #11: per-prop apply outcome reported by `ElementTrait::apply_prop`.
/// Hosts return one of these for each `(name, value)` pair they're
/// asked to apply. fiber_work aggregates: any `NeedsCascade` triggers
/// `recascade_text_subtree` after the element is back in its slot;
/// `UnknownProp` / `DecodeFailed` log + continue. Structural failures are
/// distinct: they abort the batch so the viewport can cold rebuild from the
/// authoritative RSX tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropApplyOutcome {
    /// Prop applied; no further action.
    Applied,
    /// Prop applied; descendants need text-style recascade after the
    /// element is returned to its arena slot.
    NeedsCascade,
    /// Host doesn't recognise this prop name. Caller logs and skips.
    UnknownProp,
    /// Host recognises the prop but couldn't decode the `PropValue`
    /// to its expected shape. Caller logs and skips.
    DecodeFailed(&'static str),
    /// The prop decoded, but applying it would violate retained arena
    /// topology. The caller must stop this batch and cold rebuild.
    RequiresColdRebuild(&'static str),
    /// `reset_prop` only: this host can't reset the named prop without
    /// a full rebuild. Caller logs and skips.
    CannotReset(&'static str),
}

/// Why an incremental Update or SetText couldn't be applied. Surfaced
/// from `apply_update_work` / `apply_set_text_work` so the gate can
/// fall back to the full-rebuild path without the arena ever being
/// partially mutated (all failures are detected pre-apply).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateFailure {
    /// SetText target isn't a Text or TextArea node.
    SetTextOnNonTextTarget,
    /// Target NodeKey vanished from the arena (stale work batch).
    MissingTarget,
    /// A decoded prop could not be installed without violating retained
    /// topology. The incremental batch is no longer authoritative.
    StructuralPropApplyFailed(&'static str),
}

impl FiberWork {
    /// Whether this work unit is safe to commit under the current
    /// incremental setter surface, **given the arena state** so
    /// per-variant checks can consult the target element type.
    ///
    /// Rules:
    /// - `Delete` / `Move` / `Create` / `CreateMany` /
    ///   `ReplaceAllRoots` / `ReplaceNode` / `ReorderRoots`: always
    ///   committable.
    /// - `ReplaceRoots`: committable iff every root it removes is
    ///   still a live arena root.
    /// - `SetText`: committable iff the target (after the
    ///   text-child-to-host remap done in `patch_to_fiber_work`) is
    ///   an arena node whose element downcasts to `Text` or
    ///   `TextArea`.
    /// - `Update`: committable iff the target NodeKey still exists.
    ///   Unknown / unsupported props are logged and skipped on the
    ///   apply side (`apply_update_to_*` `_` arms emit
    ///   `[fiber_work] Update skipped prop ...`), so a single
    ///   unrecognised key no longer forces a full cold rebuild.
    pub fn is_committable(&self, arena: &NodeArena) -> bool {
        match self {
            FiberWork::Delete { .. } | FiberWork::Move { .. } => true,
            FiberWork::SetText { key, .. } => target_is_text_like(arena, *key),
            FiberWork::Update { key, .. } => arena.get(*key).is_some(),
            FiberWork::Create { .. } => true,
            // Wholesale subtree replacement — always committable once
            // the descriptor has been built. The descriptor carries the
            // full fresh element/children tree; the apply side drops
            // the old subtree and commits the new.
            FiberWork::ReplaceAllRoots { .. } | FiberWork::ReplaceNode { .. } => true,
            // Single-root replacement splices `key` out of `roots()`,
            // so the target must still be a live root. Root membership
            // is invariant under a preceding `ReorderRoots` (which
            // permutes but never adds or drops keys), so a gate-time
            // check stays valid through the batch.
            FiberWork::ReplaceRoots { remove, .. } => {
                remove.iter().all(|key| arena.roots().contains(key))
            }
            FiberWork::ReorderRoots { .. } => true,
            // 軌 1 #5: fragment expansion, the same shape as N
            // single Creates.
            FiberWork::CreateMany { .. } => true,
        }
    }
}

/// PropertyIds that cascade into descendant text nodes (font_family,
/// font_size, font_weight, font_variant, color, cursor, text_wrap — mirrors
/// `StyleCascadeContext::merge_style`). Kept in one place so the
/// boundary gate and the cold-path merger reference the same list.
const TEXT_CASCADING_PROPS: &[crate::style::PropertyId] = &[
    crate::style::PropertyId::FontFamily,
    crate::style::PropertyId::FontSize,
    crate::style::PropertyId::FontWeight,
    crate::style::PropertyId::FontVariant,
    crate::style::PropertyId::Color,
    crate::style::PropertyId::Cursor,
    crate::style::PropertyId::TextWrap,
    crate::style::PropertyId::LineHeight,
    crate::style::PropertyId::VerticalAlign,
    crate::style::PropertyId::ScrollbarTheme,
];

/// A text-cascading style change can reach a descendant only if a child exists.
fn arena_has_descendants(arena: &NodeArena, key: NodeKey) -> bool {
    arena.child_key_at(key, 0).is_some()
}

/// Peek at the Element at `key` (if any) and report whether its
/// authored style contains any text-cascading declaration. Used by the boundary gate when the whole `style` prop
/// is being removed: if the dropped style carried cascading props,
/// descendants' resolved values would drift.
fn element_style_has_text_cascading_decl(arena: &NodeArena, key: NodeKey) -> bool {
    use crate::view::base_component::Element;
    let Some(node) = arena.get(key) else {
        return false;
    };
    let Some(el) = node.element.as_any().downcast_ref::<Element>() else {
        return false;
    };
    TEXT_CASCADING_PROPS
        .iter()
        .any(|pid| el.sets_text_cascade_property(*pid))
}

/// Would applying `new_value` as the `style` prop of the Element at
/// `key` change any text-cascading decl relative to its current
/// authored style? Returns `false` when:
/// - the element has no descendants (cascade has nowhere to flow)
/// - the element isn't an `Element` host (Text/TextArea/Image handle
///   their own style fan-out via dedicated setters)
/// - the PropValue doesn't decode to an `ElementStylePropSchema`
///   (malformed — let the downstream decoder err)
/// - old and new have the same value for every cascading PropertyId
///
/// Returns `true` when any of the 6 text-cascading decls would flip
/// between old and new — these changes would need subtree recascade
/// that the incremental path doesn't implement, so the gate forces a
/// full rebuild.
fn would_change_text_cascade(arena: &NodeArena, key: NodeKey, new_value: &PropValue) -> bool {
    use crate::view::base_component::Element;
    use crate::view::renderer_adapter::as_element_style;

    let Some(node) = arena.get(key) else {
        return false;
    };
    let Some(el) = node.element.as_any().downcast_ref::<Element>() else {
        return false;
    };
    if !arena_has_descendants(arena, key) {
        return false;
    }
    let Ok(new_style) = as_element_style(new_value, "style") else {
        return false;
    };
    el.changes_text_cascade(&new_style, &TEXT_CASCADING_PROPS)
}

/// Gives `key` and the text below it what they inherit, which is `inherited` for
/// `key`.
fn recascade_text_from(
    arena: &mut NodeArena,
    inherited: &crate::view::renderer_adapter::StyleCascadeContext,
    key: NodeKey,
) {
    use crate::view::base_component::{Element, ElementTrait, Text, TextArea};
    use crate::view::node_arena::NodeChange;

    // Phase 3: cascade replay goes through `ElementTrait::apply_inherited`.
    arena.mutate_element_classified(key, |element| {
        if let Some(text) = element.as_any_mut().downcast_mut::<Text>() {
            text.classify_change(|text| ElementTrait::apply_inherited(text, inherited))
        } else if let Some(element) = element.as_any_mut().downcast_mut::<Element>() {
            element
                .take_inherited(inherited)
                .then_some(NodeChange::Mutation)
        } else {
            element.apply_inherited(inherited);
            Some(NodeChange::Mutation)
        }
    });
    let mut children = arena.children_of(key);
    if let Some(node) = arena.get(key) {
        if node.element.as_any().is::<TextArea>() {
            return;
        }
        children.extend(hidden_slot_roots(&**node.element));
    }
    if children.is_empty() {
        return;
    }
    // Only an Element adds to what its children inherit.
    let own = arena.get(key).and_then(|node| {
        let element = node.element.as_any().downcast_ref::<Element>()?;
        let mut own = inherited.clone();
        element.merge_text_cascade_into(&mut own);
        Some(own)
    });
    for child in children {
        recascade_text_from(arena, own.as_ref().unwrap_or(inherited), child);
    }
}

/// 軌 A #7: walk Text/TextArea descendants of `root_key` and re-apply
/// the inherited-cascade values they would have received under the
/// freshly-updated ancestor chain. Each descendant's per-prop
/// `*_explicit` flags preserve author overrides; only non-explicit
/// props get overwritten.
///
/// The walk is recursive depth-first via `arena.children_of`, down to the
/// text areas: what is in one inherits from it, which it sees to itself.
pub(crate) fn recascade_text_subtree(
    arena: &mut NodeArena,
    ctx: ApplyContext<'_>,
    root_key: NodeKey,
) {
    use crate::view::renderer_adapter::style_cascade_at_parent;

    // Don't re-cascade at `root_key` itself — the caller is the one
    // whose style just changed; start with its children.
    let inherited = style_cascade_at_parent(
        arena,
        root_key,
        ctx.viewport_style,
        ctx.viewport_width,
        ctx.viewport_height,
    );
    for child in arena.children_of(root_key) {
        recascade_text_from(arena, &inherited, child);
    }
}

/// Applies the inherited values again where a font size counts from the size of
/// the viewport, after that changed.
pub(crate) fn recascade_viewport_font_sizes(arena: &mut NodeArena, ctx: ApplyContext<'_>) {
    use crate::view::base_component::{Element, Text, TextArea};
    use crate::view::node_arena::NodeChange;
    use crate::view::renderer_adapter::{StyleCascadeContext, style_cascade_with_updates};

    let mut sized = FxHashSet::default();
    let mut text_areas = Vec::new();
    // All of them may count from the root size, or inherit it.
    if ctx.viewport_style.font_size_follows_viewport() {
        sized.extend(arena.roots().iter().copied());
    }
    for (key, node) in arena.iter() {
        let host = node.element.as_any();
        let follows = if let Some(element) = host.downcast_ref::<Element>() {
            element.font_size_follows_viewport()
        } else if let Some(text) = host.downcast_ref::<Text>() {
            text.font_size_follows_viewport()
        } else if let Some(area) = host.downcast_ref::<TextArea>() {
            if area.content_follows_viewport() {
                text_areas.push(key);
            }
            area.font_size_follows_viewport()
        } else {
            false
        };
        if follows {
            sized.insert(key);
        }
    }

    let viewport = StyleCascadeContext::from_viewport_style(
        ctx.viewport_style,
        ctx.viewport_width,
        ctx.viewport_height,
    );
    for &key in &sized {
        let ancestors =
            || std::iter::successors(arena.parent_of(key), |&parent| arena.parent_of(parent));
        // A text area makes what is in it from its own style.
        let area = ancestors().find(|&key| {
            (arena.get(key)).is_some_and(|node| node.element.as_any().is::<TextArea>())
        });
        if let Some(area) = area {
            text_areas.push(area);
        } else if !ancestors().any(|ancestor| sized.contains(&ancestor)) {
            let inherited = match arena.parent_of(key) {
                Some(parent) => {
                    style_cascade_with_updates(arena, parent, viewport.clone(), |_| None)
                }
                None => viewport.clone(),
            };
            recascade_text_from(arena, &inherited, key);
        }
    }
    for key in text_areas {
        arena.mutate_element_classified(key, |element| {
            let area = element.as_any_mut().downcast_mut::<TextArea>()?;
            area.mark_content_dirty();
            Some(NodeChange::Mutation)
        });
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TargetKind {
    Text,
    TextArea,
    Element,
    Image,
    Svg,
    Other,
    Missing,
}

fn classify_target(arena: &NodeArena, key: NodeKey) -> TargetKind {
    use crate::view::base_component::{Element, Image, Svg, Text, TextArea};
    let Some(node) = arena.get(key) else {
        return TargetKind::Missing;
    };
    let any = node.element.as_any();
    if any.is::<Text>() {
        TargetKind::Text
    } else if any.is::<TextArea>() {
        TargetKind::TextArea
    } else if any.is::<Image>() {
        TargetKind::Image
    } else if any.is::<Svg>() {
        TargetKind::Svg
    } else if any.is::<Element>() {
        TargetKind::Element
    } else {
        TargetKind::Other
    }
}

fn target_is_text_like(arena: &NodeArena, key: NodeKey) -> bool {
    matches!(
        classify_target(arena, key),
        TargetKind::Text | TargetKind::TextArea
    )
}

// ---------------------------------------------------------------------------
// FiberWork commit
// ---------------------------------------------------------------------------

/// Apply a batch of `FiberWork` items against `arena`.
///
/// Supports Create/Delete/Move/Replace/Update/SetText work. The batch is not
/// transactional: if a later Update/SetText fails, earlier work may already
/// be visible in `arena`. Callers receiving `Err` must discard or roll back
/// the partial arena; the viewport immediately cold rebuilds from RSX.
pub fn apply_fiber_works(
    arena: &mut NodeArena,
    ctx: ApplyContext<'_>,
    works: Vec<FiberWork>,
) -> Result<(), UpdateFailure> {
    let mut works = works.into_iter().peekable();
    while let Some(work) = works.next() {
        match work {
            FiberWork::Create {
                parent,
                index,
                descriptor,
            } => {
                match parent {
                    Some(parent_key) => {
                        // The reconciler lists the insertions into one
                        // parent in ascending order, so an index is also
                        // the final one. Taking them together rebuilds the
                        // child list once.
                        let mut inserted = vec![(index, descriptor)];
                        while let Some(FiberWork::Create {
                            index, descriptor, ..
                        }) = works.next_if(|next| {
                            matches!(next, FiberWork::Create { parent, index, .. }
                                if *parent == Some(parent_key)
                                    && inserted.last().is_some_and(|(last, _)| index > last))
                        }) {
                            inserted.push((index, descriptor));
                        }
                        arena_insert_children(arena, parent_key, inserted);
                    }
                    None => {
                        // Root-level create: commit with no parent,
                        // then splice the new key into `roots()` at
                        // `index`.
                        let new_key = commit_descriptor_tree(arena, None, descriptor);
                        let mut roots = arena.roots().to_vec();
                        let at = index.min(roots.len());
                        roots.insert(at, new_key);
                        arena.set_roots(roots);
                    }
                }
            }
            FiberWork::Update {
                key,
                changed,
                removed,
            } => {
                // The gate (`is_committable`) pre-filters the whole
                // batch, so by the time we get here every key is in
                // the M3 whitelist and `removed` is empty. Any residual
                // decode failure (wrong PropValue variant for a
                // whitelisted key) is logged and the work is dropped —
                // the reconciler's typed PropValue produces these only
                // for user-authoring bugs already surfaced on the cold
                // render path, so a silent log matches existing
                // convert_* error handling.
                apply_update_work(arena, ctx, key, changed, removed)?;
            }
            FiberWork::SetText { key, text } => {
                apply_set_text_work(arena, key, text)?;
            }
            FiberWork::Move {
                parent,
                key,
                from,
                to,
            } => {
                // A reorder lists one move per child, each at the indices
                // the earlier ones leave. Taking them together rebuilds the
                // child list once.
                let mut moves = vec![(key, from, to)];
                while let Some(FiberWork::Move { key, from, to, .. }) = works.next_if(
                    |next| matches!(next, FiberWork::Move { parent: next, .. } if *next == parent),
                ) {
                    moves.push((key, from, to));
                }
                arena_move_children(arena, parent, moves);
            }
            FiberWork::ReplaceAllRoots { descriptors } => {
                // Drop every existing root subtree (Fragment-root
                // case may have N>1 old roots).
                let old_roots: Vec<NodeKey> = arena.roots().to_vec();
                arena.clear_roots();
                arena.remove_subtrees(&old_roots);
                for desc in descriptors {
                    let new_key = commit_descriptor_tree(arena, None, desc);
                    arena.push_root(new_key);
                }
            }
            FiberWork::ReplaceRoots {
                position,
                remove,
                descriptors,
            } => {
                // Splice the replacement in at the old run's slot so
                // sibling roots keep both their NodeKeys and their
                // relative order. A run no longer at `position` means the
                // batch is stale.
                let mut roots = arena.roots().to_vec();
                let run = position..position + remove.len();
                if roots.get(run.clone()) != Some(remove.as_slice()) {
                    return Err(UpdateFailure::MissingTarget);
                }
                let new_keys: Vec<NodeKey> = descriptors
                    .into_iter()
                    .map(|desc| commit_descriptor_tree(arena, None, desc))
                    .collect();
                roots.splice(run, new_keys);
                arena.set_roots(roots);
                arena.remove_subtrees(&remove);
            }
            FiberWork::ReplaceNode {
                parent,
                index,
                descriptors,
            } => {
                // Remove old child subtree, then commit each new
                // descriptor at successive indices.
                arena_remove_child(arena, parent, index);
                arena_insert_children(arena, parent, (index..).zip(descriptors));
            }
            FiberWork::ReorderRoots { mapping } => {
                // 軌 1 #4: pure permutation. `new_roots[i] = old_roots[mapping[i]]`.
                let old_roots = arena.roots().to_vec();
                let new_roots: Vec<NodeKey> = mapping.into_iter().map(|j| old_roots[j]).collect();
                arena.set_roots(new_roots);
            }
            FiberWork::CreateMany {
                parent,
                index_start,
                descriptors,
            } => {
                arena_insert_children(arena, parent, (index_start..).zip(descriptors));
            }
            FiberWork::Delete { parent, key } => match parent {
                Some(parent_key) => {
                    // The reconciler lists the removals of one parent in a
                    // row. Taking them together rebuilds its child list and
                    // looks through the arena once.
                    let mut removed = vec![key];
                    while let Some(FiberWork::Delete { key, .. }) = works.next_if(|next| {
                        matches!(next, FiberWork::Delete { parent, .. } if *parent == Some(parent_key))
                    }) {
                        removed.push(key);
                    }
                    arena_remove_children(arena, parent_key, &removed);
                }
                None => {
                    let mut roots = arena.roots().to_vec();
                    roots.retain(|&r| r != key);
                    arena.set_roots(roots);
                    arena.remove_subtree(key);
                }
            },
        }
    }
    Ok(())
}

/// Apply a prop-diff to the element at `key` via host-owned dispatch
/// (軌 1 #11). Each host implements `ElementTrait::apply_prop` /
/// `reset_prop`; this function only handles the cross-cutting
/// concerns (target liveness, ancestor text-cascade detection,
/// recascade after commit).
fn apply_update_work(
    arena: &mut NodeArena,
    ctx: ApplyContext<'_>,
    key: NodeKey,
    mut changed: Vec<(&'static str, PropValue)>,
    mut removed: Vec<&'static str>,
) -> Result<(), UpdateFailure> {
    if arena.get(key).is_none() {
        return Err(UpdateFailure::MissingTarget);
    }
    // Arena-only changes leave the host and its layout untouched.
    if let Err(err) = arena.apply_engine_props(key, &mut changed, &mut removed) {
        eprintln!("[fiber_work] Update skipped {err}");
    }
    // What a prop holds reconciles like children do. A slot that this leaves
    // over is built anew by its host.
    let mut slot_failure = None;
    changed.retain(|(name, value)| match value {
        PropValue::Node(content) if slot_failure.is_none() => {
            update_slot(arena, ctx, key, name, content).map_or_else(
                |failure| {
                    slot_failure = Some(failure);
                    true
                },
                |updated| !updated,
            )
        }
        _ => true,
    });
    if let Some(failure) = slot_failure {
        return Err(failure);
    }
    if changed.is_empty() && removed.is_empty() {
        return Ok(());
    }

    // 軌 A #7: decide whether this update will change an ancestor's
    // text-cascading decl. Detected *before* taking the element (the
    // helpers need a read-only borrow) and recascaded *after* the
    // element is back in its slot.
    let mut cascade_dirty = false;
    let is_element_target = matches!(classify_target(arena, key), TargetKind::Element);
    if is_element_target && arena_has_descendants(arena, key) {
        for (prop, value) in &changed {
            if *prop == "style" && would_change_text_cascade(arena, key, value) {
                cascade_dirty = true;
                break;
            }
        }
        if !cascade_dirty {
            for prop in &removed {
                if *prop == "style" && element_style_has_text_cascading_decl(arena, key) {
                    cascade_dirty = true;
                    break;
                }
            }
        }
    }

    let mut structural_failure = None;
    arena.mutate_element_with_invalidation(key, |element, cx| {
        for (name, value) in changed {
            match element.apply_prop(cx.arena(), key, &ctx, name, value) {
                PropApplyOutcome::Applied => {}
                PropApplyOutcome::NeedsCascade => {
                    cascade_dirty = true;
                }
                PropApplyOutcome::UnknownProp => {
                    eprintln!("[fiber_work] Update skipped unknown prop {name:?}");
                }
                PropApplyOutcome::DecodeFailed(p) => {
                    eprintln!("[fiber_work] Update skipped prop {p:?} (decode failed)");
                }
                PropApplyOutcome::RequiresColdRebuild(p) => {
                    structural_failure = Some(UpdateFailure::StructuralPropApplyFailed(p));
                    break;
                }
                PropApplyOutcome::CannotReset(_) => {
                    unreachable!("apply_prop never returns CannotReset")
                }
            }
        }
        if structural_failure.is_none() {
            for name in removed {
                match element.reset_prop(cx.arena(), key, &ctx, name) {
                    PropApplyOutcome::Applied => {}
                    PropApplyOutcome::NeedsCascade => {
                        cascade_dirty = true;
                    }
                    PropApplyOutcome::CannotReset(p) => {
                        eprintln!("[fiber_work] Reset skipped prop {p:?} (no reset path)");
                    }
                    PropApplyOutcome::UnknownProp | PropApplyOutcome::DecodeFailed(_) => {
                        eprintln!("[fiber_work] Reset skipped unknown prop {name:?}");
                    }
                    PropApplyOutcome::RequiresColdRebuild(p) => {
                        structural_failure = Some(UpdateFailure::StructuralPropApplyFailed(p));
                        break;
                    }
                }
            }
        }
        cx.invalidate(element.local_dirty_flags());
    });
    if let Some(failure) = structural_failure {
        return Err(failure);
    }
    // 軌 A #7: recascade after the element is back in its slot —
    // the walker relies on ancestor chain being intact.
    if cascade_dirty {
        recascade_text_subtree(arena, ctx, key);
    }
    Ok(())
}

/// Apply a `Patch::SetText` to a Text or TextArea host at `key`.
///
/// The arena-side variant check happens here rather than in
/// `is_committable` because the gate has no arena reference — a
/// SetText landing on an Image/Svg/Element host is rare enough that
/// silent fallback is acceptable.
///
/// Q4 (fiber apply must not trigger user handlers): verified —
/// `Text::set_text` and `TextArea::set_text` both mutate `content`
/// and invalidate caches but do *not* call `notify_change_handlers`
/// (those are only invoked from `dispatch_key_down` /
/// `dispatch_text_input` on the event path). `TextArea::set_text`
/// does call `sync_bound_text`, which reflects the incoming value
/// back into a bound `Binding<String>`; that's the intended
/// direction for fiber-driven updates and does not re-enter a user
/// handler.
fn apply_set_text_work(
    arena: &mut NodeArena,
    key: NodeKey,
    text: String,
) -> Result<(), UpdateFailure> {
    use crate::view::base_component::{Text, TextArea};

    if arena.get(key).is_none() {
        return Err(UpdateFailure::MissingTarget);
    }

    let mut result: Result<(), UpdateFailure> = Ok(());
    arena.mutate_element_with_invalidation(key, |element, cx| {
        if let Some(t) = element.as_any_mut().downcast_mut::<Text>() {
            t.set_text(text.clone());
        } else if let Some(ta) = element.as_any_mut().downcast_mut::<TextArea>() {
            ta.set_text(text.clone());
        } else {
            result = Err(UpdateFailure::SetTextOnNonTextTarget);
        }
        cx.invalidate(element.local_dirty_flags());
    });
    result
}

// ---------------------------------------------------------------------------
// Helpers retained for descriptor/stable-id cleanup.
// ---------------------------------------------------------------------------

/// Extract the `stable_id` that `rsx_to_descriptors_with_context` would
/// assign to the top-level element of `node`. Used once the `Create`
/// translator can build descriptors — kept here so the TODO surface
/// stays in one place.
///
/// Still a stub. Filling it in requires exposing
/// `stable_node_id_from_parts` (currently private in `renderer_adapter`)
/// as `pub(crate)` and threading the parent's `GlobalNodePath` +
/// identity-ordinal context through. Descriptor-producing translators
/// currently get stable identity from the descriptor pipeline instead.
#[allow(dead_code)]
fn expected_stable_id(node: &RsxNode) -> u64 {
    match node {
        RsxNode::Element(el) => element_tag_hint(el),
        _ => 0,
    }
}

#[allow(dead_code)]
fn element_tag_hint(_el: &RsxElementNode) -> u64 {
    // See `expected_stable_id` — filling this in is gated on exposing
    // `element_runtime_name` + `stable_node_id_from_parts` from
    // renderer_adapter.
    0
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

mod child_slots;
#[cfg(test)]
mod tests;
