//! Axis-layout measure pipeline.
//!
//! Phase F3 of the layout functional refactor. Extracted from
//! `Element::measure_flex_children`. `measure_axis` orchestrates child
//! measure + `compute_flex_info` and returns owned outputs the caller writes
//! back into its component state.

use crate::style::Layout;
use crate::view::base_component::{Element, ElementTrait, FlexProps, LayoutConstraints, Size};
use crate::view::layout::flex_solver::{
    FlexSolverInputs, compute_flex_info, flex_hypothetical_main,
};
use crate::view::layout::types::FlexLayoutInfo;
use crate::view::node_arena::{NodeArena, NodeKey};

/// How the measuring now going on treats what it finds. A flex container
/// measures each child twice: it tries the child to learn a size, then
/// settles it at the one it gets. Nested, that doubles with every level, so a
/// subtree tried again answers with the sizes it remembers and stays as it is.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MeasureRun {
    /// Counts layout passes. Nothing changes a subtree within one, so what a
    /// pass measured stays true for the rest of it.
    pass: u32,
    /// Only the resulting size matters: the subtree is measured again before
    /// it is placed.
    pub trying: bool,
    /// A child answered from memory, so its geometry is that of other
    /// constraints and whatever contains it has to be measured again.
    pub unsettled: bool,
    active: bool,
}

impl MeasureRun {
    pub fn begin(&mut self) {
        *self = Self {
            pass: self.pass.wrapping_add(1),
            active: true,
            ..Self::default()
        };
    }

    pub fn end(&mut self) {
        self.active = false;
    }

    pub fn pass(self) -> Option<u32> {
        self.active.then_some(self.pass)
    }

    pub fn number(self) -> u32 {
        self.pass
    }
}

/// The layout pass has refreshed dirty aggregates. Preserve native measured
/// geometry only when the exact existing no-op contract holds, including
/// proposals and assigned dimensions. Unknown hosts still receive measure.
pub(crate) fn measure_child_if_needed(
    arena: &mut NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
) {
    let reuse = arena.get(key).and_then(|node| {
        let element = node.element.as_any().downcast_ref::<Element>()?;
        element
            .can_reuse_measure_output(constraints, arena)
            .then(|| element.measure_is_noop(constraints, arena))
    });
    if let Some(no_mutation) = reuse {
        if !no_mutation {
            // Preserve measure's assignment reset even when its geometry is
            // reusable. This remains tracked mutable access, not a dirty clear.
            if let Some(mut node) = arena.get_mut(key) {
                node.element
                    .as_any_mut()
                    .downcast_mut::<Element>()
                    .expect("native host checked above")
                    .clear_reusable_measure_assignment();
            }
        }
        crate::ui::work_profile::count(|p| p.measure_reuses += 1);
        return;
    }
    let trying = arena.measure_run.trying;
    arena.with_element_taken(key, |child, arena| {
        // Other hosts do not say what they read of their children.
        arena.measure_run.trying &= child.as_any().is::<Element>();
        child.measure(constraints, arena);
    });
    arena.measure_run.trying = trying;
}

fn is_settled(arena: &NodeArena, key: NodeKey, constraints: LayoutConstraints) -> bool {
    arena.get(key).is_some_and(|node| {
        let element = node.element.as_any().downcast_ref::<Element>();
        element.is_some_and(|element| element.can_reuse_measure_output(constraints, arena))
    })
}

fn remembered_size(
    arena: &NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
) -> Option<(f32, f32)> {
    let node = arena.get(key)?;
    let element = node.element.as_any().downcast_ref::<Element>()?;
    let size = element.remembered_measured_size(constraints, arena)?;
    crate::ui::work_profile::count(|p| p.measure_reuses += 1);
    Some(size)
}

fn measured_size(arena: &NodeArena, key: NodeKey) -> (f32, f32) {
    arena
        .get(key)
        .map_or((0.0, 0.0), |node| node.element.measured_size())
}

/// The size a flex child takes under `constraints`, to decide on the ones
/// [`settle_child`] then gives it.
fn try_flex_child(
    arena: &mut NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
) -> (f32, f32) {
    if let Some(size) = remembered_size(arena, key, constraints) {
        return size;
    }
    let outer = arena.measure_run;
    arena.measure_run.trying = true;
    measure_child_if_needed(arena, key, constraints);
    arena.measure_run = outer;
    measured_size(arena, key)
}

/// The size of a child at the constraints it gets. The child is measured
/// there too, unless all of this is only being tried.
pub(crate) fn settle_child(
    arena: &mut NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
) -> (f32, f32) {
    if arena.measure_run.trying
        && !is_settled(arena, key, constraints)
        && let Some(size) = remembered_size(arena, key, constraints)
    {
        arena.measure_run.unsettled = true;
        return size;
    }
    measure_child_if_needed(arena, key, constraints);
    measured_size(arena, key)
}

/// What the solver reads of a child that measured to `size`.
pub(crate) fn flex_child_props(element: &dyn ElementTrait, size: (f32, f32)) -> FlexProps {
    let mut props = element.flex_props();
    // The intrinsic size of an `Element` is the one it measured to. Its own
    // geometry may be that of other constraints.
    if element.as_any().is::<Element>() {
        props.intrinsic_width = Some(size.0);
        props.intrinsic_height = Some(size.1);
    }
    props
}

/// Each child of a flex row is first measured against the whole row, and
/// the solver takes a content-sized child's measured width as its minimum.
/// When the children overflow, the content-sized ones share what the other
/// children (at the size the solver starts them at) and gaps leave. A child
/// whose width fits an even share keeps it; wider children are measured
/// again at the share, so wrapping content wraps there. The solver then
/// shrinks the other children as usual if the row still overflows.
fn fit_flex_row(inputs: &MeasureAxisInputs<'_>, sizes: &mut [(f32, f32)], arena: &mut NodeArena) {
    let mut in_flow = 0_usize;
    let mut fixed_width = 0.0_f32;
    let mut auto_widths = Vec::new();
    for (index, &key) in inputs.children.iter().enumerate() {
        if inputs.absolute_mask.get(index).copied().unwrap_or(false) {
            continue;
        }
        let Some(node) = arena.get(key) else {
            continue;
        };
        in_flow += 1;
        let props = flex_child_props(node.element.as_ref(), sizes[index]);
        let width = sizes[index].0.max(0.0);
        if props.auto_min_main(true).is_some() {
            auto_widths.push((index, width));
        } else {
            fixed_width += flex_hypothetical_main(
                &props,
                width,
                true,
                inputs.main_limit,
                inputs.viewport_width,
                inputs.viewport_height,
            );
        }
    }
    let gaps = inputs.solver_gap * in_flow.saturating_sub(1) as f32;
    let natural = fixed_width + gaps + auto_widths.iter().map(|(_, w)| w).sum::<f32>();
    if natural <= inputs.child_available_width + 0.01 {
        return;
    }

    auto_widths.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut remaining = (inputs.child_available_width - gaps - fixed_width).max(0.0);
    let mut unassigned = auto_widths.len();
    for (index, width) in auto_widths {
        let share = remaining / unassigned as f32;
        unassigned -= 1;
        let mut used = width;
        if width > share + 0.01 {
            sizes[index] = try_flex_child(
                arena,
                inputs.children[index],
                LayoutConstraints {
                    max_width: share,
                    max_height: inputs.child_available_height,
                    viewport_width: inputs.viewport_width,
                    viewport_height: inputs.viewport_height,
                    percent_base_width: inputs.child_percent_base_width,
                    percent_base_height: inputs.child_percent_base_height,
                },
            );
            used = sizes[index].0.max(0.0);
        }
        remaining = (remaining - used).max(0.0);
    }
}

/// Inputs to `measure_axis`.
pub(crate) struct MeasureAxisInputs<'a> {
    pub layout: Layout,
    pub children: &'a [NodeKey],
    pub absolute_mask: &'a [bool],
    pub is_row: bool,
    pub is_real_flex: bool,
    pub solver_wrap: bool,
    pub solver_gap: f32,
    pub main_limit: f32,
    pub main_min: f32,
    pub child_available_width: f32,
    pub child_available_height: f32,
    pub child_percent_base_width: Option<f32>,
    pub child_percent_base_height: Option<f32>,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// Outputs of `measure_axis`. Caller writes these back into its
/// component state (auto-fill width/height, content_size, flex_info cache).
pub(crate) struct MeasureAxisOutputs {
    pub flex_info: FlexLayoutInfo,
    pub content_size: Size,
}

/// Orchestrate child measure + axis solver for an axis-layout container.
///
/// Returns `(flex_info, content_size)`. Auto-size for the container itself
/// is the caller's responsibility (it knows which dimensions are `Auto`
/// and the relevant insets to add).
pub(crate) fn measure_axis(
    inputs: MeasureAxisInputs<'_>,
    arena: &mut NodeArena,
) -> MeasureAxisOutputs {
    let constraints = LayoutConstraints {
        max_width: inputs.child_available_width,
        max_height: inputs.child_available_height,
        viewport_width: inputs.viewport_width,
        viewport_height: inputs.viewport_height,
        percent_base_width: inputs.child_percent_base_width,
        percent_base_height: inputs.child_percent_base_height,
    };
    let mut sizes = smallvec::SmallVec::<[(f32, f32); 8]>::with_capacity(inputs.children.len());
    for (index, &key) in inputs.children.iter().enumerate() {
        // The solver settles the children in the flow and no others.
        let solved =
            inputs.is_real_flex && !inputs.absolute_mask.get(index).copied().unwrap_or(false);
        sizes.push(if solved {
            try_flex_child(arena, key, constraints)
        } else {
            settle_child(arena, key, constraints)
        });
    }
    if inputs.is_row && inputs.is_real_flex {
        fit_flex_row(&inputs, &mut sizes, arena);
    }

    let flex_info = compute_flex_info(
        FlexSolverInputs {
            layout_kind: inputs.layout,
            children: inputs.children,
            absolute_mask: inputs.absolute_mask,
            sizes: &sizes,
            is_row: inputs.is_row,
            is_real_flex: inputs.is_real_flex,
            wrap: inputs.solver_wrap,
            gap: inputs.solver_gap,
            main_limit: inputs.main_limit,
            main_min: inputs.main_min,
            child_available_width: inputs.child_available_width,
            child_available_height: inputs.child_available_height,
            viewport_width: inputs.viewport_width,
            viewport_height: inputs.viewport_height,
            child_percent_base_width: inputs.child_percent_base_width,
            child_percent_base_height: inputs.child_percent_base_height,
        },
        arena,
    );

    let content_size = if inputs.is_row {
        Size {
            width: flex_info.total_main,
            height: flex_info.total_cross,
        }
    } else {
        Size {
            width: flex_info.total_cross,
            height: flex_info.total_main,
        }
    };

    MeasureAxisOutputs {
        flex_info,
        content_size,
    }
}
