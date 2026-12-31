//! Axis-layout solver: computes line breakdown for `Layout::Inline`,
//! `Layout::Flex`, `Layout::Flow`.
//!
//! Phase F2 of the layout functional refactor. Extracted from
//! `Element::compute_flex_info` (previously in
//! `view/base_component/element/impl_render.rs`). Pure free functions
//! over explicit inputs + `&mut NodeArena` (effect channel for child
//! `measure` recursion).

use crate::style::{Layout, SizeValue};
use crate::view::base_component::{FlexProps, GivenAxes, LayoutConstraints, resolve_px_with_base};
use crate::view::layout::measure::{flex_child_props, settle_child};
use crate::view::layout::types::{FlexLayoutInfo, FlexLineItem, LineSizes};
use crate::view::node_arena::{NodeArena, NodeKey};
use smallvec::{SmallVec, smallvec};

/// Inputs to `compute_flex_info`.
///
/// Caller pre-computes:
/// - `absolute_mask`: parallel to `children`, true for absolute-positioned
///   children (skipped during line layout).
/// - `sizes`: what each child measured to, parallel to `children`, or empty
///   to read it from the child.
/// - `cut`: the children whose size there is less than they measured to.
/// - `is_row` / `is_real_flex` / `wrap`: derived from `layout_kind`.
/// - `gap`: resolved px.
/// - `main_limit`: container's main-axis inner size; infinite when nothing
///   bounds it. There is no space to share out then beyond `main_min`, and
///   percentages have nothing to refer to.
/// - `main_min`: the least main-axis inner size, only used without a limit.
pub(crate) struct FlexSolverInputs<'a> {
    pub layout_kind: Layout,
    pub children: &'a [NodeKey],
    pub absolute_mask: &'a [bool],
    pub sizes: &'a [(f32, f32)],
    pub cut: &'a [usize],
    pub is_row: bool,
    pub is_real_flex: bool,
    pub wrap: bool,
    pub gap: f32,
    pub main_limit: f32,
    pub main_min: f32,
    pub child_available_width: f32,
    pub child_available_height: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub child_percent_base_width: Option<f32>,
    pub child_percent_base_height: Option<f32>,
}

/// Internal: per-item plan during flex grow/shrink distribution.
#[derive(Clone, Copy, Debug)]
struct FlexItemPlan {
    index: usize,
    flex_base_main: f32,
    /// What the item measured to on its own.
    natural_main: f32,
    is_auto_main: bool,
    hypothetical_main: f32,
    used_main: f32,
    min_main: f32,
    max_main: Option<f32>,
    grow: f32,
    shrink: f32,
    gives_way: bool,
    frozen: bool,
    cross: f32,
}

/// Compute the line breakdown for an axis-layout container.
///
/// Returns `FlexLayoutInfo` consumed by `place_flex_children`.
///
/// `arena: &mut NodeArena` is required because real flex (`is_real_flex
/// == true`) recursively calls `measure` on children with their resolved
/// main size.
pub(crate) fn compute_flex_info(
    inputs: FlexSolverInputs<'_>,
    arena: &mut NodeArena,
) -> FlexLayoutInfo {
    let _profile = crate::view::base_component::layout_profile_scope(
        crate::view::base_component::LayoutPlaceTiming::AxisSolve,
    );
    crate::view::base_component::with_layout_place_profile(|p| p.axis_solve_calls += 1);

    let FlexSolverInputs {
        layout_kind: _layout_kind,
        children,
        absolute_mask,
        sizes,
        cut,
        is_row,
        is_real_flex,
        wrap,
        gap,
        main_limit,
        main_min,
        child_available_width,
        child_available_height,
        viewport_width,
        viewport_height,
        child_percent_base_width,
        child_percent_base_height,
    } = inputs;

    if is_real_flex {
        let mut items = build_flex_item_plans(
            children,
            absolute_mask,
            sizes,
            is_row,
            main_limit,
            viewport_width,
            viewport_height,
            arena,
        );
        let gap_total = gap * (items.len().saturating_sub(1) as f32);
        let line_limit = if main_limit.is_finite() {
            main_limit
        } else {
            let natural = items.iter().map(|item| item.hypothetical_main).sum::<f32>();
            main_min.max(natural + gap_total)
        };
        distribute_flex_line(&mut items, gap, line_limit);
        let mut line_cross = 0.0_f32;
        let mut final_main_sum = 0.0_f32;

        let main_is_known = main_limit.is_finite()
            && if is_row {
                child_percent_base_width.is_some()
            } else {
                child_percent_base_height.is_some()
            };
        for item in &mut items {
            // Its content decides the size of an item only where the
            // container leaves it be. Any other is given, so that percentages
            // below refer to it. An auto width is known as it is.
            let is_resized =
                (item.used_main - item.natural_main).abs() > 0.01 || cut.contains(&item.index);
            let is_given = match (item.is_auto_main, is_row) {
                (true, true) => main_limit.is_finite() && child_percent_base_width.is_none(),
                (true, false) => main_is_known || (is_resized && main_limit.is_finite()),
                (false, _) => is_resized && main_limit.is_finite(),
            };
            let given = GivenAxes {
                width: is_given && is_row,
                height: is_given && !is_row,
            };
            let (measured_w, measured_h) = settle_child(
                arena,
                children[item.index],
                LayoutConstraints {
                    max_width: if is_row {
                        item.used_main
                    } else {
                        child_available_width
                    },
                    max_height: if is_row {
                        child_available_height
                    } else {
                        item.used_main
                    },
                    viewport_width,
                    viewport_height,
                    percent_base_width: child_percent_base_width,
                    percent_base_height: child_percent_base_height,
                },
                given,
            );
            item.cross = if is_row { measured_h } else { measured_w };
            final_main_sum += item.used_main;
            line_cross = line_cross.max(item.cross);
        }

        let total_main = if items.is_empty() {
            0.0
        } else {
            final_main_sum + gap_total
        };
        let line_items = items
            .iter()
            .map(|item| FlexLineItem {
                child_index: item.index,
                main: item.used_main,
                cross: item.cross,
            })
            .collect::<Vec<_>>();
        let line_present = total_main > 0.0 || line_cross > 0.0;
        return FlexLayoutInfo {
            lines: if line_items.is_empty() {
                Vec::new()
            } else {
                vec![line_items]
            },
            line_main_sum: if line_present {
                smallvec![total_main]
            } else {
                LineSizes::new()
            },
            line_cross_max: if line_present {
                smallvec![line_cross]
            } else {
                LineSizes::new()
            },
            total_main,
            total_cross: line_cross,
        };
    }

    let items = (children.iter().enumerate()).filter_map(|(child_index, child_key)| {
        if absolute_mask.get(child_index).copied().unwrap_or(false) {
            return None;
        }
        let child_node = arena.get(*child_key)?;
        let size = sizes.get(child_index).copied();
        let (w, h) = size.unwrap_or_else(|| child_node.element.measured_size());
        Some(FlexLineItem {
            child_index,
            main: if is_row { w.max(0.0) } else { h.max(0.0) },
            cross: if is_row { h.max(0.0) } else { w.max(0.0) },
        })
    });

    let mut lines: Vec<Vec<FlexLineItem>> = Vec::new();
    let mut line_main_sum = LineSizes::new();
    let mut line_cross_max = LineSizes::new();
    let mut current = Vec::new();
    let mut current_main = 0.0;
    let mut current_cross = 0.0;

    for item in items {
        let item_main = item.main;
        let item_cross = item.cross;
        let inserts_gap = current
            .last()
            .is_some_and(|prev: &FlexLineItem| prev.child_index != item.child_index);
        let next_main = if current.is_empty() {
            item_main
        } else if inserts_gap {
            current_main + gap + item_main
        } else {
            current_main + item_main
        };
        let must_wrap = !current.is_empty() && wrap && next_main > main_limit;
        if must_wrap {
            lines.push(current);
            line_main_sum.push(current_main);
            line_cross_max.push(current_cross);
            current = Vec::new();
            current_main = 0.0;
            current_cross = 0.0;
        }
        if current.is_empty() {
            current_main = item_main;
            current_cross = item_cross;
        } else if current
            .last()
            .is_some_and(|prev: &FlexLineItem| prev.child_index != item.child_index)
        {
            current_main += gap + item_main;
            current_cross = current_cross.max(item_cross);
        } else {
            current_main += item_main;
            current_cross = current_cross.max(item_cross);
        }
        current.push(item);
    }
    if !current.is_empty() {
        lines.push(current);
        line_main_sum.push(current_main);
        line_cross_max.push(current_cross);
    }

    let total_main = line_main_sum.iter().fold(0.0f32, |a, &b| a.max(b));
    let total_cross =
        line_cross_max.iter().sum::<f32>() + gap * (line_cross_max.len().saturating_sub(1) as f32);

    FlexLayoutInfo {
        lines,
        line_main_sum,
        line_cross_max,
        total_main,
        total_cross,
    }
}

/// Build the `FlexItemPlan` list for a real-flex container.
fn build_flex_item_plans(
    children: &[NodeKey],
    absolute_mask: &[bool],
    sizes: &[(f32, f32)],
    is_row: bool,
    main_limit: f32,
    viewport_width: f32,
    viewport_height: f32,
    arena: &NodeArena,
) -> SmallVec<[FlexItemPlan; 8]> {
    let mut items = SmallVec::new();
    for (idx, child_key) in children.iter().enumerate() {
        if absolute_mask.get(idx).copied().unwrap_or(false) {
            continue;
        }
        let Some(child_node) = arena.get(*child_key) else {
            continue;
        };
        let size = sizes.get(idx).copied();
        let (measured_w, measured_h) = size.unwrap_or_else(|| child_node.element.measured_size());
        let props = flex_child_props(child_node.element.as_ref(), (measured_w, measured_h));
        drop(child_node);
        let measured_main = if is_row { measured_w } else { measured_h };
        let (flex_base_main, min_main, max_main) = flex_item_main_sizes(
            &props,
            measured_main,
            is_row,
            main_limit,
            viewport_width,
            viewport_height,
        );
        let hypothetical_main = clamp_flex_main(flex_base_main, min_main, max_main);
        items.push(FlexItemPlan {
            index: idx,
            flex_base_main,
            natural_main: measured_main,
            is_auto_main: props.main_size(is_row) == SizeValue::Auto,
            hypothetical_main,
            used_main: hypothetical_main,
            min_main,
            max_main,
            grow: props.grow.max(0.0),
            shrink: props.shrink.max(0.0),
            gives_way: props.gives_way(is_row),
            frozen: false,
            cross: 0.0,
        });
    }
    items
}

/// An item's flex base size and its min / max main-axis constraints.
fn flex_item_main_sizes(
    props: &FlexProps,
    measured_main: f32,
    is_row: bool,
    main_limit: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (f32, f32, Option<f32>) {
    let flex_base_main = resolve_flex_base_main_size(
        props,
        measured_main,
        is_row,
        main_limit,
        viewport_width,
        viewport_height,
    );
    let base = main_limit.is_finite().then_some(main_limit);
    let mut min_main = if props.has_explicit_min_main(is_row) {
        resolve_flex_main_constraint(
            props.min_main(is_row),
            base,
            viewport_width,
            viewport_height,
        )
        .unwrap_or(0.0)
    } else {
        props.auto_min_main(is_row).unwrap_or(0.0)
    };
    // An item that starts small to take a share of the space gets none.
    if base.is_none() && props.grow > 0.0 {
        min_main = min_main.max(measured_main);
    }
    let max_main = resolve_flex_main_constraint(
        props.max_main(is_row),
        base,
        viewport_width,
        viewport_height,
    );
    (flex_base_main, min_main, max_main)
}

/// The main size an item enters grow / shrink distribution with, and the one
/// it can shrink to.
pub(crate) fn flex_main_range(
    props: &FlexProps,
    measured_main: f32,
    is_row: bool,
    main_limit: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (f32, f32) {
    let (base, min, max) = flex_item_main_sizes(
        props,
        measured_main,
        is_row,
        main_limit,
        viewport_width,
        viewport_height,
    );
    let start = clamp_flex_main(base, min, max);
    (start, start.min(min))
}

/// Distribute remaining free space along a real-flex line via grow/shrink.
fn distribute_flex_line(items: &mut [FlexItemPlan], gap: f32, main_limit: f32) {
    for item in items.iter_mut() {
        item.used_main = item.hypothetical_main;
        item.frozen = false;
    }

    let gap_total = gap * (items.len().saturating_sub(1) as f32);
    loop {
        let free_space =
            main_limit - gap_total - items.iter().map(|item| item.used_main).sum::<f32>();
        if free_space.abs() <= 0.01 {
            break;
        }

        if free_space > 0.0 {
            let total_grow = items
                .iter()
                .filter(|item| !item.frozen)
                .map(|item| item.grow)
                .sum::<f32>();
            if total_grow <= 0.0 {
                break;
            }

            let mut froze_any = false;
            for item in items.iter_mut().filter(|item| !item.frozen) {
                let candidate = item.used_main + free_space * (item.grow / total_grow);
                let clamped = clamp_flex_main(candidate, item.min_main, item.max_main);
                item.used_main = clamped;
                if (clamped - candidate).abs() > 0.01 {
                    item.frozen = true;
                    froze_any = true;
                }
            }
            if !froze_any {
                break;
            }
            continue;
        }

        let only_giving_way = items
            .iter()
            .any(|item| item.gives_way && !item.frozen && item.used_main > item.min_main);
        let shrinks = |item: &FlexItemPlan| !item.frozen && (item.gives_way || !only_giving_way);
        let total_shrink_weight = items
            .iter()
            .filter(|item| shrinks(item))
            .map(|item| item.shrink * item.flex_base_main)
            .sum::<f32>();
        if total_shrink_weight <= 0.0 {
            break;
        }

        let mut froze_any = false;
        for item in items.iter_mut().filter(|item| shrinks(item)) {
            let shrink_weight = item.shrink * item.flex_base_main;
            let candidate = item.used_main + free_space * (shrink_weight / total_shrink_weight);
            let clamped = clamp_flex_main(candidate, item.min_main, item.max_main);
            item.used_main = clamped;
            if (clamped - candidate).abs() > 0.01 {
                item.frozen = true;
                froze_any = true;
            }
        }
        if !froze_any {
            break;
        }
    }
}

fn resolve_flex_base_main_size(
    props: &FlexProps,
    measured_main: f32,
    is_row: bool,
    main_limit: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> f32 {
    let base = main_limit.is_finite().then_some(main_limit);
    match (props.basis, props.main_size(is_row)) {
        (SizeValue::Length(length), _) | (SizeValue::Auto, SizeValue::Length(length)) => {
            resolve_px_with_base(length, base, viewport_width, viewport_height)
                .unwrap_or(measured_main)
        }
        (SizeValue::Auto, SizeValue::Auto) => props.auto_base_main(is_row).unwrap_or_else(|| {
            // Without a limit an item is as large as its content.
            if base.is_none() { measured_main } else { 0.0 }
        }),
    }
    .max(0.0)
}

fn resolve_flex_main_constraint(
    value: SizeValue,
    base: Option<f32>,
    viewport_width: f32,
    viewport_height: f32,
) -> Option<f32> {
    let SizeValue::Length(length) = value else {
        return None;
    };
    resolve_px_with_base(length, base, viewport_width, viewport_height).map(|value| value.max(0.0))
}

fn clamp_flex_main(main: f32, min_main: f32, max_main: Option<f32>) -> f32 {
    let clamped = main.max(min_main);
    if let Some(max_main) = max_main {
        clamped.min(max_main.max(min_main))
    } else {
        clamped
    }
}

#[cfg(test)]
mod tests;
