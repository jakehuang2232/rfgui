//! What a text area shows, and the children that are part of it.
//!
//! The content is cut into pieces: text without line breaks, line breaks, and
//! what the `on_render` handler shows in another way. Only the last ones are
//! children. An edit reconciles those against the new pieces, so that what is
//! in them keeps its state.
//!
//! A range of which only the text has a look of its own, such as a color, is
//! text of the text area in that style. It takes no child.
//!
//! A projection is text that breaks across lines with the text around it, and
//! an atom is one box in the line. A projection is made here, around the text
//! of its range, so its text is always the content; what is composed in it
//! reaches that text with `<Provider<TextAreaImeContext>>`. One that shows the
//! same as before is not touched, so that an edit costs what it changes. An
//! atom is a node of the app.

use std::ops::Range;

use crate::ui::{PropValue, RsxNode, RsxNodeIdentity};
use crate::view::base_component::{ElementTrait, TextAreaRenderString};
use crate::view::node_arena::{NodeArena, NodeKey};

use super::edit::byte_index_at_char;
use super::ime_context::TextAreaImeContext;
use super::range_style::{RangeStyles, TextStyle};
use super::render_string::{RenderPart, RenderPartKind, projection_node};
use super::{TextArea, TextAreaProjectionSegment};

/// What a text area shows, as it was when its children were made for it.
#[derive(Default)]
pub(crate) struct Shown {
    /// The content, or the placeholder.
    pub(super) text: String,
    pub(super) is_placeholder: bool,
    /// From start to end.
    pub(super) pieces: Vec<Piece>,
    /// A range has a font size that counts from the size of the viewport.
    pub(super) follows_viewport: bool,
}

/// `chars` are those of the content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Piece {
    /// `bytes` of what is shown, without a line break. Never empty.
    Text {
        chars: Range<usize>,
        bytes: Range<usize>,
        /// If it is another than that of the text area.
        style: Option<TextStyle>,
    },
    /// What is being composed, ahead of the char at `at`, in the style of the
    /// text there.
    Preedit { at: usize, style: Option<TextStyle> },
    /// The char at `at`.
    LineBreak { at: usize },
    /// The text of `chars`, `bytes` of what is shown, in the child at `child`.
    Projection {
        chars: Range<usize>,
        bytes: Range<usize>,
        child: usize,
    },
    /// The child at `child` in place of the text of `chars`.
    Atom { chars: Range<usize>, child: usize },
}

impl Piece {
    fn chars(&self) -> Range<usize> {
        match self {
            Self::Text { chars, .. }
            | Self::Projection { chars, .. }
            | Self::Atom { chars, .. } => chars.clone(),
            Self::Preedit { at, .. } => *at..*at,
            Self::LineBreak { at } => *at..*at + 1,
        }
    }
}

/// What the child at the same index was made from, so that the next rebuild
/// can match it by its identity and reconcile it in place.
#[derive(Clone, Debug)]
pub(crate) enum ChildSlot {
    Projection(ProjectionSlot),
    Atom(AtomSlot),
}

type Props = Vec<(&'static str, PropValue)>;

#[derive(Clone, Debug)]
pub(crate) struct ProjectionSlot {
    /// Tells it from every other child the TextArea has had.
    id: u64,
    props: Props,
    text: String,
    /// Whether it also shows what is being composed.
    is_composing: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct AtomSlot {
    /// As in [`ProjectionSlot`].
    id: u64,
    identity: RsxNodeIdentity,
    last_node: RsxNode,
}

/// The atoms of the last rebuild that the next one can take over.
type ReusableAtoms =
    rustc_hash::FxHashMap<RsxNodeIdentity, std::collections::VecDeque<(NodeKey, AtomSlot)>>;

/// The projections of the last rebuild. An edit leaves those before and after
/// it as they were, and each of them stays the one it is. The ones between are
/// taken over in their order.
struct ReusableProjections {
    old: Vec<Option<OldProjection>>,
    /// How many match from the first one on, and up to the last one.
    before: usize,
    after: usize,
    /// How many there will be, and how many of them were asked for.
    count: usize,
    taken: usize,
}

struct OldProjection {
    key: NodeKey,
    slot: ProjectionSlot,
    chars: Range<usize>,
}

impl ReusableProjections {
    /// `new` are the props and the text of each. Handlers are others each
    /// time, so they do not tell which is which.
    fn new(old: Vec<Option<OldProjection>>, new: &[(&Props, &str)]) -> Self {
        fn style(props: &Props) -> Option<&PropValue> {
            let mut props = props.iter();
            props.find_map(|(key, value)| (*key == "style").then_some(value))
        }
        let matches = |(old, (props, text)): &(&Option<OldProjection>, &(&Props, &str))| {
            (old.as_ref())
                .is_some_and(|it| it.slot.text == *text && style(&it.slot.props) == style(props))
        };
        let before = std::iter::zip(&old, new).take_while(matches).count();
        let after = std::iter::zip(old[before..].iter().rev(), new[before..].iter().rev())
            .take_while(matches)
            .count();
        Self {
            old,
            before,
            after,
            count: new.len(),
            taken: 0,
        }
    }

    /// What the next one takes over.
    fn next(&mut self) -> Option<OldProjection> {
        let index = self.taken;
        self.taken += 1;
        let left = self.count - index;
        let at = if index < self.before {
            index
        } else if left <= self.after {
            self.old.len() - left
        } else if index < self.old.len() - self.after {
            index
        } else {
            return None;
        };
        self.old[at].take()
    }
}

/// The text of the projection `owner`, the only child of the box it is in: see
/// [`projection_node`].
pub(super) fn projection_text(arena: &NodeArena, owner: NodeKey) -> Option<NodeKey> {
    let &frame = arena.children_of(owner).first()?;
    arena.children_of(frame).first().copied()
}

/// Strip leading `RsxNode::Provider` wrapper(s) and return the inner node's
/// identity. Used to derive a projection root's reconcile key when the v2
/// pipeline wraps the user node in `<Provider<TextAreaImeContext>>`.
pub(crate) fn projection_root_identity(node: &RsxNode) -> RsxNodeIdentity {
    let mut cursor = node;
    while let RsxNode::Provider(provider) = cursor {
        cursor = &provider.child;
    }
    *cursor.identity()
}

impl TextArea {
    /// Brings what is shown up to `content`, `placeholder`, what is composed
    /// and what `on_render` makes of it. Called from `measure()` once per
    /// layout pass when `children_dirty` is set.
    pub(super) fn rebuild_children_if_dirty(
        &mut self,
        arena: &mut NodeArena,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        if !self.children_dirty {
            return;
        }
        self.children_dirty = false;
        self.bump_unified_ifc_source_revision();

        let parts = self.collect_render_parts();
        self.set_atoms(
            parts
                .iter()
                .filter(|part| matches!(part.kind, RenderPartKind::Atom(_)))
                .map(|part| part.range.clone())
                .collect(),
        );
        self.update_shown_text();
        self.shown.follows_viewport = parts.iter().any(|part| match &part.kind {
            RenderPartKind::Projection(props) => props.iter().any(|(_, value)| {
                matches!(value, PropValue::Style(style) if style.lowered.font_size_follows_viewport())
            }),
            RenderPartKind::Atom(_) => false,
        });
        let (mut pieces, kinds) = self.pieces_of(parts, viewport_width, viewport_height);
        // What is composed shows in place of the selection. The content only
        // changes once it is committed.
        self.place_preedit(&mut pieces, self.selection_range_chars());
        self.sync_children(arena, &mut pieces, kinds, viewport_width, viewport_height);
        self.shown.pieces = pieces;
    }

    /// Makes the pieces follow what is composed, ahead of the next layout: the
    /// input method asks where the caret is right away, and the next key may
    /// move it over the lines.
    pub(super) fn update_shown_preedit(&mut self) {
        let mut pieces = std::mem::take(&mut self.shown.pieces);
        let mut replaced = None;
        if self.content.is_empty() || self.on_render_handler.is_none() {
            self.update_shown_text();
            (pieces, _) = self.pieces_of(Vec::new(), 0.0, 0.0);
            replaced = self.selection_range_chars();
        }
        pieces.retain(|piece| !matches!(piece, Piece::Preedit { .. }));
        self.place_preedit(&mut pieces, replaced);
        self.shown.pieces = pieces;
        self.bump_unified_ifc_source_revision();
    }

    fn update_shown_text(&mut self) {
        let shown = &mut self.shown;
        shown.is_placeholder = self.content.is_empty();
        if !shown.is_placeholder {
            shown.text.clone_from(&self.content);
        } else if self.ime_preedit.is_empty() {
            shown.text.clone_from(&self.placeholder);
        } else {
            shown.text.clear();
        }
    }

    /// Reconciles the children against the projections and atoms of `pieces`,
    /// which name theirs by its index in `kinds` until this returns.
    fn sync_children(
        &mut self,
        arena: &mut NodeArena,
        pieces: &mut Vec<Piece>,
        mut kinds: Vec<Option<RenderPartKind>>,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        if kinds.is_empty() && self.children.is_empty() {
            return;
        }
        let Some(self_key) = self.self_node_key else {
            return;
        };
        let cursor_char = self.cursor_char.min(self.content.chars().count());
        let preedit_active = !self.ime_preedit.is_empty() || self.ime_preedit_cursor.is_some();

        let old_children = std::mem::take(&mut self.children);
        let old_slots = std::mem::take(&mut self.child_slots);
        let old_ranges = std::mem::take(&mut self.child_char_ranges);
        let mut projections = Vec::with_capacity(old_slots.len());
        let mut atoms = ReusableAtoms::default();
        for ((&key, slot), chars) in old_children.iter().zip(old_slots).zip(old_ranges) {
            match slot {
                ChildSlot::Projection(slot) => {
                    projections.push(Some(OldProjection { key, slot, chars }))
                }
                ChildSlot::Atom(slot) => {
                    let same_identity = atoms.entry(slot.identity).or_default();
                    same_identity.push_back((key, slot));
                }
            }
        }
        let mut projections = {
            let wanted: Vec<_> = pieces
                .iter()
                .filter_map(|piece| match piece {
                    Piece::Projection { bytes, child, .. } => match &kinds[*child] {
                        Some(RenderPartKind::Projection(props)) => {
                            Some((props, &self.shown.text[bytes.clone()]))
                        }
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            ReusableProjections::new(projections, &wanted)
        };

        let inherited_style = self.projection_inherited_style();
        let apply_ctx = crate::view::fiber_work::ApplyContext {
            viewport_style: &inherited_style,
            viewport_width,
            viewport_height,
        };
        // Everything the children take over from here is in these.
        let inherits_the_same = (self.children_inherited.as_ref()).is_some_and(|last| {
            *last == (inherited_style.clone(), viewport_width, viewport_height)
        });

        pieces.retain_mut(|piece| {
            let (chars, bytes, child) = match piece {
                Piece::Projection {
                    chars,
                    bytes,
                    child,
                } => (chars.clone(), bytes.clone(), child),
                Piece::Atom { chars, child } => (chars.clone(), 0..0, child),
                _ => return true,
            };
            let Some(kind) = kinds[*child].take() else {
                return false;
            };
            let synced = match kind {
                RenderPartKind::Projection(props) => {
                    let text = &self.shown.text[bytes];
                    let old = projections.next();
                    // What is composed in it reaches its text through this.
                    let ime = (preedit_active && chars.contains(&cursor_char)).then(|| {
                        TextAreaImeContext {
                            preedit: self.ime_preedit.clone(),
                            preedit_cursor: self.ime_preedit_cursor,
                            local_cursor_in_projection: cursor_char - chars.start,
                        }
                    });
                    match old {
                        Some(old)
                            if inherits_the_same
                                && ime.is_none()
                                && !old.slot.is_composing
                                && old.slot.text == text
                                && old.slot.props == props =>
                        {
                            if old.chars != chars {
                                set_char_range(arena, old.key, chars.clone());
                            }
                            Some((old.key, ChildSlot::Projection(old.slot)))
                        }
                        old => {
                            let text = text.to_string();
                            self.sync_projection(
                                arena,
                                self_key,
                                chars.clone(),
                                props,
                                text,
                                ime,
                                old,
                                &apply_ctx,
                            )
                        }
                    }
                }
                RenderPartKind::Atom(node) => {
                    self.sync_atom(arena, self_key, chars.clone(), node, &mut atoms, &apply_ctx)
                }
            };
            let Some((key, slot)) = synced else {
                return false;
            };
            *child = self.children.len();
            self.children.push(key);
            self.child_char_ranges.push(chars);
            self.child_slots.push(slot);
            true
        });
        self.children_inherited = Some((inherited_style, viewport_width, viewport_height));

        // Nothing took these over.
        let projections = projections.old.into_iter().flatten().map(|it| it.key);
        let atoms = atoms.into_values().flatten().map(|(key, _)| key);
        for stale in projections.chain(atoms) {
            arena.remove_subtree(stale);
        }
        if self.children != old_children {
            arena.set_children(self_key, self.children.clone());
        }
    }

    /// Brings `old` up to `props` and `text`, or commits a new projection.
    fn sync_projection(
        &mut self,
        arena: &mut NodeArena,
        self_key: NodeKey,
        range: Range<usize>,
        props: Props,
        text: String,
        ime: Option<TextAreaImeContext>,
        old: Option<OldProjection>,
        apply_ctx: &crate::view::fiber_work::ApplyContext<'_>,
    ) -> Option<(NodeKey, ChildSlot)> {
        let is_composing = ime.is_some();
        let ime = ime.unwrap_or_else(|| TextAreaImeContext {
            preedit: String::new(),
            preedit_cursor: None,
            local_cursor_in_projection: 0,
        });
        let node = projection_node(props.clone(), text.clone());
        let node = crate::ui::provide_context_node(ime, node);
        let old = old.map(|OldProjection { key, slot, .. }| {
            (key, slot.id, projection_node(slot.props, slot.text))
        });
        let (key, id) = self.sync_child(arena, self_key, range, &node, old, apply_ctx)?;
        let slot = ProjectionSlot {
            id,
            props,
            text,
            is_composing,
        };
        Some((key, ChildSlot::Projection(slot)))
    }

    /// Brings one of `reusable` up to `node`, or commits a new atom for it.
    fn sync_atom(
        &mut self,
        arena: &mut NodeArena,
        self_key: NodeKey,
        range: Range<usize>,
        node: RsxNode,
        reusable: &mut ReusableAtoms,
        apply_ctx: &crate::view::fiber_work::ApplyContext<'_>,
    ) -> Option<(NodeKey, ChildSlot)> {
        let identity = projection_root_identity(&node);
        // Equal unkeyed identities are matched by occurrence order. A
        // stack would swap siblings on every rebuild and invalidate
        // otherwise unchanged artifact command ordering. Explicit keys
        // still choose their own bucket when boxes move.
        let old = reusable
            .get_mut(&identity)
            .and_then(|bucket| bucket.pop_front())
            .map(|(key, slot)| (key, slot.id, slot.last_node));
        let (key, id) = self.sync_child(arena, self_key, range, &node, old, apply_ctx)?;
        let slot = AtomSlot {
            id,
            identity,
            last_node: node,
        };
        Some((key, ChildSlot::Atom(slot)))
    }

    /// Brings `old`, a child with its id and what it was made from, up to
    /// `node`, or commits a new child for that.
    fn sync_child(
        &mut self,
        arena: &mut NodeArena,
        self_key: NodeKey,
        range: Range<usize>,
        node: &RsxNode,
        old: Option<(NodeKey, u64, RsxNode)>,
        apply_ctx: &crate::view::fiber_work::ApplyContext<'_>,
    ) -> Option<(NodeKey, u64)> {
        if let Some((key, id, last_node)) = old {
            let result = self
                .projection_reconcile_anchor(arena, key)
                .ok_or("projection slot wrapper mismatch")
                .and_then(|anchor| {
                    super::reconcile::reconcile_existing_subtree(
                        arena,
                        anchor,
                        &last_node,
                        node,
                        apply_ctx,
                        apply_ctx.viewport_style,
                        &self.projection_scope(id),
                    )
                });
            if result.is_ok() {
                self.update_projection_segment_style(arena, key, range);
                return Some((key, id));
            }
            arena.remove_subtree(key);
        }
        // A child keeps its id wherever edits move it to, so one that is new
        // must not get an id of its position.
        let id = self.next_projection_id;
        self.next_projection_id += 1;
        let key = self.commit_projection_segment(
            arena,
            self_key,
            id,
            range,
            node,
            apply_ctx.viewport_width,
            apply_ctx.viewport_height,
        )?;
        Some((key, id))
    }

    fn update_projection_segment_style(
        &self,
        arena: &mut NodeArena,
        key: NodeKey,
        range: Range<usize>,
    ) {
        arena.mutate_element_with_invalidation(key, |child, cx| {
            let Some(segment) = child
                .as_any_mut()
                .downcast_mut::<TextAreaProjectionSegment>()
            else {
                return;
            };
            // A reused wrapper keeps its node across rebuilds, but edits
            // before the projection shift its range — without this the
            // unified IFC source (and caret stops) keep the stale range.
            segment.set_char_range(range);
            segment.set_vertical_align(self.vertical_align);
            segment.set_owner_inline_baseline(self.font_size, self.line_height);
            segment.set_auto_wrap(self.auto_wrap);
            cx.invalidate(segment.local_dirty_flags());
        });
    }

    /// What the handler (if set) shows in another way than plain, in order.
    fn collect_render_parts(&self) -> Vec<RenderPart> {
        let Some(handler) = self.on_render_handler.as_ref() else {
            return Vec::new();
        };
        let mut render_string = TextAreaRenderString::new(self.content.clone());
        // A handler cut short by a panic leaves the text plain.
        if !handler.call(&mut render_string) {
            return Vec::new();
        }
        let mut parts = render_string.into_parts();
        parts.retain(|part| match &part.kind {
            RenderPartKind::Projection(props) => !props.is_empty(),
            RenderPartKind::Atom(node) => holds_host_tags_only(node),
        });
        parts
    }

    /// Cuts what is shown at its line breaks and at the ends of `parts`, which
    /// are in order. The projections and atoms name what they are by its index.
    fn pieces_of(
        &self,
        parts: Vec<RenderPart>,
        viewport_width: f32,
        viewport_height: f32,
    ) -> (Vec<Piece>, Vec<Option<RenderPartKind>>) {
        let mut styles = (!parts.is_empty()).then(|| {
            let inherited = self.projection_inherited_style();
            RangeStyles::new(&inherited, viewport_width, viewport_height)
        });
        let text = self.shown.text.as_str();
        let mut pieces = Vec::new();
        let mut kinds = Vec::with_capacity(parts.len());
        let (mut char_at, mut byte_at) = (0, 0);
        for RenderPart { range, kind } in parts {
            let start = byte_at + byte_index_at_char(&text[byte_at..], range.start - char_at);
            push_lines(&mut pieces, text, char_at, byte_at..start, None);
            byte_at = start + byte_index_at_char(&text[start..], range.len());
            char_at = range.end;
            if let RenderPartKind::Projection(props) = &kind
                && let Some(style) = styles.as_mut().and_then(|styles| styles.of_text(props))
            {
                push_lines(&mut pieces, text, range.start, start..byte_at, Some(style));
                continue;
            }
            let child = kinds.len();
            pieces.push(match &kind {
                RenderPartKind::Projection(_) => Piece::Projection {
                    chars: range,
                    bytes: start..byte_at,
                    child,
                },
                RenderPartKind::Atom(_) => Piece::Atom {
                    chars: range,
                    child,
                },
            });
            kinds.push(Some(kind));
        }
        push_lines(&mut pieces, text, char_at, byte_at..text.len(), None);
        (pieces, kinds)
    }

    /// Adds what is composed at the caret, in place of the chars in
    /// `replaced`. In a projection it is up to the text there. A projection
    /// stays when only part of it is replaced.
    fn place_preedit(&self, pieces: &mut Vec<Piece>, replaced: Option<(usize, usize)>) {
        if self.ime_preedit.is_empty() {
            return;
        }
        let cursor = self.cursor_char.min(self.content.chars().count());
        let holds_cursor = |piece: &Piece| matches!(piece, Piece::Projection { chars, .. } if chars.contains(&cursor));
        if pieces.iter().any(holds_cursor) {
            return;
        }
        let style = pieces.iter().find_map(|piece| match piece {
            Piece::Text { chars, style, .. } if chars.contains(&cursor) => style.clone(),
            _ => None,
        });
        let text = self.shown.text.as_str();
        let (start, end) = replaced.unwrap_or((cursor, cursor));
        let mut first = split_pieces(pieces, text, start);
        if start < end {
            let next = pieces.get(first).map(Piece::chars);
            if next.is_some_and(|chars| chars.start < start) {
                first += 1;
            }
            let last = split_pieces(pieces, text, end).max(first);
            pieces.drain(first..last);
        }
        pieces.insert(first, Piece::Preedit { at: cursor, style });
    }

    /// Convert a projection RsxNode into descriptors and commit them under
    /// `parent_key`. Multi-root projections are wrapped in a transparent
    /// inline Element so the projection still presents as a single child
    /// of TextArea (mirroring v1's `wrap_projection_children_desc`).
    fn commit_projection_segment(
        &self,
        arena: &mut NodeArena,
        parent_key: NodeKey,
        id: u64,
        range: Range<usize>,
        node: &RsxNode,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Option<NodeKey> {
        let scope = self.projection_scope(id);
        let inherited_style = self.projection_inherited_style();
        let children = match descriptors_unwrap_providers(
            node,
            &scope,
            &inherited_style,
            viewport_width,
            viewport_height,
        ) {
            Ok(c) => c,
            Err(_) => return None,
        };
        if children.is_empty() {
            return None;
        }
        let desc = wrap_projection_children(
            self.stable_id(),
            id,
            range,
            self.vertical_align,
            self.font_size,
            self.line_height,
            self.auto_wrap,
            children,
        );
        Some(crate::view::renderer_adapter::commit_descriptor_tree(
            arena,
            Some(parent_key),
            desc,
        ))
    }

    /// The child that is the projection the caret is in or right before.
    pub(super) fn projection_at_cursor(&self) -> Option<(NodeKey, Range<usize>)> {
        let cursor = self.clamp_char(self.cursor_char);
        self.child_slots
            .iter()
            .zip(&self.child_char_ranges)
            .zip(&self.children)
            .find(|((slot, range), _)| {
                matches!(slot, ChildSlot::Projection(_)) && range.contains(&cursor)
            })
            .map(|((_, range), &key)| (key, range.clone()))
    }

    fn projection_scope(&self, id: u64) -> [u64; 3] {
        [self.stable_id(), 0x5445_5832, id]
    }

    fn projection_reconcile_anchor(
        &self,
        arena: &NodeArena,
        projection_key: NodeKey,
    ) -> Option<NodeKey> {
        let is_segment = arena
            .with_element_taken_ref(projection_key, |el, _| {
                el.as_any().is::<TextAreaProjectionSegment>()
            })
            .unwrap_or(false);
        if !is_segment {
            return None;
        }
        let children = arena.children_of(projection_key);
        (children.len() == 1).then_some(children[0])
    }

    /// Inherited style cascaded into projection child subtrees: font /
    /// color from TextArea itself. Mirrors v1.
    fn projection_inherited_style(&self) -> crate::style::Style {
        use crate::style::{
            FontFamily, FontSize, FontWeight, LineHeight, ParsedValue, PropertyId, Style, TextWrap,
        };
        let mut style = Style::new();
        if !self.font_families.is_empty() {
            style.insert(
                PropertyId::FontFamily,
                ParsedValue::FontFamily(FontFamily::new(self.font_families.clone())),
            );
        }
        style.insert(
            PropertyId::FontSize,
            ParsedValue::FontSize(FontSize::px(self.font_size)),
        );
        style.insert(
            PropertyId::FontWeight,
            ParsedValue::FontWeight(FontWeight::new(self.font_weight)),
        );
        style.set_font_variant(self.font_variant);
        style.insert(
            PropertyId::LineHeight,
            ParsedValue::LineHeight(LineHeight::new(self.line_height)),
        );
        style.insert(
            PropertyId::VerticalAlign,
            ParsedValue::VerticalAlign(self.vertical_align),
        );
        style.insert(PropertyId::Color, ParsedValue::Color(self.color.into()));
        style.insert(PropertyId::Cursor, ParsedValue::Cursor(self.cursor));
        // When TextArea has wrap disabled, projection subtrees must also not
        // wrap. Without this cascade, a `<Text>` inside a projection keeps
        // its default `TextWrap::Wrap` and the outer measure pass passes
        // down a tight width once preceding inline content has consumed
        // line space. The projection Text then wraps and pushes the
        // trailing text to a new visual line even though `solver_wrap=false`.
        if !self.auto_wrap {
            style.insert(
                PropertyId::TextWrap,
                ParsedValue::TextWrap(TextWrap::NoWrap),
            );
        }
        style
    }
}

/// Moves a projection to other chars of the content. Nothing that shows of it
/// changes with that.
fn set_char_range(arena: &mut NodeArena, key: NodeKey, range: Range<usize>) {
    arena.with_element_taken_classified(key, |child, _| {
        if let Some(segment) = child
            .as_any_mut()
            .downcast_mut::<TextAreaProjectionSegment>()
        {
            segment.set_char_range(range);
        }
        ((), None)
    });
}

/// Adds `bytes` of `text`, which start at the char at `char_at`.
fn push_lines(
    pieces: &mut Vec<Piece>,
    text: &str,
    mut char_at: usize,
    bytes: Range<usize>,
    style: Option<TextStyle>,
) {
    let mut byte_at = bytes.start;
    for (index, line) in text[bytes].split('\n').enumerate() {
        if index > 0 {
            pieces.push(Piece::LineBreak { at: char_at });
            char_at += 1;
            byte_at += 1;
        }
        if line.is_empty() {
            continue;
        }
        let chars = char_at..char_at + line.chars().count();
        let bytes = byte_at..byte_at + line.len();
        (char_at, byte_at) = (chars.end, bytes.end);
        pieces.push(Piece::Text {
            chars,
            bytes,
            style: style.clone(),
        });
    }
}

/// Cuts text that goes on over the char at `at`, and returns the index of the
/// first piece that ends after it. Only a projection or an atom may start ahead
/// of it.
fn split_pieces(pieces: &mut Vec<Piece>, text: &str, at: usize) -> usize {
    let index = pieces.partition_point(|piece| piece.chars().end <= at);
    let Some(Piece::Text {
        chars,
        bytes,
        style,
    }) = pieces.get_mut(index)
    else {
        return index;
    };
    if at <= chars.start {
        return index;
    }
    let byte_at = bytes.start + byte_index_at_char(&text[bytes.clone()], at - chars.start);
    let ahead = Piece::Text {
        chars: chars.start..at,
        bytes: bytes.start..byte_at,
        style: style.clone(),
    };
    (chars.start, bytes.start) = (at, byte_at);
    pieces.insert(index, ahead);
    index + 1
}

/// `on_render` runs during layout, outside any root render, so a user
/// component in an atom would never render. The text of such an atom stays
/// plain, with a warning once per component.
fn holds_host_tags_only(node: &RsxNode) -> bool {
    match node {
        RsxNode::Text(_) => true,
        RsxNode::Element(element) => {
            let in_props = element.props.iter().filter_map(|(_, value)| match value {
                PropValue::Node(node) => Some(node),
                _ => None,
            });
            element
                .children
                .iter()
                .chain(in_props)
                .all(holds_host_tags_only)
        }
        RsxNode::Fragment(fragment) => fragment.children.iter().all(holds_host_tags_only),
        RsxNode::Provider(provider) => holds_host_tags_only(&provider.child),
        RsxNode::Component(component) => {
            warn_unrendered_projection(component.type_name());
            false
        }
        RsxNode::ErrorBoundary(_) => {
            warn_unrendered_projection("ErrorBoundary");
            false
        }
    }
}

fn warn_unrendered_projection(name: &'static str) {
    thread_local! {
        static WARNED: std::cell::RefCell<rustc_hash::FxHashSet<&'static str>> =
            std::cell::RefCell::default();
    }
    if WARNED.with(|warned| warned.borrow_mut().insert(name)) {
        eprintln!(
            "[warn] TextArea `on_render` atoms support host tags only; left out one \
             holding `{name}`, which would never render during layout"
        );
    }
}

/// Walk leading `RsxNode::Provider` wrapper(s), pushing each
/// `(type_id, value)` onto `CONTEXT_STACK` for the duration of the
/// descriptor build, then convert the unwrapped child via the standard
/// scoped converter. The `rsx_to_descriptors_*` walker rejects
/// `Provider` variants, so providers added by v2 itself (e.g. the IME
/// context wrap in `rebuild_children_full`) must be dissolved here.
/// Mirrors `unwrap_components`'s Provider handling.
fn descriptors_unwrap_providers(
    node: &RsxNode,
    scope: &[u64],
    inherited_style: &crate::style::Style,
    viewport_width: f32,
    viewport_height: f32,
) -> Result<Vec<crate::view::renderer_adapter::ElementDescriptor>, String> {
    if let RsxNode::Provider(provider) = node {
        crate::ui::with_pushed_context_raw(
            provider.type_id,
            std::rc::Rc::clone(&provider.value),
            || {
                descriptors_unwrap_providers(
                    &provider.child,
                    scope,
                    inherited_style,
                    viewport_width,
                    viewport_height,
                )
            },
        )
    } else {
        crate::view::renderer_adapter::rsx_to_descriptors_scoped_with_context(
            node,
            scope,
            inherited_style,
            viewport_width,
            viewport_height,
        )
    }
}

/// Wrap multi-root projection descriptors in an inline-row Element so the
/// projection presents as a single child of TextArea.
fn wrap_projection_children(
    text_area_stable_id: u64,
    id: u64,
    range: Range<usize>,
    vertical_align: crate::style::VerticalAlign,
    font_size: f32,
    line_height: f32,
    auto_wrap: bool,
    children: Vec<crate::view::renderer_adapter::ElementDescriptor>,
) -> crate::view::renderer_adapter::ElementDescriptor {
    let wrapper_id = text_area_stable_id
        .wrapping_mul(1_000_003)
        .wrapping_add(id + 1);
    let mut wrapper = TextAreaProjectionSegment::with_stable_id(wrapper_id);
    wrapper.set_char_range(range);
    wrapper.set_vertical_align(vertical_align);
    wrapper.set_owner_inline_baseline(font_size, line_height);
    wrapper.set_auto_wrap(auto_wrap);

    crate::view::renderer_adapter::ElementDescriptor {
        element: Box::new(wrapper) as Box<dyn ElementTrait>,
        children,
        side_slots: Vec::new(),
        node_ref: None,
        interaction: Default::default(),
    }
}

#[cfg(test)]
mod tests;
