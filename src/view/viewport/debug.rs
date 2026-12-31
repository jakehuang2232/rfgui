use super::*;

fn highlight_ms(ms: f64) -> String {
    let color = if ms >= 16.7 {
        "\x1b[31m"
    } else if ms >= 8.3 {
        "\x1b[33m"
    } else {
        "\x1b[32m"
    };
    format!("{color}{ms:.3}ms\x1b[0m")
}

#[derive(Debug, Clone)]
pub(super) struct TraceRenderNode {
    name: String,
    elapsed_ms: f64,
    children: Vec<TraceRenderNode>,
}

impl TraceRenderNode {
    pub(super) fn new(name: impl Into<String>, elapsed_ms: f64) -> Self {
        Self {
            name: name.into(),
            elapsed_ms,
            children: Vec::new(),
        }
    }

    pub(super) fn with_children(
        name: impl Into<String>,
        elapsed_ms: f64,
        children: Vec<TraceRenderNode>,
    ) -> Self {
        Self {
            name: name.into(),
            elapsed_ms,
            children,
        }
    }
}

fn trace_render_percentage(parent_ms: f64, child_ms: f64) -> String {
    let pct = if parent_ms > f64::EPSILON {
        (child_ms / parent_ms) * 100.0
    } else {
        0.0
    };
    format!("{pct:.1}%")
}

const TRACE_RENDER_FIRST_LEVEL_ONLY_THRESHOLD_MS: f64 = 8.3;

fn trace_render_visible_depth(root: &TraceRenderNode) -> usize {
    if root.elapsed_ms < TRACE_RENDER_FIRST_LEVEL_ONLY_THRESHOLD_MS {
        1
    } else {
        usize::MAX
    }
}

pub(super) fn format_trace_render_tree(root: &TraceRenderNode) -> String {
    fn append_node(
        out: &mut String,
        node: &TraceRenderNode,
        parent_ms: Option<f64>,
        prefix: &str,
        is_last: bool,
        depth: usize,
        max_depth: usize,
    ) {
        if parent_ms.is_none() {
            out.push_str(&format!(
                "\x1b[1;36m{}\x1b[0m {} (100.0%)\n",
                node.name,
                highlight_ms(node.elapsed_ms)
            ));
        } else {
            let branch = if is_last { "└─ " } else { "├─ " };
            let parent_elapsed_ms = parent_ms.unwrap_or(node.elapsed_ms);
            out.push_str(&format!(
                "{prefix}{branch}{} {} ({})\n",
                node.name,
                highlight_ms(node.elapsed_ms),
                trace_render_percentage(parent_elapsed_ms, node.elapsed_ms)
            ));
        }

        let next_prefix = if parent_ms.is_none() {
            String::new()
        } else if is_last {
            format!("{prefix}   ")
        } else {
            format!("{prefix}│  ")
        };
        if depth >= max_depth {
            return;
        }
        let child_count = node.children.len();
        for (idx, child) in node.children.iter().enumerate() {
            append_node(
                out,
                child,
                Some(node.elapsed_ms),
                &next_prefix,
                idx + 1 == child_count,
                depth + 1,
                max_depth,
            );
        }
    }

    let mut output = String::new();
    append_node(
        &mut output,
        root,
        None,
        "",
        true,
        0,
        trace_render_visible_depth(root),
    );
    output.trim_end().to_string()
}

pub(super) fn build_execute_detail_trace_nodes(
    ordered_passes: Vec<(String, f64, usize)>,
) -> Vec<TraceRenderNode> {
    let mut out = Vec::new();
    let mut grouped_indices: FxHashMap<String, usize> = FxHashMap::default();

    for (name, elapsed_ms, count) in ordered_passes {
        if let Some((group, detail)) = name.split_once("::") {
            let index = if let Some(index) = grouped_indices.get(group).copied() {
                index
            } else {
                let index = out.len();
                out.push(TraceRenderNode::with_children(group, 0.0, Vec::new()));
                grouped_indices.insert(group.to_string(), index);
                index
            };
            out[index].elapsed_ms += elapsed_ms;
            out[index].children.push(TraceRenderNode::new(
                format!("{detail} (count={count})"),
                elapsed_ms,
            ));
        } else {
            out.push(TraceRenderNode::new(
                format!("{name} (count={count})"),
                elapsed_ms,
            ));
        }
    }

    out
}

pub(super) fn build_compile_trace_nodes(
    profile: &crate::view::frame_graph::ScheduledProfile,
) -> Vec<TraceRenderNode> {
    let prepared = profile
        .prepared
        .iter()
        .take(8)
        .map(|(name, ms, count)| TraceRenderNode::new(format!("{name} (passes={count})"), *ms))
        .collect();
    vec![
        TraceRenderNode::new("setup_passes", profile.setup_ms),
        TraceRenderNode::new("schedule", profile.schedule_ms),
        TraceRenderNode::with_children("prepare_upload", profile.prepare_ms, prepared),
    ]
}

pub(super) fn build_text_measure_trace_nodes(
    profile: &crate::view::base_component::TextMeasureProfile,
) -> Vec<TraceRenderNode> {
    let entries: &[(&str, usize, Option<usize>, f64)] = &[
        (
            "text.first_wrapped_fragment",
            profile.first_wrapped_fragment_calls,
            Some(profile.first_wrapped_fragment_cache_hits),
            profile.first_wrapped_fragment_ms,
        ),
        (
            "text.wrapped_suffix_fragments",
            profile.wrapped_suffix_fragments_calls,
            Some(profile.wrapped_suffix_fragments_cache_hits),
            profile.wrapped_suffix_fragments_ms,
        ),
        (
            "text.relayout_from_base",
            profile.relayout_from_base_calls,
            Some(profile.relayout_from_base_cache_hits),
            profile.relayout_from_base_ms,
        ),
        (
            "text.ensure_shaped_base_buffer",
            profile.ensure_shaped_base_buffer_calls,
            Some(profile.ensure_shaped_base_buffer_cache_hits),
            profile.ensure_shaped_base_buffer_ms,
        ),
        (
            "text.measure_text_layout",
            profile.measure_text_layout_calls,
            Some(profile.measure_text_layout_cache_hits),
            profile.measure_text_layout_ms,
        ),
        (
            "text.trimmed_suffix_shape_line",
            profile.trimmed_suffix_shape_line_calls,
            Some(profile.trimmed_suffix_shape_line_cache_hits),
            profile.trimmed_suffix_shape_line_ms,
        ),
    ];
    entries
        .iter()
        .filter(|(_, calls, _, _)| *calls > 0)
        .map(|(name, calls, hits, ms)| {
            let label = match hits {
                Some(h) => format!("{name} (calls={calls}, hits={h})"),
                None => format!("{name} (calls={calls})"),
            };
            TraceRenderNode::new(label, *ms)
        })
        .collect()
}

pub(super) fn build_layout_place_trace_nodes(
    profile: &crate::view::base_component::LayoutPlaceProfile,
) -> Vec<TraceRenderNode> {
    let place_layout_total_ms = profile.place_layout_inline_ms
        + profile.place_layout_flex_ms
        + profile.place_layout_flow_ms;
    let place_flex_children_total_ms = profile.place_flex_children_ms + place_layout_total_ms;
    let place_children_total_ms = profile.place_children_ms
        + place_flex_children_total_ms
        + profile.place_layout_custom_ms
        + profile.non_axis_child_place_ms
        + profile.absolute_child_place_ms
        + profile.inline_ifc_root_install_ms
        + profile.update_content_size_ms
        + profile.clamp_scroll_ms
        + profile.recompute_hit_test_ms;
    let place_flex_children = TraceRenderNode::with_children(
        "place_flex_children",
        place_flex_children_total_ms,
        vec![
            TraceRenderNode::new("place_layout_inline", profile.place_layout_inline_ms),
            TraceRenderNode::new("place_layout_flex", profile.place_layout_flex_ms),
            TraceRenderNode::new("place_layout_flow", profile.place_layout_flow_ms),
        ],
    );
    let place_children = TraceRenderNode::with_children(
        "place_children",
        place_children_total_ms,
        vec![
            place_flex_children,
            TraceRenderNode::new("place_layout_custom", profile.place_layout_custom_ms),
            TraceRenderNode::new(
                format!("child_place (calls={})", profile.child_place_calls),
                profile.non_axis_child_place_ms,
            ),
            TraceRenderNode::new(
                format!(
                    "skipped_child_place (calls={})",
                    profile.skipped_child_place_calls
                ),
                0.0,
            ),
            TraceRenderNode::new(
                format!(
                    "translated_subtree (roots={}, nodes={})",
                    profile.translated_subtree_roots, profile.translated_subtree_nodes
                ),
                0.0,
            ),
            TraceRenderNode::new(
                format!(
                    "placement_skip_failures (total={}, dirty_subtree={}, non_base_element={}, non_leaf={}, anchor_name={}, anchor_ref={}, absolute_descendant={}, runtime_state={}, placement_mismatch={}, placement_dirty_self={}, paint_cull_mismatch={})",
                    profile.placement_skip_failures.total(),
                    profile.placement_skip_failures.dirty_subtree,
                    profile.placement_skip_failures.non_base_element,
                    profile.placement_skip_failures.non_leaf,
                    profile.placement_skip_failures.anchor_name,
                    profile.placement_skip_failures.anchor_ref,
                    profile.placement_skip_failures.absolute_descendant,
                    profile.placement_skip_failures.runtime_state,
                    profile.placement_skip_failures.placement_mismatch,
                    profile.placement_skip_failures.placement_dirty_self,
                    profile.placement_skip_failures.paint_cull_mismatch
                ),
                0.0,
            ),
            TraceRenderNode::new(
                format!(
                    "absolute_child_place (calls={})",
                    profile.absolute_child_place_calls
                ),
                profile.absolute_child_place_ms,
            ),
            TraceRenderNode::new(
                format!(
                    "inline_ifc_root_install (calls={}, reuse={})",
                    profile.inline_ifc_root_install_calls,
                    profile.inline_ifc_root_install_reuse_calls
                ),
                profile.inline_ifc_root_install_ms,
            ),
            TraceRenderNode::new("update_content_size", profile.update_content_size_ms),
            TraceRenderNode::new("clamp_scroll", profile.clamp_scroll_ms),
            TraceRenderNode::new("recompute_hit_test", profile.recompute_hit_test_ms),
        ],
    );
    vec![
        TraceRenderNode::new(
            format!("place_self (nodes={})", profile.node_count),
            profile.place_self_ms,
        ),
        place_children,
        TraceRenderNode::new(
            format!(
                "ifc_measure (cheap={}, shortcircuit={}, full={})",
                profile.ifc_measure_cheap,
                profile.ifc_measure_shortcircuit,
                profile.ifc_measure_full,
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "measure_ran (self_dirty={}, child_dirty={}, proposal_changed={} [size={}, viewport={}, percent_base={}, first={}])",
                profile.measure_ran_self_dirty,
                profile.measure_ran_child_dirty,
                profile.measure_ran_proposal_changed,
                profile.proposal_changed_size,
                profile.proposal_changed_viewport,
                profile.proposal_changed_percent_base,
                profile.proposal_changed_first,
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "axis_placement_eligibility (candidates={}, clean_subtree={}, dirty_subtree={}, potential_replay={}, inline={}, flex={}, flow={})",
                profile.axis_placement_eligibility.candidate_child_places,
                profile
                    .axis_placement_eligibility
                    .clean_subtree_child_places,
                profile
                    .axis_placement_eligibility
                    .dirty_subtree_child_places,
                profile
                    .axis_placement_eligibility
                    .potential_replay_child_places,
                profile.axis_placement_eligibility.inline_child_places,
                profile.axis_placement_eligibility.flex_child_places,
                profile.axis_placement_eligibility.flow_child_places,
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "axis_placement_potential_replay_by_layout (inline={}, flex={}, flow={})",
                profile
                    .axis_placement_eligibility
                    .inline_potential_replay_child_places,
                profile
                    .axis_placement_eligibility
                    .flex_potential_replay_child_places,
                profile
                    .axis_placement_eligibility
                    .flow_potential_replay_child_places,
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "axis_placement_blockers (total={}, dirty_subtree={}, non_base_element={}, non_leaf={}, anchor_name={}, anchor_ref={}, absolute_descendant={}, runtime_state={}, placement_mismatch={}, placement_dirty_self={}, paint_cull_mismatch={})",
                profile.axis_placement_eligibility.blockers.total(),
                profile.axis_placement_eligibility.blockers.dirty_subtree,
                profile.axis_placement_eligibility.blockers.non_base_element,
                profile.axis_placement_eligibility.blockers.non_leaf,
                profile.axis_placement_eligibility.blockers.anchor_name,
                profile.axis_placement_eligibility.blockers.anchor_ref,
                profile
                    .axis_placement_eligibility
                    .blockers
                    .absolute_descendant,
                profile.axis_placement_eligibility.blockers.runtime_state,
                profile
                    .axis_placement_eligibility
                    .blockers
                    .placement_mismatch,
                profile
                    .axis_placement_eligibility
                    .blockers
                    .placement_dirty_self,
                profile
                    .axis_placement_eligibility
                    .blockers
                    .paint_cull_mismatch
            ),
            0.0,
        ),
    ]
}

#[cfg(test)]
pub(super) fn build_layout_traversal_trace_nodes(
    profile: &super::frame::LayoutTraversalProfile,
) -> Vec<TraceRenderNode> {
    vec![
        TraceRenderNode::new(
            "sync_registered_elements",
            profile.sync_registered_elements_ms,
        ),
        TraceRenderNode::new(
            format!(
                "dirty_refresh_before_measure (roots={})",
                profile.root_count
            ),
            profile.dirty_refresh_before_measure_ms,
        ),
        TraceRenderNode::new(
            format!("measure_roots (roots={})", profile.root_count),
            profile.measure_roots_ms,
        ),
        TraceRenderNode::new(
            format!(
                "measure_clean_child_candidates (clean={}, dirty={})",
                profile.measure_candidate_clean_children, profile.measure_dirty_children
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!("dirty_refresh_before_place (roots={})", profile.root_count),
            profile.dirty_refresh_before_place_ms,
        ),
        TraceRenderNode::new(
            format!("place_roots (roots={})", profile.root_count),
            profile.place_roots_ms,
        ),
        TraceRenderNode::new(
            format!(
                "placement_clean_child_candidates (clean={}, dirty={})",
                profile.placement_candidate_clean_children, profile.placement_dirty_children
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "skipped_child_place_calls (count={})",
                profile.skipped_child_place_calls
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!("invalidate_box_models (roots={})", profile.root_count),
            profile.invalidate_box_models_ms,
        ),
    ]
}

pub(super) fn style_field_requires_relayout(field: StyleField) -> bool {
    match field {
        StyleField::Opacity
        | StyleField::BorderRadius
        | StyleField::BackgroundColor
        | StyleField::Color
        | StyleField::BorderTopColor
        | StyleField::BorderRightColor
        | StyleField::BorderBottomColor
        | StyleField::BorderLeftColor
        | StyleField::BoxShadow
        | StyleField::Backdrop => false,
        // These setters mark placement dirty after the first layout pass.
        // Complete that placement (including hit testing and IFC witnesses)
        // before recording; updating the matrix alone leaves stale evidence.
        StyleField::Transform | StyleField::TransformOrigin => true,
        // Layout resolves these lengths into the box and its children.
        StyleField::PaddingTop
        | StyleField::PaddingRight
        | StyleField::PaddingBottom
        | StyleField::PaddingLeft
        | StyleField::BorderTopWidth
        | StyleField::BorderRightWidth
        | StyleField::BorderBottomWidth
        | StyleField::BorderLeftWidth
        | StyleField::Gap => true,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PostLayoutTransitionResult {
    pub redraw_changed: bool,
    pub relayout_required: bool,
}

fn append_overlay_line_quad(
    vertices: &mut Vec<super::super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
    indices: &mut Vec<u32>,
    p0: [f32; 2],
    p1: [f32; 2],
    thickness_px: f32,
    color: [f32; 4],
    screen_w: f32,
    screen_h: f32,
) {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.001 {
        return;
    }
    let nx = -dy / len;
    let ny = dx / len;
    let half = thickness_px * 0.5;
    let corners = [
        [p0[0] + nx * half, p0[1] + ny * half],
        [p1[0] + nx * half, p1[1] + ny * half],
        [p1[0] - nx * half, p1[1] - ny * half],
        [p0[0] - nx * half, p0[1] - ny * half],
    ];
    let base = vertices.len() as u32;
    for [x, y] in corners {
        let clip_x = (x / screen_w) * 2.0 - 1.0;
        let clip_y = 1.0 - (y / screen_h) * 2.0;
        vertices.push(
            super::super::render_pass::debug_overlay_pass::DebugOverlayVertex {
                position: [clip_x, clip_y],
                color,
            },
        );
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn append_overlay_rect_quad(
    vertices: &mut Vec<super::super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
    indices: &mut Vec<u32>,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    color: [f32; 4],
    screen_w: f32,
    screen_h: f32,
) {
    if right <= left || bottom <= top {
        return;
    }
    let base = vertices.len() as u32;
    for [x, y] in [[left, top], [right, top], [right, bottom], [left, bottom]] {
        let clip_x = (x / screen_w) * 2.0 - 1.0;
        let clip_y = 1.0 - (y / screen_h) * 2.0;
        vertices.push(
            super::super::render_pass::debug_overlay_pass::DebugOverlayVertex {
                position: [clip_x, clip_y],
                color,
            },
        );
    }
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Draws `label` in the overlay font on an `accent_color` tab above the box,
/// the `row`-th label upward. A tab that would leave the top of the screen
/// goes inside the box instead.
pub(super) fn append_overlay_label_geometry(
    vertices: &mut Vec<super::super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
    indices: &mut Vec<u32>,
    snapshot: &super::super::base_component::BoxModelSnapshot,
    label: &str,
    row: usize,
    accent_color: [f32; 4],
    scale_factor: f32,
    screen_w: f32,
    screen_h: f32,
) {
    use overlay_font::{GLYPH_COLUMNS, GLYPH_ROWS, glyph_rows, row_runs};
    if label.is_empty() {
        return;
    }

    let scale = scale_factor.max(0.0001);
    let pixel = 1.25 * scale;
    let advance = (GLYPH_COLUMNS + 1) as f32 * pixel;
    let padding_x = 3.0 * scale;
    let padding_y = 2.5 * scale;
    let glyph_count = label.chars().count() as f32;
    let label_width = glyph_count * advance - pixel + padding_x * 2.0;
    let label_height = GLYPH_ROWS as f32 * pixel + padding_y * 2.0;
    let left = (snapshot.x * scale).max(0.0);
    let above = snapshot.y * scale - label_height * (row + 1) as f32;
    let top = if above >= 0.0 {
        above
    } else {
        (snapshot.y * scale).max(0.0) + label_height * row as f32
    };
    let right = (left + label_width).min(screen_w);
    let bottom = (top + label_height).min(screen_h);

    append_overlay_rect_quad(
        vertices,
        indices,
        left,
        top,
        right,
        bottom,
        [accent_color[0], accent_color[1], accent_color[2], 0.7],
        screen_w,
        screen_h,
    );

    let text_top = top + padding_y;
    for (index, ch) in label.chars().enumerate() {
        let Some(rows) = glyph_rows(ch) else {
            continue;
        };
        let glyph_left = left + padding_x + index as f32 * advance;
        for (row_index, bits) in rows.into_iter().enumerate() {
            let row_top = text_top + row_index as f32 * pixel;
            for (column, length) in row_runs(bits) {
                let run_left = glyph_left + column as f32 * pixel;
                append_overlay_rect_quad(
                    vertices,
                    indices,
                    run_left,
                    row_top,
                    run_left + length as f32 * pixel,
                    row_top + pixel,
                    [0.0, 0.0, 0.0, 0.9],
                    screen_w,
                    screen_h,
                );
            }
        }
    }
}

pub(super) fn build_debug_overlay_geometry(
    snapshot: &super::super::base_component::BoxModelSnapshot,
    scale_factor: f32,
    screen_w: f32,
    screen_h: f32,
    color: [f32; 4],
    label: Option<(&str, usize)>,
) -> (
    Vec<super::super::render_pass::debug_overlay_pass::DebugOverlayVertex>,
    Vec<u32>,
) {
    let scale = scale_factor.max(0.0001);
    let left = snapshot.x * scale;
    let top = snapshot.y * scale;
    let right = (snapshot.x + snapshot.width.max(0.0)) * scale;
    let bottom = (snapshot.y + snapshot.height.max(0.0)) * scale;
    if right <= left || bottom <= top {
        return (Vec::new(), Vec::new());
    }

    let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (u, v) in [(0_usize, 1_usize), (1, 2), (2, 3), (3, 0)] {
        append_overlay_line_quad(
            &mut vertices,
            &mut indices,
            corners[u],
            corners[v],
            2.0 * scale,
            color,
            screen_w,
            screen_h,
        );
    }
    if let Some((label, row)) = label {
        append_overlay_label_geometry(
            &mut vertices,
            &mut indices,
            snapshot,
            label,
            row,
            color,
            scale,
            screen_w,
            screen_h,
        );
    }
    (vertices, indices)
}

mod overlay_font;
#[cfg(test)]
mod tests;
