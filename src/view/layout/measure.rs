//! Axis-layout measure pipeline.
//!
//! Phase F3 of the layout functional refactor. Extracted from
//! `Element::measure_flex_children`. `measure_axis` orchestrates child
//! measure + `compute_flex_info` and returns owned outputs the caller writes
//! back into its component state.

use crate::style::{CrossSize, Layout};
use crate::view::base_component::{
    Element, ElementTrait, FlexProps, GivenAxes, LayoutConstraints, Layoutable, Size,
};
use crate::view::layout::SCROLL_EXPANDED_LIMIT;
use crate::view::layout::flex_solver::{FlexSolverInputs, compute_flex_info, flex_main_range};
use crate::view::layout::types::FlexLayoutInfo;
use crate::view::node_arena::{NodeArena, NodeKey};
use smallvec::SmallVec;
use std::num::NonZeroU32;

/// How the measuring now going on treats what it finds. A flex container
/// measures each child twice: it tries the child to learn a size, then
/// settles it at the one it gets. Nested, that doubles with every level, so a
/// subtree tried again answers with the sizes it remembers and stays as it is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MeasureRun {
    /// Counts layout passes. Nothing changes a subtree within one, so what a
    /// pass measured stays true for the rest of it.
    pass: NonZeroU32,
    /// Only the resulting size matters: the subtree is measured again before
    /// it is placed.
    pub trying: bool,
    /// A child answered from memory, so its geometry is that of other
    /// constraints and whatever contains it has to be measured again.
    pub unsettled: bool,
    active: bool,
}

impl Default for MeasureRun {
    fn default() -> Self {
        Self {
            pass: NonZeroU32::MIN,
            trying: false,
            unsettled: false,
            active: false,
        }
    }
}

impl MeasureRun {
    pub fn begin(&mut self) {
        *self = Self {
            pass: self.pass.checked_add(1).unwrap_or(NonZeroU32::MIN),
            active: true,
            ..Self::default()
        };
    }

    pub fn end(&mut self) {
        self.active = false;
    }

    pub fn pass(self) -> Option<NonZeroU32> {
        self.active.then_some(self.pass)
    }

    pub fn number(self) -> NonZeroU32 {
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
    measure_child_as(arena, key, constraints, GivenAxes::default());
}

/// [`measure_child_if_needed`], where the child has no say about its size on
/// the axes in `given`.
fn measure_child_as(
    arena: &mut NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
    given: GivenAxes,
) {
    let reuse = arena.get(key).and_then(|node| {
        let element = node.element.as_any().downcast_ref::<Element>()?;
        element
            .can_reuse_measure_output((constraints, given), arena)
            .then(|| element.measure_is_noop((constraints, given), arena))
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
        match child.as_any_mut().downcast_mut::<Element>() {
            Some(element) => element.measure_as((constraints, given).into(), arena),
            None => child.measure(constraints, arena),
        }
    });
    arena.measure_run.trying = trying;
}

fn is_settled(
    arena: &NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
    given: GivenAxes,
) -> bool {
    arena.get(key).is_some_and(|node| {
        let element = node.element.as_any().downcast_ref::<Element>();
        element.is_some_and(|element| element.can_reuse_measure_output((constraints, given), arena))
    })
}

fn remembered_size(
    arena: &NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
    given: GivenAxes,
) -> Option<(f32, f32)> {
    let node = arena.get(key)?;
    let element = node.element.as_any().downcast_ref::<Element>()?;
    let size = element.remembered_measured_size((constraints, given), arena)?;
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
    if let Some(size) = remembered_size(arena, key, constraints, GivenAxes::default()) {
        return size;
    }
    let outer = arena.measure_run;
    arena.measure_run.trying = true;
    measure_child_if_needed(arena, key, constraints);
    arena.measure_run = outer;
    measured_size(arena, key)
}

/// The size of a child at the constraints it gets, which on the axes in
/// `given` are that size. The child is measured there too, unless all of this
/// is only being tried.
pub(crate) fn settle_child(
    arena: &mut NodeArena,
    key: NodeKey,
    constraints: LayoutConstraints,
    given: GivenAxes,
) -> (f32, f32) {
    if arena.measure_run.trying
        && !is_settled(arena, key, constraints, given)
        && let Some(size) = remembered_size(arena, key, constraints, given)
    {
        arena.measure_run.unsettled = true;
        return size;
    }
    measure_child_as(arena, key, constraints, given);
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

/// Each child of a flex container is first measured against all of its space,
/// and the solver takes a content-sized child's measured size as its minimum.
/// When the children overflow, the content-sized ones share what the other
/// children (at the size the solver starts them at) and gaps leave. Those that
/// give way are left to the solver, and take no more than their minimum here.
/// A child that fits an even share keeps its size; a larger one is measured
/// again at the share, so wrapping content wraps there and nested containers
/// fit themselves into it. One that scrolls takes the share as it is. The
/// solver then shrinks the other children as usual if the line still overflows.
///
/// Returns the children that scroll and got less than their content takes.
fn fit_flex_line(
    inputs: &MeasureAxisInputs<'_>,
    sizes: &mut [(f32, f32)],
    arena: &mut NodeArena,
) -> SmallVec<[usize; 2]> {
    let is_row = inputs.is_row;
    let mut cut = SmallVec::new();
    let available = if is_row {
        inputs.child_available_width
    } else {
        inputs.child_available_height
    };
    if available >= SCROLL_EXPANDED_LIMIT {
        return cut;
    }
    let main_of = |size: (f32, f32)| if is_row { size.0 } else { size.1 }.max(0.0);
    let mut in_flow = 0_usize;
    let mut fixed = 0.0_f32;
    let mut flexible = Vec::new();
    for (index, &key) in inputs.children.iter().enumerate() {
        if inputs.absolute_mask.get(index).copied().unwrap_or(false) {
            continue;
        }
        let Some(node) = arena.get(key) else {
            continue;
        };
        in_flow += 1;
        let props = flex_child_props(node.element.as_ref(), sizes[index]);
        let main = main_of(sizes[index]);
        let gives_way = props.gives_way(is_row);
        if props.is_content_sized(is_row) && !gives_way {
            flexible.push((index, main));
        } else {
            let (start, least) = flex_main_range(
                &props,
                main,
                is_row,
                inputs.main_limit,
                inputs.viewport_width,
                inputs.viewport_height,
            );
            fixed += if gives_way { least } else { start };
        }
    }
    let gaps = inputs.solver_gap * in_flow.saturating_sub(1) as f32;
    let natural = fixed + gaps + flexible.iter().map(|(_, main)| main).sum::<f32>();
    if natural <= available + 0.01 {
        return cut;
    }

    flexible.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut remaining = available - gaps - fixed;
    let mut unassigned = flexible.len();
    let mut scrolling = SmallVec::<[usize; 2]>::new();
    for (index, natural) in flexible {
        let share = remaining.max(0.0) / unassigned as f32;
        unassigned -= 1;
        let key = inputs.children[index];
        let scrolls = scrolls_along(arena, key, is_row);
        if scrolls {
            scrolling.push(index);
        }
        if natural > share + 0.01 {
            if scrolls {
                set_main(&mut sizes[index], is_row, share);
                cut.push(index);
            } else if is_row || fits_its_height(arena, key) {
                let (max_width, max_height) = if is_row {
                    (share, inputs.child_available_height)
                } else {
                    (inputs.child_available_width, share)
                };
                sizes[index] = try_flex_child(
                    arena,
                    key,
                    LayoutConstraints {
                        max_width,
                        max_height,
                        viewport_width: inputs.viewport_width,
                        viewport_height: inputs.viewport_height,
                        percent_base_width: inputs.child_percent_base_width,
                        percent_base_height: inputs.child_percent_base_height,
                    },
                );
            }
        }
        remaining -= main_of(sizes[index]);
    }
    // Content that does not get smaller took more than its share.
    for index in scrolling.into_iter().rev() {
        if remaining >= -0.01 {
            break;
        }
        let main = main_of(sizes[index]);
        let taken = main.min(-remaining);
        set_main(&mut sizes[index], is_row, main - taken);
        remaining += taken;
        if !cut.contains(&index) {
            cut.push(index);
        }
    }
    cut
}

fn set_main(size: &mut (f32, f32), is_row: bool, main: f32) {
    if is_row {
        size.0 = main;
    } else {
        size.1 = main;
    }
}

fn scrolls_along(arena: &NodeArena, key: NodeKey, is_row: bool) -> bool {
    arena.get(key).is_some_and(|node| {
        (node.element.as_any().downcast_ref::<Element>())
            .is_some_and(|element| element.scrolls_along(is_row))
    })
}

/// Whether the height a child is offered can change the one it measures to.
fn fits_its_height(arena: &NodeArena, key: NodeKey) -> bool {
    arena.get(key).is_some_and(|node| {
        (node.element.as_any().downcast_ref::<Element>())
            .is_none_or(|element| element.fits_its_height(arena))
    })
}

/// Children sized by their content take the cross size of the largest on
/// their line. Measured again there, their own children can refer to it. A
/// width needs none of that: what an auto width is offered is known as it is.
fn settle_stretched_heights(
    inputs: &MeasureAxisInputs<'_>,
    flex_info: &FlexLayoutInfo,
    arena: &mut NodeArena,
) {
    for (line, &line_cross) in flex_info.lines.iter().zip(&flex_info.line_cross_max) {
        for item in line {
            let key = inputs.children[item.child_index];
            let stretches = item.cross + 0.01 < line_cross
                && arena.get(key).is_some_and(|node| {
                    (node.element.as_any().downcast_ref::<Element>()).is_some_and(|element| {
                        element.flex_props().allows_cross_stretch(true)
                            && element.has_children_to_measure()
                    })
                });
            if !stretches {
                continue;
            }
            if arena.measure_run.trying {
                arena.measure_run.unsettled = true;
                continue;
            }
            measure_child_as(
                arena,
                key,
                LayoutConstraints {
                    max_width: item.main,
                    max_height: line_cross,
                    viewport_width: inputs.viewport_width,
                    viewport_height: inputs.viewport_height,
                    percent_base_width: inputs.child_percent_base_width,
                    percent_base_height: inputs.child_percent_base_height,
                },
                GivenAxes {
                    width: true,
                    height: true,
                },
            );
        }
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
    pub cross_size: CrossSize,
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
    let mut sizes = SmallVec::<[(f32, f32); 8]>::with_capacity(inputs.children.len());
    for (index, &key) in inputs.children.iter().enumerate() {
        // The solver settles the children in the flow and no others.
        let solved =
            inputs.is_real_flex && !inputs.absolute_mask.get(index).copied().unwrap_or(false);
        sizes.push(if solved {
            try_flex_child(arena, key, constraints)
        } else {
            settle_child(arena, key, constraints, GivenAxes::default())
        });
    }
    let cut = if inputs.is_real_flex {
        fit_flex_line(&inputs, &mut sizes, arena)
    } else {
        SmallVec::new()
    };

    let flex_info = compute_flex_info(
        FlexSolverInputs {
            layout_kind: inputs.layout,
            children: inputs.children,
            absolute_mask: inputs.absolute_mask,
            sizes: &sizes,
            cut: &cut,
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
    if inputs.is_row && inputs.cross_size == CrossSize::Stretch {
        settle_stretched_heights(&inputs, &flex_info, arena);
    }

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
