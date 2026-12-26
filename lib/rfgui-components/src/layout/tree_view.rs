//! `TreeView` — data-driven hierarchical disclosure list.
//!
//! Inspired by MUI X `SimpleTreeView` / `TreeItem` (MIT-licensed source),
//! but reshaped around a `TreeNode<V>` data tree rather than `<TreeItem>`
//! composition. The data shape keeps per-item state (`expanded`, `selected`,
//! click handlers) wired up from one render scope, making the component
//! testable without a full viewport and making selection / expansion
//! semantics easy to reason about.
//!
//! Each row is either a [`BranchNode`] (has children, can expand) or a
//! [`LeafNode`] (terminal). They share the [`TreeNode`] enum via `From`,
//! so a `Vec<TreeNode<V>>` mixes both.
//!
//! `V` is the per-node value type used for selection + the expanded-set.
//! Defaults to `String`, so the common path stays terse:
//!
//! ```ignore
//! let nodes: Vec<TreeNode> = vec![
//!     BranchNode::new("root", "Root")
//!         .with_children(vec![
//!             LeafNode::new("child-a", "Child A").into(),
//!             BranchNode::new("child-b", "Child B")
//!                 .with_children(vec![LeafNode::new("leaf", "Leaf").into()])
//!                 .into(),
//!         ])
//!         .into(),
//! ];
//! rsx! {
//!     <TreeView
//!         nodes={nodes}
//!         default_expanded_items={vec![String::from("root")]}
//!     />
//! }
//! ```
//!
//! Use a custom `V` when string ids would lose type info — e.g. an enum:
//!
//! ```ignore
//! #[derive(Clone, PartialEq)]
//! enum NavTarget { Inbox, Drafts, Sent }
//! rsx! {
//!     <TreeView::<NavTarget>
//!         nodes={vec![LeafNode::new(NavTarget::Inbox, "Inbox").into()]}
//!     />
//! }
//! ```

use rfgui::ui::{AriaRole, Semantics};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::material_symbol::ChevronRightIcon;
use crate::use_theme;
use rfgui::style::flex;
use rfgui::style::{
    Align, Angle, Border, Color, ColorLike, Cursor, Layout, Length, Padding, Position, Rotate,
    TextWrap, Transform, Transition, TransitionProperty,
};
use rfgui::ui::{
    Binding, ClickHandlerProp, DragEffect, KeyboardActivation, RovingFocus, RsxComponent, RsxNode,
    component, on_drag_end, on_drag_leave, on_drag_over, on_drag_start, on_drop, on_key_down,
    on_pointer_down, on_pointer_move, on_pointer_up, props, rsx, use_state,
};
use rfgui::view::{Element, Text};

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

/// One row in a [`TreeView`] — either a [`BranchNode`] or a [`LeafNode`].
///
/// `V` is the per-node value type — used as the identity in the expanded
/// set and as the selected value. Must be `Clone + PartialEq + 'static`.
///
/// Construct via [`BranchNode::new`] / [`LeafNode::new`] then `.into()`,
/// or use the [`TreeNode::branch`] / [`TreeNode::leaf`] shortcuts.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeNode<V = String> {
    Branch(BranchNode<V>),
    Leaf(LeafNode<V>),
}

/// A row that owns children and can expand / collapse.
///
/// `icon` / `expanded_icon` are icon nodes (e.g. `rsx! { <FolderIcon /> }`).
/// They inherit the row's icon size and color. When both are set,
/// `expanded_icon` shows while the row
/// is expanded — handy for folder open/closed pairs.
#[derive(Clone, Debug, PartialEq)]
pub struct BranchNode<V = String> {
    pub value: V,
    pub label: String,
    pub disabled: bool,
    pub icon: Option<RsxNode>,
    pub expanded_icon: Option<RsxNode>,
    pub children: Vec<TreeNode<V>>,
}

/// A terminal row — no children, no chevron, no expand toggle on click.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafNode<V = String> {
    pub value: V,
    pub label: String,
    pub disabled: bool,
    pub icon: Option<RsxNode>,
}

impl<V> BranchNode<V> {
    pub fn new(value: impl Into<V>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            icon: None,
            expanded_icon: None,
            children: Vec::new(),
        }
    }

    pub fn with_children(mut self, children: Vec<TreeNode<V>>) -> Self {
        self.children = children;
        self
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Icon for the collapsed / resting state.
    pub fn with_icon(mut self, icon: RsxNode) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Icon shown while the row is expanded. Falls back to
    /// [`Self::with_icon`] when unset.
    pub fn with_expanded_icon(mut self, icon: RsxNode) -> Self {
        self.expanded_icon = Some(icon);
        self
    }
}

impl<V> LeafNode<V> {
    pub fn new(value: impl Into<V>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
            icon: None,
        }
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Icon shown beside the label.
    pub fn with_icon(mut self, icon: RsxNode) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl<V> From<BranchNode<V>> for TreeNode<V> {
    fn from(b: BranchNode<V>) -> Self {
        TreeNode::Branch(b)
    }
}

impl<V> From<LeafNode<V>> for TreeNode<V> {
    fn from(l: LeafNode<V>) -> Self {
        TreeNode::Leaf(l)
    }
}

impl<V> TreeNode<V> {
    /// Shortcut for `BranchNode::new(...).into()`.
    pub fn branch(value: impl Into<V>, label: impl Into<String>) -> Self {
        BranchNode::new(value, label).into()
    }

    /// Shortcut for `LeafNode::new(...).into()`.
    pub fn leaf(value: impl Into<V>, label: impl Into<String>) -> Self {
        LeafNode::new(value, label).into()
    }

    pub fn value(&self) -> &V {
        match self {
            TreeNode::Branch(b) => &b.value,
            TreeNode::Leaf(l) => &l.value,
        }
    }

    pub fn label(&self) -> &str {
        match self {
            TreeNode::Branch(b) => &b.label,
            TreeNode::Leaf(l) => &l.label,
        }
    }

    pub fn disabled(&self) -> bool {
        match self {
            TreeNode::Branch(b) => b.disabled,
            TreeNode::Leaf(l) => l.disabled,
        }
    }

    pub fn icon(&self) -> Option<&RsxNode> {
        match self {
            TreeNode::Branch(b) => b.icon.as_ref(),
            TreeNode::Leaf(l) => l.icon.as_ref(),
        }
    }

    /// Branch-only. `None` for leaves.
    pub fn expanded_icon(&self) -> Option<&RsxNode> {
        match self {
            TreeNode::Branch(b) => b.expanded_icon.as_ref(),
            TreeNode::Leaf(_) => None,
        }
    }

    /// Empty slice for leaves.
    pub fn children(&self) -> &[TreeNode<V>] {
        match self {
            TreeNode::Branch(b) => &b.children,
            TreeNode::Leaf(_) => &[],
        }
    }

    /// `Some(&mut Vec)` only for branches; `None` for leaves.
    pub fn children_mut(&mut self) -> Option<&mut Vec<TreeNode<V>>> {
        match self {
            TreeNode::Branch(b) => Some(&mut b.children),
            TreeNode::Leaf(_) => None,
        }
    }

    pub fn is_branch(&self) -> bool {
        matches!(self, TreeNode::Branch(_))
    }

    pub fn is_leaf(&self) -> bool {
        matches!(self, TreeNode::Leaf(_))
    }

    pub fn with_disabled(mut self, disabled: bool) -> Self {
        match &mut self {
            TreeNode::Branch(b) => b.disabled = disabled,
            TreeNode::Leaf(l) => l.disabled = disabled,
        }
        self
    }

    pub fn with_icon(mut self, icon: RsxNode) -> Self {
        match &mut self {
            TreeNode::Branch(b) => b.icon = Some(icon),
            TreeNode::Leaf(l) => l.icon = Some(icon),
        }
        self
    }
}

// ---------------------------------------------------------------------------
// Drag & drop
// ---------------------------------------------------------------------------

/// Where a drop lands relative to the target row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropPosition {
    /// Insert as a sibling *above* the target.
    Before,
    /// Insert as a child of the target (only emitted when the target row
    /// has children or is the source's accepted container).
    Inside,
    /// Insert as a sibling *below* the target.
    After,
}

/// Payload passed to `on_move` when a drop completes.
#[derive(Clone, Debug)]
pub struct TreeMoveEvent<V> {
    pub source: V,
    pub target: V,
    pub position: DropPosition,
}

const DRAG_THRESHOLD_PX: f32 = 4.0;

// ---------------------------------------------------------------------------
// TreeView
// ---------------------------------------------------------------------------

pub struct TreeView<V = String>(PhantomData<V>)
where
    V: 'static;

#[derive(Clone)]
#[props]
pub struct TreeViewProps<V: 'static> {
    pub nodes: Vec<TreeNode<V>>,
    /// A bounded, vertically scrolling tree. Omit to retain intrinsic sizing.
    pub virtual_height: Option<f32>,
    /// Initial expanded `value` set when no `expanded_binding` is provided.
    pub default_expanded_items: Option<Vec<V>>,
    /// External binding that owns the expanded `value` set.
    pub expanded_binding: Option<Binding<Vec<V>>>,
    /// Initial selected `value` when no `selected_binding` is provided.
    pub default_selected_item: Option<V>,
    /// External binding that owns the currently selected `value`.
    pub selected_binding: Option<Binding<Option<V>>>,
    /// When set, rows become draggable. Fires after a successful drop
    /// with `{ source, target, position }`. The component does not
    /// mutate `nodes` itself — the host is responsible for computing
    /// the new tree and re-rendering.
    pub on_move: Option<Rc<dyn Fn(TreeMoveEvent<V>)>>,
}

impl<V> RsxComponent<TreeViewProps<V>> for TreeView<V>
where
    V: Clone + PartialEq + std::hash::Hash + 'static,
{
    fn render(props: &TreeViewProps<V>, _children: Vec<RsxNode>) -> RsxNode {
        rsx! {
            <TreeViewView::<V>
                nodes={props.nodes.clone()} virtual_height={props.virtual_height}
                default_expanded_items={props.default_expanded_items.clone()}
                expanded_binding={props.expanded_binding.clone()}
                default_selected_item={props.default_selected_item.clone()}
                selected_binding={props.selected_binding.clone()}
                on_move={props.on_move.clone()}
            />
        }
    }
}

#[rfgui::ui::component]
impl<V> rfgui::ui::RsxTag for TreeView<V>
where
    V: Clone + PartialEq + std::hash::Hash + 'static,
{
    type Props = __TreeViewPropsInit<V>;
    type StrictProps = TreeViewProps<V>;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<rfgui::ui::RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> rfgui::ui::RsxNode {
        <Self as RsxComponent<TreeViewProps<V>>>::render(&props, children)
    }
}

const TREE_ITEM_BASE_PAD_LEFT_PX: f32 = 8.0;
const TREE_ITEM_INDENT_PX: f32 = 16.0;
const TREE_ITEM_ROW_HEIGHT_PX: f32 = 28.0;
const TREE_ITEM_ICON_SLOT_PX: f32 = 18.0;

#[component]
fn TreeViewView<V: Clone + PartialEq + std::hash::Hash + 'static>(
    nodes: &[TreeNode<V>],
    virtual_height: &Option<f32>,
    default_expanded_items: &Option<Vec<V>>,
    expanded_binding: &Option<Binding<Vec<V>>>,
    default_selected_item: &Option<V>,
    selected_binding: &Option<Binding<Option<V>>>,
    on_move: &Option<Rc<dyn Fn(TreeMoveEvent<V>)>>,
) -> RsxNode {
    let theme = use_theme().0;

    let fallback_expanded = use_state(|| default_expanded_items.clone().unwrap_or_default());
    let expanded = expanded_binding
        .clone()
        .unwrap_or_else(|| fallback_expanded.binding())
        .snapshot();

    let fallback_selected = use_state(|| default_selected_item.clone());
    let selected = selected_binding
        .clone()
        .unwrap_or_else(|| fallback_selected.binding())
        .snapshot();

    // DnD state. `pending_drag` and `dragging` are non-reactive cells —
    // mutating them must NOT trigger a rebuild, otherwise the rebuild
    // mid-drag invalidates the pointer-down session before the threshold
    // check can fire `start_drag`. Only `drop_target` is reactive because
    // its value drives the indicator paint.
    let pending_drag: Rc<RefCell<Option<(V, f32, f32)>>> =
        use_state(|| Rc::new(RefCell::new(None::<(V, f32, f32)>))).get();
    let dragging: Rc<RefCell<Option<V>>> = use_state(|| Rc::new(RefCell::new(None::<V>))).get();
    let drop_target = use_state(|| None::<(V, DropPosition)>).binding();

    let expanded_set = expanded.get();
    let selected_value = selected.get();
    let drop_target_value = drop_target.get();
    let drag_enabled = on_move.is_some();

    let mut rows = Vec::new();
    let mut visible = Vec::new();
    collect_rows(nodes, None, 0, &expanded_set, &mut rows, &mut visible);
    let count = rows.len();
    let virtualized = virtual_height.is_some();
    let cursor = use_state(|| None::<V>).binding();
    let focus = use_state(|| None::<bool>).binding();
    let serial = use_state(|| 0u64).binding();
    let current = if virtualized {
        let lookup = |value: &V| rows.iter().position(|r| !r.disabled && &r.value == value);
        cursor
            .get()
            .as_ref()
            .and_then(lookup)
            .or_else(|| selected_value.as_ref().and_then(lookup))
            .or_else(|| rows.iter().position(|r| !r.disabled))
    } else {
        None
    };
    let active = focus.get().and(current);
    let (range, window) = rfgui::ui::use_measured_rows(
        if virtualized { count } else { 0 },
        TREE_ITEM_ROW_HEIGHT_PX,
        virtual_height.unwrap_or(0.),
        2,
        0,
        active
            .filter(|_| focus.get() == Some(true))
            .map(|i| (i, serial.get())),
    );
    let indices = if virtualized { range } else { 0..count };
    let row_nodes: Vec<_> = indices
        .map(|i| {
            let row = &rows[i];
            let mut ancestors = Vec::new();
            if drag_enabled {
                let mut parent = row.parent;
                while let Some(j) = parent {
                    ancestors.push(rows[j].value.clone());
                    parent = rows[j].parent;
                }
                ancestors.reverse();
            }
            render_row(
                visible[i],
                row,
                ancestors,
                expanded_set.contains(&row.value),
                selected_value.as_ref() == Some(&row.value),
                drop_target_value
                    .as_ref()
                    .filter(|(v, _)| v == &row.value)
                    .map(|(_, p)| p.clone()),
                expanded.clone(),
                selected.clone(),
                pending_drag.clone(),
                dragging.clone(),
                drop_target.clone(),
                on_move.clone(),
                drag_enabled,
                virtualized.then(|| cursor.clone()),
                active == Some(i),
            )
        })
        .collect();

    if let Some(height) = *virtual_height {
        let enter = focus.clone();
        let on_focus = rfgui::ui::on_focus(move |e| {
            if e.meta.target_id() == e.meta.current_target_id() {
                if e.reason == rfgui::ui::FocusReason::Restoration
                    && enter.get_committed().is_some()
                {
                    return;
                }
                enter.set(Some(!matches!(
                    e.reason,
                    rfgui::ui::FocusReason::Pointer
                        | rfgui::ui::FocusReason::WindowActivation
                        | rfgui::ui::FocusReason::Restoration
                )));
            }
        });
        let keyboard_focus = focus.clone();
        let on_blur = rfgui::ui::on_blur(move |e| {
            if e.meta.target_id() == e.meta.current_target_id() {
                focus.set(None);
            }
        });
        let key_down = on_key_down(move |event| {
            use rfgui::platform::Key;
            let Some(key) = crate::keyboard::control_key(event) else {
                return;
            };
            let Some(index) = current else { return };
            let row = &rows[index];
            let open = expanded.get_committed().contains(&row.value);
            let enabled = |&i: &usize| !rows[i].disabled;
            let next = match key {
                Key::Home => (0..count).find(enabled),
                Key::End => (0..count).rfind(enabled),
                Key::ArrowUp => (0..index).rfind(enabled),
                Key::ArrowDown => (index + 1..count).find(enabled),
                Key::ArrowRight | Key::ArrowLeft
                    if row.branch && (key == Key::ArrowRight) != open =>
                {
                    toggle(&expanded, row.value.clone());
                    None
                }
                Key::ArrowRight => (index + 1..count)
                    .take_while(|&j| rows[j].depth > row.depth)
                    .find(|&j| rows[j].parent == Some(index) && !rows[j].disabled),
                Key::ArrowLeft => {
                    let mut parent = row.parent;
                    while let Some(i) = parent
                        && rows[i].disabled
                    {
                        parent = rows[i].parent;
                    }
                    parent
                }
                Key::Enter | Key::Space => {
                    if !event.key.repeat {
                        selected.set(Some(row.value.clone()));
                        if row.branch {
                            toggle(&expanded, row.value.clone());
                        }
                    }
                    None
                }
                _ => return,
            };
            keyboard_focus.set(Some(true));
            cursor.set(Some(rows[next.unwrap_or(index)].value.clone()));
            serial.update(|s| *s = s.wrapping_add(1));
            event.meta.mark_handled();
            event.meta.stop_propagation();
        });
        return rsx! {
            <Element semantics={Semantics::new(AriaRole::Tree).collection(count)}
                focusable={current.is_some()} on_key_down={key_down} on_focus={on_focus} on_blur={on_blur}
                scroll_window={window} style={{
                    width:Length::percent(100.),height:Length::px(height),
                    scroll_direction:rfgui::style::ScrollDirection::Vertical,
                    layout:Layout::flow().column().no_wrap(),flex:flex().shrink(0.),
                    background:theme.color.layer.surface.clone(),
                }}>
                {row_nodes}
            </Element>
        };
    }

    let key_down = on_key_down(move |event| {
        use rfgui::platform::Key;
        let Some(key) = crate::keyboard::focused_key(event) else {
            return;
        };
        if !matches!(key, Key::ArrowRight | Key::ArrowLeft) {
            crate::keyboard::move_group(event, true, false);
            return;
        }
        let group = event.meta.current_target();
        let Some(index) = group
            .roving_items()
            .position(|id| id == Some(event.meta.target_id()))
        else {
            return;
        };
        let Some(row) = rows.get(index) else { return };
        let right = key == Key::ArrowRight;
        let open = expanded.get_committed().contains(&row.value);
        if row.branch && right != open {
            let value = row.value.clone();
            expanded.update(move |values| {
                if right {
                    if !values.contains(&value) {
                        values.push(value);
                    }
                } else {
                    values.retain(|v| v != &value);
                }
            });
        } else {
            let target = if right {
                // Only direct children belong to this step. A disabled child
                // must not redirect focus into a different branch.
                rows.iter()
                    .zip(group.roving_items())
                    .skip(index + 1)
                    .take_while(|(child, _)| child.depth > row.depth)
                    .find_map(|(child, id)| id.filter(|_| child.depth == row.depth + 1))
            } else {
                // Skip disabled ancestors without crossing into a sibling.
                let mut depth = row.depth;
                rows.iter()
                    .zip(group.roving_items())
                    .take(index)
                    .rev()
                    .find_map(|(parent, id)| {
                        if parent.depth >= depth {
                            return None;
                        }
                        depth = parent.depth;
                        id
                    })
            };
            if let Some(target) = target.and_then(|id| event.meta.node(id)) {
                target.focus();
            }
        }
        event.meta.mark_handled();
        event.meta.stop_propagation();
    });
    rsx! {
        <Element semantics={Semantics::new(AriaRole::Tree)} roving={RovingFocus::Group} on_key_down={key_down} style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            background: theme.color.layer.surface.clone(),
        }}>
            {row_nodes}
        </Element>
    }
}

struct VisibleRow<V> {
    value: V,
    depth: usize,
    branch: bool,
    disabled: bool,
    parent: Option<usize>,
    sibling: usize,
    siblings: usize,
}

// Keep navigation metadata for expanded nodes, but create host nodes,
// drag handlers and ancestor paths only for the mounted interval.
fn collect_rows<'a, V: Clone + PartialEq>(
    nodes: &'a [TreeNode<V>],
    parent: Option<usize>,
    depth: usize,
    expanded: &[V],
    rows: &mut Vec<VisibleRow<V>>,
    visible: &mut Vec<&'a TreeNode<V>>,
) {
    for (sibling, node) in nodes.iter().enumerate() {
        let index = rows.len();
        rows.push(VisibleRow {
            value: node.value().clone(),
            depth,
            branch: node.is_branch(),
            disabled: node.disabled(),
            parent,
            sibling,
            siblings: nodes.len(),
        });
        visible.push(node);
        if node.is_branch() && expanded.contains(node.value()) {
            collect_rows(
                node.children(),
                Some(index),
                depth + 1,
                expanded,
                rows,
                visible,
            );
        }
    }
}

fn toggle<V: Clone + PartialEq + 'static>(expanded: &Binding<Vec<V>>, value: V) {
    expanded.update(move |values| {
        if values.contains(&value) {
            values.retain(|v| v != &value);
        } else {
            values.push(value);
        }
    });
}

fn render_row<V: Clone + PartialEq + std::hash::Hash + 'static>(
    node: &TreeNode<V>,
    row: &VisibleRow<V>,
    ancestor_values: Vec<V>,
    is_expanded: bool,
    is_selected: bool,
    row_drop_position: Option<DropPosition>,
    expanded_binding: Binding<Vec<V>>,
    selected_binding: Binding<Option<V>>,
    pending_drag_cell: Rc<RefCell<Option<(V, f32, f32)>>>,
    dragging_cell: Rc<RefCell<Option<V>>>,
    drop_target_binding: Binding<Option<(V, DropPosition)>>,
    on_move: Option<Rc<dyn Fn(TreeMoveEvent<V>)>>,
    drag_enabled: bool,
    cursor: Option<Binding<Option<V>>>,
    active: bool,
) -> RsxNode {
    let depth = row.depth;
    let virtualized = cursor.is_some();
    let theme = use_theme().0;

    let value = node.value().clone();
    let label = node.label().to_string();
    let disabled = node.disabled();
    let is_branch = node.is_branch();

    let value_for_click = value.clone();
    let click = ClickHandlerProp::new(move |_event| {
        if disabled {
            return;
        }
        if let Some(cursor) = &cursor {
            cursor.set(Some(value_for_click.clone()));
        }
        selected_binding.set(Some(value_for_click.clone()));
        if is_branch {
            toggle(&expanded_binding, value_for_click.clone());
        }
    });

    let row_pad_left =
        Length::px(TREE_ITEM_BASE_PAD_LEFT_PX + (depth as f32) * TREE_ITEM_INDENT_PX);

    let row_background: Box<dyn ColorLike> = if disabled {
        Box::new(Color::transparent())
    } else if active {
        theme.color.state.hover.clone()
    } else if is_selected {
        theme.color.state.active.clone()
    } else {
        Box::new(Color::transparent())
    };

    let row_hover_background: Box<dyn ColorLike> = if disabled {
        Box::new(Color::transparent())
    } else if is_selected {
        theme.color.state.active.clone()
    } else {
        theme.color.state.hover.clone()
    };

    let row_text_color = if disabled {
        theme.color.text.disabled.clone()
    } else {
        theme.color.text.primary.clone()
    };

    let chevron_color: Box<dyn ColorLike> = if disabled {
        theme.color.text.disabled.clone()
    } else {
        theme.color.text.secondary.clone()
    };

    let chevron_slot = if is_branch {
        rsx! {
            <Element style={{
                width: Length::px(TREE_ITEM_ICON_SLOT_PX),
                height: Length::px(TREE_ITEM_ICON_SLOT_PX),
                layout: Layout::flex().align(Align::Center),
                color: chevron_color.clone(),
                transition: [
                    Transition::new(
                        TransitionProperty::Transform,
                        theme.motion.duration.fast,
                    )
                    .ease_in_out(),
                ],
                transform: if is_expanded {
                    Transform::new([Rotate::z(Angle::deg(90.0))])
                } else {
                    Transform::new([Rotate::z(Angle::deg(0.0))])
                },
            }}>
                <ChevronRightIcon style={{
                    font_size: theme.typography.size.md,
                    color: chevron_color.clone(),
                }} />
            </Element>
        }
    } else {
        rsx! {
            <Element style={{
                width: Length::px(TREE_ITEM_ICON_SLOT_PX),
                height: Length::px(TREE_ITEM_ICON_SLOT_PX),
            }} />
        }
    };

    // Resolve which icon to render. `expanded_icon` wins when expanded;
    // otherwise fall back to `icon`.
    let active_icon: Option<RsxNode> = if is_expanded {
        node.expanded_icon().or_else(|| node.icon()).cloned()
    } else {
        node.icon().cloned()
    };

    let icon_color: Box<dyn ColorLike> = if disabled {
        theme.color.text.disabled.clone()
    } else {
        theme.color.text.secondary.clone()
    };

    let icon_slot = match active_icon {
        Some(icon) => rsx! {
            <Element style={{
                width: Length::px(TREE_ITEM_ICON_SLOT_PX),
                height: Length::px(TREE_ITEM_ICON_SLOT_PX),
                layout: Layout::flex().align(Align::Center),
                font_size: theme.typography.size.md,
                color: icon_color.clone(),
            }}>
                {icon}
            </Element>
        },
        None => RsxNode::fragment(vec![]),
    };

    // Drop indicator rendered as an absolutely-positioned overlay child so
    // it never affects the row's layout (border / box-shadow alternatives
    // either shift sibling content or are clipped by the parent's flex
    // axis). The overlay is added as the last child below.
    let drop_indicator: RsxNode = match &row_drop_position {
        Some(DropPosition::Before) => rsx! {
            <Element style={{
                position: Position::absolute()
                    .top(Length::Zero)
                    .left(Length::Zero)
                    .right(Length::Zero),
                height: Length::px(2.0),
                background: theme.color.primary.base.clone(),
            }} />
        },
        Some(DropPosition::After) => rsx! {
            <Element style={{
                position: Position::absolute()
                    .bottom(Length::Zero)
                    .left(Length::Zero)
                    .right(Length::Zero),
                height: Length::px(2.0),
                background: theme.color.primary.base.clone(),
            }} />
        },
        Some(DropPosition::Inside) => rsx! {
            <Element style={{
                position: Position::absolute()
                    .top(Length::Zero)
                    .left(Length::Zero)
                    .right(Length::Zero)
                    .bottom(Length::Zero),
                border: Border::uniform(Length::px(2.0), theme.color.primary.base.as_ref()),
            }} />
        },
        None => RsxNode::fragment(vec![]),
    };

    // --- DnD handlers -------------------------------------------------------
    // Attached unconditionally; they early-return when `drag_enabled` is
    // false so callers that don't pass `on_move` get a plain TreeView.
    //
    // `pending_drag_cell` and `dragging_cell` are non-reactive — mutating
    // them does NOT trigger a rebuild. This is critical: `pointer_down` →
    // `pointer_move` → `start_drag` is a continuous gesture; rebuilding
    // mid-gesture invalidates the pointer-down session and loses the drag.

    let pointer_down = {
        let pending = pending_drag_cell.clone();
        let value = value.clone();
        on_pointer_down(move |event| {
            if !drag_enabled || disabled {
                return;
            }
            *pending.borrow_mut() = Some((
                value.clone(),
                event.pointer.viewport_x,
                event.pointer.viewport_y,
            ));
        })
    };

    let pointer_move = {
        let pending = pending_drag_cell.clone();
        let value = value.clone();
        on_pointer_move(move |event| {
            if !drag_enabled {
                return;
            }
            let snapshot = pending.borrow().clone();
            let Some((pending_value, start_x, start_y)) = snapshot else {
                return;
            };
            if pending_value != value {
                return;
            }
            let dx = event.pointer.viewport_x - start_x;
            let dy = event.pointer.viewport_y - start_y;
            if event.pointer.pointer_type == rfgui::platform::PointerType::Touch
                && dy.abs() >= dx.abs()
            {
                return;
            }
            if (dx * dx + dy * dy).sqrt() < DRAG_THRESHOLD_PX {
                return;
            }
            *pending.borrow_mut() = None;
            let source_id = event.meta.target_id();
            event
                .viewport
                .start_drag(source_id, Vec::new(), DragEffect::Move);
        })
    };

    let pointer_up = {
        let pending = pending_drag_cell.clone();
        on_pointer_up(move |_event| {
            *pending.borrow_mut() = None;
        })
    };

    let drag_start = {
        let dragging = dragging_cell.clone();
        let value = value.clone();
        on_drag_start(move |_event| {
            *dragging.borrow_mut() = Some(value.clone());
        })
    };

    let drag_over = {
        let dragging = dragging_cell.clone();
        let drop_target = drop_target_binding.clone();
        let value = value.clone();
        let ancestor_values = ancestor_values.clone();
        on_drag_over(move |event| {
            if disabled {
                drop_target.set(None);
                return;
            }
            let source = dragging.borrow().clone();
            let Some(source) = source else {
                return;
            };
            if source == value {
                // Reject dropping onto self.
                drop_target.set(None);
                return;
            }
            if ancestor_values.iter().any(|ancestor| ancestor == &source) {
                // Reject dropping an ancestor into its own descendant.
                drop_target.set(None);
                return;
            }
            let y = event.pointer.local_y;
            let h = TREE_ITEM_ROW_HEIGHT_PX;
            // Branch rows split into 3 equal zones so the "drop as last
            // sibling" and "drop into the branch" zones are both distinct
            // and big enough to hit. Leaves only need 2 zones.
            let position = if is_branch {
                if y < h * (1.0 / 3.0) {
                    DropPosition::Before
                } else if y > h * (2.0 / 3.0) {
                    DropPosition::After
                } else {
                    DropPosition::Inside
                }
            } else if y < h * 0.5 {
                DropPosition::Before
            } else {
                DropPosition::After
            };
            let next = Some((value.clone(), position));
            if drop_target.get_committed() != next {
                drop_target.set(next);
            }
            event.accept(DragEffect::Move);
        })
    };

    let drag_leave = {
        let drop_target = drop_target_binding.clone();
        let value = value.clone();
        on_drag_leave(move |_event| {
            if drop_target
                .get_committed()
                .as_ref()
                .is_some_and(|(target, _)| target == &value)
            {
                drop_target.set(None);
            }
        })
    };

    let drop_handler = {
        let dragging = dragging_cell.clone();
        let drop_target = drop_target_binding.clone();
        let pending = pending_drag_cell.clone();
        let on_move_cb = on_move.clone();
        let value = value.clone();
        on_drop(move |_event| {
            let source = dragging.borrow().clone();
            let target = drop_target.get_committed();
            *dragging.borrow_mut() = None;
            *pending.borrow_mut() = None;
            drop_target.set(None);
            let (Some(src), Some((tgt, pos))) = (source, target) else {
                return;
            };
            if tgt != value || src == tgt {
                return;
            }
            if let Some(cb) = on_move_cb.as_ref() {
                cb(TreeMoveEvent {
                    source: src,
                    target: tgt,
                    position: pos,
                });
            }
        })
    };

    let drag_end = {
        let dragging = dragging_cell.clone();
        let drop_target = drop_target_binding.clone();
        let pending = pending_drag_cell.clone();
        on_drag_end(move |_event| {
            *dragging.borrow_mut() = None;
            *pending.borrow_mut() = None;
            drop_target.set(None);
        })
    };

    rsx! {
        <Element
            // React-style key: identity = node.value. Sibling reorder /
            // insert / delete keep row state aligned via reconciliation.
            key={value.clone()}
            disabled={disabled}
            focusable={!virtualized}
            active_descendant={active}
            roving={if virtualized {RovingFocus::Boundary} else if is_selected { RovingFocus::Preferred } else { RovingFocus::Item }}
            semantics={Semantics {
                expanded: is_branch.then_some(is_expanded),
                level: Some(depth+1),
                ..Semantics::new(AriaRole::TreeItem).item(row.sibling,row.siblings).selected(is_selected)
            }}
            keyboard_activation={KeyboardActivation::Button}
            style={{
                width: Length::percent(100.0),
                height: Length::px(TREE_ITEM_ROW_HEIGHT_PX),
                layout: Layout::flex().align(Align::Center),
                padding: Padding::uniform(Length::Zero)
                    .left(row_pad_left)
                    .right(theme.spacing.sm),
                gap: theme.spacing.sm,
                background: row_background,
                cursor: if disabled { Cursor::Default } else { Cursor::Pointer },
                border: Border::uniform(Length::Zero, theme.color.border.as_ref()),
                transition: [
                    Transition::new(
                        TransitionProperty::BackgroundColor,
                        theme.motion.duration.fast,
                    )
                    .ease_in_out(),
                ],
                hover: {
                    background: row_hover_background,
                },
            }}
            on_click={click}
            on_pointer_down={pointer_down}
            on_pointer_move={pointer_move}
            on_pointer_cancel={{
                let pending=pending_drag_cell.clone();
                rfgui::ui::PointerCancelHandler::new(move |_| *pending.borrow_mut()=None)
            }}
            on_pointer_up={pointer_up}
            on_drag_start={drag_start}
            on_drag_over={drag_over}
            on_drag_leave={drag_leave}
            on_drop={drop_handler}
            on_drag_end={drag_end}
        >
            {chevron_slot}
            {icon_slot}
            <Element style={{
                flex: flex().grow(1.0).shrink(1.0),
                min_width: Length::Zero,
                color: row_text_color.clone(),
                font_size: theme.typography.size.sm,
            }}>
                <Text style={{ text_wrap: TextWrap::NoWrap }}>{label}</Text>
            </Element>
            {drop_indicator}
        </Element>
    }
}
