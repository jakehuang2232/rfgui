// Boundaries are synchronous and exclusive. Leave the choice of clock
// (including platform-specific CPU clocks) and aggregation to the host.
macro_rules! phase {
    ($observer:expr, $name:literal) => {
        #[cfg(feature = "frame-profiling")]
        if let Some(observe) = $observer {
            observe($name);
        }
    };
}

mod surface_acquisition;
#[cfg(test)]
mod tests;

use super::*;

#[cfg(test)]
mod single_viewport_frame_test_support;
#[cfg(test)]
pub(crate) use single_viewport_frame_test_support::SingleViewportFrameObservation;

/// About a frame of a 120 Hz display.
const UNDRAWN_FRAME_INTERVAL: crate::time::Duration = crate::time::Duration::from_millis(8);

fn finish_frame_dirty_lifecycle(
    arena: &mut crate::view::node_arena::NodeArena,
    root_keys: &[crate::view::node_arena::NodeKey],
    succeeded: bool,
) {
    if !succeeded {
        return;
    }

    let consumed = crate::view::node_arena::NodeArena::render_consumption_mask();
    for &root_key in root_keys {
        crate::view::viewport::scene_helpers::clear_subtree_dirty_flags_with_arena_dirty(
            arena, root_key, consumed,
        );
    }
}

fn build_layout_pass_trace_children(
    traversal_profile: &super::frame::LayoutTraversalProfile,
    measure_ms: f64,
    measure_children: Vec<TraceRenderNode>,
    place_ms: f64,
    place_profile: &crate::view::base_component::LayoutPlaceProfile,
    invalidate_box_models_ms: f64,
) -> Vec<TraceRenderNode> {
    vec![
        TraceRenderNode::new(
            format!(
                "layout_work (dirty_reads={}, subtree_reuses={}, measure_calls={}, measure_reuses={}, place_calls={}, box_reads={}, box_reuses={})",
                traversal_profile.work.dirty_observations,
                traversal_profile.work.dirty_subtree_reuses,
                traversal_profile.work.measure_calls,
                traversal_profile.work.measure_reuses,
                traversal_profile.work.place_calls,
                traversal_profile.work.box_model_reads,
                traversal_profile.work.box_model_reused_snapshots
            ),
            0.0,
        ),
        TraceRenderNode::new(
            "sync_registered_elements".to_string(),
            traversal_profile.sync_registered_elements_ms,
        ),
        TraceRenderNode::new(
            format!(
                "dirty_refresh_before_measure (roots={})",
                traversal_profile.root_count
            ),
            traversal_profile.dirty_refresh_before_measure_ms,
        ),
        TraceRenderNode::with_children("measure", measure_ms, measure_children),
        TraceRenderNode::new(
            format!(
                "measure_clean_child_candidates (clean={}, dirty={})",
                traversal_profile.measure_candidate_clean_children,
                traversal_profile.measure_dirty_children
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "dirty_refresh_before_place (roots={})",
                traversal_profile.root_count
            ),
            traversal_profile.dirty_refresh_before_place_ms,
        ),
        TraceRenderNode::with_children(
            "place",
            place_ms,
            build_layout_place_trace_nodes(place_profile),
        ),
        TraceRenderNode::new(
            format!(
                "placement_clean_child_candidates (clean={}, dirty={})",
                traversal_profile.placement_candidate_clean_children,
                traversal_profile.placement_dirty_children
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "skipped_child_place_calls (count={})",
                traversal_profile.skipped_child_place_calls
            ),
            0.0,
        ),
        TraceRenderNode::new(
            format!(
                "invalidate_box_models (roots={})",
                traversal_profile.root_count
            ),
            invalidate_box_models_ms,
        ),
    ]
}

impl Viewport {
    /// Observe the start of each phase on the rendering thread. A phase lasts
    /// until the next boundary or the return to the host. Names are diagnostic.
    #[cfg(feature = "frame-profiling")]
    pub fn set_frame_phase_observer(&mut self, observer: Option<fn(&'static str)>) {
        self.frame.phase_observer = observer;
    }

    #[cfg(feature = "frame-profiling")]
    pub(crate) fn profile_frame_phase(&self, name: &'static str) {
        if let Some(observe) = self.frame.phase_observer {
            observe(name);
        }
    }

    /// Repaint the cached scene on the next render call without requesting an
    /// app rebuild or introducing a synthetic property change.
    #[cfg(feature = "frame-profiling")]
    pub fn invalidate_frame_for_profiling(&mut self) {
        self.frame.render_required = true;
    }

    /// Run a single layout pass: measure → place → invalidate_box_models.
    /// Returns profiling data for the pass.
    #[cfg(test)]
    pub(super) fn run_layout_pass(&mut self) -> LayoutPassResult {
        let _runtime = self.runtime.enter();
        self.run_layout_pass_with_registered_sync(true)
    }

    /// A transition-triggered second layout belongs to the same rendered
    /// frame. Resource-backed hosts were already frozen by the first pass, so
    /// repeating the arena sync here could mix two async resource generations
    /// (and even two child-slot topologies) in one frame.
    pub(super) fn run_relayout_pass(&mut self) -> LayoutPassResult {
        let result = self.run_layout_pass_with_registered_sync(false);
        self.restore_sampled_radii();
        result
    }

    fn run_layout_pass_with_registered_sync(
        &mut self,
        sync_registered_elements: bool,
    ) -> LayoutPassResult {
        let work_before = crate::ui::work_profile::snapshot();
        self.compositor.frame_box_models.take();
        crate::view::base_component::reset_text_measure_profile();
        crate::view::base_component::reset_layout_place_profile();
        crate::view::base_component::reset_layout_gate_candidate_profile();

        // Take the arena out of the scene so we can pass it by &mut into
        // layout without aliasing the viewport; restore at the end.
        let mut arena = std::mem::take(&mut self.scene.node_arena);
        arena.set_device_scale(self.scale_factor);
        let root_keys = self.scene.ui_root_keys.clone();
        let mut traversal_profile = super::frame::LayoutTraversalProfile {
            root_count: root_keys.len(),
            ..Default::default()
        };

        let measure_started_at = Instant::now();
        let constraints = crate::view::base_component::LayoutConstraints {
            max_width: self.logical_width,
            max_height: self.logical_height,
            viewport_width: self.logical_width,
            viewport_height: self.logical_height,
            percent_base_width: Some(self.logical_width),
            percent_base_height: Some(self.logical_height),
        };
        // Flush deferred arena mutations for explicitly registered hosts.
        // Must run before measure so layout sees their current arena state.
        if sync_registered_elements {
            let sync_registered_elements_started_at = Instant::now();
            arena.sync_registered_elements();
            traversal_profile.sync_registered_elements_ms =
                sync_registered_elements_started_at.elapsed().as_secs_f64() * 1000.0;
        }
        // Refresh the per-node subtree-dirty cache once at the top of the
        // measure pass so every Element::measure / place can read
        // subtree_dirty_flags via an O(1) cache lookup instead of walking
        // its entire subtree (an O(N²) trap pre-cache).
        let dirty_refresh_before_measure_started_at = Instant::now();
        let measure_dirty_roots = root_keys
            .iter()
            .map(|&root_key| {
                arena
                    .refresh_subtree_dirty_cache(root_key)
                    .intersects(crate::view::base_component::DirtyFlags::LAYOUT)
            })
            .collect::<Vec<_>>();
        traversal_profile.dirty_refresh_before_measure_ms = dirty_refresh_before_measure_started_at
            .elapsed()
            .as_secs_f64()
            * 1000.0;
        let measure_roots_started_at = Instant::now();
        arena.measure_run.begin();
        for &root_key in &root_keys {
            if arena.get(root_key).is_some_and(|node| {
                node.element
                    .as_any()
                    .downcast_ref::<crate::view::base_component::Element>()
                    .is_some_and(|element| element.measure_is_noop(constraints, &arena))
            }) {
                continue;
            }
            arena.with_element_taken(root_key, |root, arena| {
                root.measure(constraints, arena);
            });
        }
        arena.measure_run.end();
        for (&root_key, was_layout_dirty) in root_keys.iter().zip(measure_dirty_roots) {
            if was_layout_dirty {
                arena.clear_cached_arena_dirty_subtree(
                    root_key,
                    crate::view::base_component::DirtyFlags::LAYOUT,
                );
            }
        }
        traversal_profile.measure_roots_ms =
            measure_roots_started_at.elapsed().as_secs_f64() * 1000.0;
        let measure_ms = measure_started_at.elapsed().as_secs_f64() * 1000.0;
        let text_measure_profile = crate::view::base_component::take_text_measure_profile();

        let place_started_at = Instant::now();
        let placement = crate::view::base_component::LayoutPlacement {
            parent_x: 0.0,
            parent_y: 0.0,
            visual_offset_x: 0.0,
            visual_offset_y: 0.0,
            available_width: self.logical_width,
            available_height: self.logical_height,
            viewport_width: self.logical_width,
            viewport_height: self.logical_height,
            percent_base_width: Some(self.logical_width),
            percent_base_height: Some(self.logical_height),
        };
        // Measure mutated per-node dirty bits, so refresh the cache again
        // before place so `Element::place` can read it in O(1).
        let dirty_refresh_before_place_started_at = Instant::now();
        let place_dirty_roots = root_keys
            .iter()
            .map(|&root_key| {
                arena
                    .refresh_subtree_dirty_cache(root_key)
                    .intersects(crate::view::base_component::DirtyFlags::PLACE)
            })
            .collect::<Vec<_>>();
        traversal_profile.dirty_refresh_before_place_ms = dirty_refresh_before_place_started_at
            .elapsed()
            .as_secs_f64()
            * 1000.0;
        let place_roots_started_at = Instant::now();
        for &root_key in &root_keys {
            if arena.get(root_key).is_some_and(|node| {
                node.element
                    .as_any()
                    .downcast_ref::<crate::view::base_component::Element>()
                    .is_some_and(|element| element.place_is_noop(placement, &arena))
            }) {
                continue;
            }
            arena.with_element_taken_classified(root_key, |root, arena| {
                root.place(placement, arena);
                ((), crate::view::base_component::take_place_change(root))
            });
        }
        let geometry = crate::view::base_component::DirtyPassMask::BOX_MODEL
            .union(crate::view::base_component::DirtyPassMask::HIT_TEST);
        for (&root_key, was_place_dirty) in root_keys.iter().zip(place_dirty_roots) {
            if was_place_dirty {
                // A placed element clears its own box-model and hit-test
                // bits. The arena's copies go with the placement bit in this
                // walk, and the snapshots they stand for go here, so
                // `invalidate_frame_box_models` walks the tree again only
                // for bits an element still holds.
                if arena.subtree_dirty_intersects(root_key, geometry) {
                    self.compositor
                        .frame_box_model_cache
                        .get_mut()
                        .remove(&root_key);
                }
                arena.clear_cached_arena_dirty_subtree(
                    root_key,
                    crate::view::base_component::DirtyPassMask::PLACEMENT,
                );
            }
        }
        arena.finish_layout();
        traversal_profile.place_roots_ms = place_roots_started_at.elapsed().as_secs_f64() * 1000.0;
        let place_ms = place_started_at.elapsed().as_secs_f64() * 1000.0;
        let gate_profile = crate::view::base_component::take_layout_gate_candidate_profile();
        traversal_profile.measure_candidate_clean_children =
            gate_profile.measure_candidate_clean_children;
        traversal_profile.measure_dirty_children = gate_profile.measure_dirty_children;
        traversal_profile.placement_candidate_clean_children =
            gate_profile.placement_candidate_clean_children;
        traversal_profile.placement_dirty_children = gate_profile.placement_dirty_children;

        self.scene.node_arena = arena;
        let collect_started_at = Instant::now();
        self.invalidate_frame_box_models();
        let invalidate_box_models_ms = collect_started_at.elapsed().as_secs_f64() * 1000.0;
        traversal_profile.invalidate_box_models_ms = invalidate_box_models_ms;
        let place_profile = crate::view::base_component::take_layout_place_profile();
        traversal_profile.skipped_child_place_calls = place_profile.skipped_child_place_calls;

        traversal_profile.work = crate::ui::work_profile::snapshot().since(work_before);

        LayoutPassResult {
            measure_ms,
            place_ms,
            invalidate_box_models_ms,
            traversal_profile,
            text_measure_profile,
            place_profile,
        }
    }

    /// Outlines each surface's owner node, colored by what the surface cache
    /// did with it: green reuse, orange reraster, red transient. Labels stack
    /// when one node owns several surfaces.
    fn push_retained_auto_debug_overlay(&mut self) {
        use crate::view::debug::DebugSurfaceAction as Action;
        if !self.debug_options.retained_auto_overlay {
            return;
        }
        let scale = self.scale_factor.max(0.0001);
        let screen_w = self.gpu.surface_config.width.max(1) as f32;
        let screen_h = self.gpu.surface_config.height.max(1) as f32;
        let mut labels_per_owner = FxHashMap::default();
        let mut geometry = Vec::new();
        for entry in &self.frame.surface_diagnostics {
            let (shown, color) = match entry.action {
                Action::Reuse => (
                    self.debug_options.retained_auto_show_reuse,
                    [38.0 / 255.0, 242.0 / 255.0, 90.0 / 255.0, 242.0 / 255.0],
                ),
                Action::Reraster => (
                    self.debug_options.retained_auto_show_reraster,
                    [1.0, 115.0 / 255.0, 26.0 / 255.0, 242.0 / 255.0],
                ),
                Action::Transient => (
                    self.debug_options.retained_auto_show_transient,
                    [1.0, 59.0 / 255.0, 48.0 / 255.0, 242.0 / 255.0],
                ),
            };
            if !shown {
                continue;
            }
            let Some(surface) = self.retained_auto_debug_surface(entry) else {
                continue;
            };
            let Some(node) = self.scene.node_arena.get(entry.owner) else {
                continue;
            };
            let snapshot = self
                .scene
                .node_arena
                .box_model_in_viewport(entry.owner, node.element.box_model_snapshot());
            if !snapshot.should_render {
                continue;
            }
            let row = labels_per_owner.entry(entry.owner).or_insert(0_usize);
            geometry.push(build_debug_overlay_geometry(
                &snapshot,
                scale,
                screen_w,
                screen_h,
                color,
                Some((&surface.label(), *row)),
            ));
            *row += 1;
        }
        for (vertices, indices) in geometry {
            self.push_debug_overlay_geometry(&vertices, &indices);
        }
    }

    /// One recorded surface resolved against its owner node.
    fn retained_auto_debug_surface(
        &self,
        entry: &SurfaceDiagnostic,
    ) -> Option<crate::view::debug::DebugRetainedAutoSurfaceSnapshot> {
        let input = self.retained_auto_debug_surface_input(entry)?;
        Some(crate::view::debug::DebugRetainedAutoSurfaceSnapshot {
            owner: None,
            stable_id: input.stable_id,
            element_type: input.element_type,
            bounds: input.bounds,
            kind: input.kind,
            action: input.action,
            size: input.size,
            scale_factor: input.scale_factor,
        })
    }

    fn retained_auto_debug_surface_input(
        &self,
        entry: &SurfaceDiagnostic,
    ) -> Option<crate::view::debug::DebugRetainedAutoSurfaceCaptureInput> {
        let node = self.scene.node_arena.get(entry.owner)?;
        let bounds = self
            .scene
            .node_arena
            .box_model_in_viewport(entry.owner, node.element.box_model_snapshot());
        Some(crate::view::debug::DebugRetainedAutoSurfaceCaptureInput {
            owner: Some(entry.owner),
            stable_id: Some(node.element.stable_id()),
            element_type: node.element.element_type_name(),
            bounds: Some(crate::view::debug::DebugRect {
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
            }),
            kind: entry.kind,
            action: entry.action,
            size: (entry.desc.width(), entry.desc.height()),
            scale_factor: entry.scale_factor,
        })
    }

    fn build_retained_auto_debug_capture(
        &self,
        disposition: FrameDisposition,
        recorded: super::scene_frame::RecordedPaint,
    ) -> crate::view::debug::DebugRetainedAutoCaptureInput {
        use crate::view::debug::{DebugFrameDisposition, DebugSurfaceAction, DebugSurfaceKind};
        let surfaces = self
            .frame
            .surface_diagnostics
            .iter()
            .filter_map(|entry| self.retained_auto_debug_surface_input(entry))
            .collect::<Vec<_>>();
        let count =
            |keep: &dyn Fn(&crate::view::debug::DebugRetainedAutoSurfaceCaptureInput) -> bool| {
                surfaces.iter().filter(|surface| keep(surface)).count() as u64
            };
        let statistics = crate::view::debug::DebugRetainedAutoStatistics {
            paint_chunks: recorded.chunks as u64,
            paint_ops: recorded.ops as u64,
            surfaces: count(&|surface| surface.kind != DebugSurfaceKind::GpuSource),
            gpu_sources: count(&|surface| surface.kind == DebugSurfaceKind::GpuSource),
            reuses: count(&|surface| surface.action == DebugSurfaceAction::Reuse),
            rerasterizations: count(&|surface| surface.action == DebugSurfaceAction::Reraster),
            transients: count(&|surface| surface.action == DebugSurfaceAction::Transient),
            transform_nodes: self.compositor.property_trees.transforms.len() as u64,
            effect_nodes: self.compositor.property_trees.effects.len() as u64,
            scroll_nodes: self.compositor.property_trees.scrolls.len() as u64,
        };
        crate::view::debug::DebugRetainedAutoCaptureInput {
            frame: crate::view::debug::DebugRetainedAutoFrameSnapshot {
                frame_number: self.frame.frame_number,
                disposition: match disposition {
                    FrameDisposition::SubmitAndPresent => DebugFrameDisposition::Presented,
                    FrameDisposition::Unchanged => DebugFrameDisposition::Unchanged,
                    FrameDisposition::Abort => DebugFrameDisposition::Aborted,
                },
                statistics,
            },
            surfaces,
        }
    }

    /// Asks for a text report of the next frame's surfaces, printed once that
    /// frame finishes. Bound to F9 by the example runner.
    pub fn request_retained_auto_report(&mut self) {
        self.frame.retained_auto_report_pending = true;
        self.request_redraw();
    }

    /// Build the hierarchical trace tree from collected frame timings.
    fn build_frame_trace_tree(t: &FrameTimings, opts: &ViewportDebugOptions) -> TraceRenderNode {
        let any_detail =
            opts.trace_layout_detail || opts.trace_compile_detail || opts.trace_execute_detail;
        let layout_with_transition_ms = t.layout_total_ms;

        // --- begin_frame (expand when any detail flag is on) ---
        let begin_frame = if any_detail {
            TraceRenderNode::with_children(
                "begin_frame",
                t.begin_frame_ms,
                vec![TraceRenderNode::new(
                    "create_command_encoder",
                    t.begin_frame_create_encoder_ms,
                )],
            )
        } else {
            TraceRenderNode::new("begin_frame", t.begin_frame_ms)
        };

        // --- layout ---
        let layout = if opts.trace_layout_detail {
            let layout_measure_children =
                build_text_measure_trace_nodes(&t.layout_text_measure_profile);
            let layout_traversal_children = build_layout_pass_trace_children(
                &t.layout_traversal_profile,
                t.layout_measure_ms,
                layout_measure_children,
                t.layout_place_ms,
                &t.layout_place_profile,
                t.layout_invalidate_box_models_ms,
            );
            let relayout_traversal_children = build_layout_pass_trace_children(
                &t.relayout_traversal_profile,
                t.relayout_measure_ms,
                Vec::new(),
                t.relayout_place_ms,
                &t.relayout_place_profile,
                t.relayout_invalidate_box_models_ms,
            );
            TraceRenderNode::with_children(
                "layout",
                layout_with_transition_ms,
                vec![
                    TraceRenderNode::with_children(
                        "layout_traversal",
                        t.layout_ms,
                        layout_traversal_children,
                    ),
                    TraceRenderNode::new("post_layout_transition", t.post_layout_transition_ms),
                    TraceRenderNode::with_children(
                        "relayout_after_transition",
                        t.relayout_ms,
                        vec![TraceRenderNode::with_children(
                            "layout_traversal",
                            t.relayout_measure_ms
                                + t.relayout_place_ms
                                + t.relayout_invalidate_box_models_ms,
                            relayout_traversal_children,
                        )],
                    ),
                ],
            )
        } else {
            TraceRenderNode::new("layout", layout_with_transition_ms)
        };

        // --- compile ---
        let compile = if opts.trace_compile_detail {
            TraceRenderNode::with_children("compile", t.compile_ms, t.compile_children.clone())
        } else {
            TraceRenderNode::new("compile", t.compile_ms)
        };

        // --- execute ---
        let execute = if opts.trace_execute_detail {
            let mut execute_children = if t.execute_ordered_passes.is_empty() {
                vec![TraceRenderNode::new(
                    format!("passes ({})", t.execute_pass_count),
                    0.0,
                )]
            } else {
                build_execute_detail_trace_nodes(t.execute_ordered_passes.clone())
            };
            execute_children.push(TraceRenderNode::new(
                "acquire_surface_texture",
                t.surface_acquire_ms,
            ));
            execute_children.push(TraceRenderNode::new(
                "create_surface_view",
                t.surface_create_view_ms,
            ));
            if !t.execute_detail_ordered_passes.is_empty() {
                let detail_total_ms: f64 = t
                    .execute_detail_ordered_passes
                    .iter()
                    .map(|(_, ms, _)| *ms)
                    .sum();
                let detail_children =
                    build_execute_detail_trace_nodes(t.execute_detail_ordered_passes.clone());
                execute_children.push(TraceRenderNode::with_children(
                    "execute_detail",
                    detail_total_ms,
                    detail_children,
                ));
            }
            TraceRenderNode::with_children(
                format!("execute (passes={})", t.execute_pass_count),
                t.execute_ms,
                t.execute_profile_ms
                    .map(|ms| {
                        vec![TraceRenderNode::with_children(
                            "execute_graph",
                            ms,
                            execute_children,
                        )]
                    })
                    .unwrap_or_default(),
            )
        } else {
            TraceRenderNode::new(
                format!("execute (passes={})", t.execute_pass_count),
                t.execute_ms,
            )
        };

        // --- end_frame (expand when any detail flag is on) ---
        let end_frame = if any_detail {
            TraceRenderNode::with_children(
                "end_frame",
                t.end_frame_ms,
                vec![
                    TraceRenderNode::new("staging_finish", t.end_frame.staging_finish_ms),
                    TraceRenderNode::new("encoder_finish", t.end_frame.encoder_finish_ms),
                    TraceRenderNode::new("queue_submit", t.end_frame.submit_ms),
                    TraceRenderNode::new("resource_cleanup", t.end_frame.resource_cleanup_ms),
                    TraceRenderNode::new("present", t.end_frame.present_ms),
                    TraceRenderNode::new(
                        format!("gpu_wait (waited={})", t.end_frame.gpu_waited),
                        t.end_frame.gpu_wait_ms,
                    ),
                    TraceRenderNode::new("abort_cleanup", t.end_frame.abort_cleanup_ms),
                ],
            )
        } else {
            TraceRenderNode::new("end_frame", t.end_frame_ms)
        };

        // Each first-level phase spans consecutive wall-clock boundaries,
        // including caller bookkeeping and failed attempts. Nested profiles
        // retain their narrower diagnostic scopes. Front-end intervals are
        // outside the renderer-only total_ms; unwrap nests inside RSX build.
        TraceRenderNode::with_children(
            format!("render_frame #{}", t.frame_number),
            t.frontend.total_ms() + t.total_ms,
            vec![
                TraceRenderNode::new(
                    format!(
                        "state_frame targets={} actions={} changed={} memo_visits={} memo_invalidated={}",
                        t.frontend.work.state_targets,
                        t.frontend.work.state_actions,
                        t.frontend.work.changed_targets,
                        t.frontend.work.memo_invalidation_visits,
                        t.frontend.work.memo_invalidations
                    ),
                    t.frontend.state_flush_ms,
                ),
                TraceRenderNode::with_children(
                    "rsx_build",
                    t.frontend.rsx_build_ms,
                    vec![TraceRenderNode::new(
                        format!(
                            "unwrap nodes={} components={} memo_hits={}",
                            t.frontend.work.unwrap_nodes,
                            t.frontend.work.component_renders,
                            t.frontend.work.memo_hits
                        ),
                        t.frontend.work.unwrap_ms,
                    )],
                ),
                TraceRenderNode::with_children(
                    "scene_update",
                    t.frontend.scene_update_ms,
                    vec![
                        TraceRenderNode::new(
                            format!(
                                "reconcile calls={} nodes={} shared={} patches={}",
                                t.frontend.work.reconcile_calls,
                                t.frontend.work.reconciled_nodes,
                                t.frontend.work.shared_subtree_hits,
                                t.frontend.work.patches
                            ),
                            t.frontend.work.reconcile_ms,
                        ),
                        TraceRenderNode::new("placement", t.frontend.work.placement_ms),
                        TraceRenderNode::new(
                            format!("translate works={}", t.frontend.work.fiber_works),
                            t.frontend.work.translate_ms,
                        ),
                        TraceRenderNode::new(
                            format!(
                                "incremental_commit scroll_save={} scroll_restore={}",
                                t.frontend.work.scroll_save_nodes,
                                t.frontend.work.scroll_restore_nodes
                            ),
                            t.frontend.work.incremental_commit_ms,
                        ),
                        TraceRenderNode::new("cold_commit", t.frontend.work.cold_commit_ms),
                    ],
                ),
                begin_frame,
                layout,
                TraceRenderNode::new("prepare_paint", t.prepare_paint_ms),
                TraceRenderNode::new("sync_properties", t.sync_properties_ms),
                TraceRenderNode::with_children(
                    "build_graph",
                    t.build_graph_ms,
                    vec![TraceRenderNode::new("paint_select", t.paint_select_ms)],
                ),
                compile,
                execute,
                TraceRenderNode::new("finish_render", t.finish_render_ms),
                end_frame,
            ],
        )
    }

    fn render_render_tree(
        &mut self,
        dt: f32,
        now_seconds: f64,
        semantic_now: crate::time::Instant,
        frontend_changed: bool,
    ) -> bool {
        // Registered hosts may hold deferred arena edits. Observe them before
        // proving the tree clean, and do not sync them again during layout.
        phase!(self.frame.phase_observer, "admission");
        self.receive_gpu_errors();
        let (_reader, resource_dirty) = self.resource_redraw.begin_frame();
        self.scene.node_arena.sync_registered_elements();
        self.sync_interaction();
        let dirty = self.scene.ui_root_keys.iter().any(|&key| {
            !self
                .scene
                .node_arena
                .refresh_subtree_dirty_cache(key)
                .is_empty()
        });
        use crate::view::base_component::AnimationFrameRequest;
        // The preceding final-state request already owns this wake-up. New
        // state/scene/resource changes independently invalidate admission.
        // Resample only after this frame's final layout/resource preparation,
        // so scrollbar hold/fade and caret deadlines use the finished state.
        let animation_due = match self.scheduled_animation_request {
            AnimationFrameRequest::None => false,
            AnimationFrameRequest::NextFrame => true,
            AnimationFrameRequest::At(at) => at <= semantic_now,
        };
        if !frontend_changed
            && !resource_dirty
            && !dirty
            && !animation_due
            && !self.frame.render_required
            && !self.needs_reconfigure
            && self.frame.frame_state.is_none()
            && self.transitions.transition_claims.is_empty()
            && !crate::view::base_component::transition_requests_pending()
            && !crate::ui::has_queued_commands()
        {
            return false;
        }
        // Keep consumed frontend/resource invalidation alive across failed
        // acquisition or execution. Only submission discharges this obligation.
        self.frame.render_required = true;
        // Profiling is deliberately a separate clock read. It may only feed
        // elapsed-time diagnostics; retained frame semantics use the sample
        // captured once by `render_rsx`.
        let profile_start = Instant::now();
        let mut phase_clock = super::frame::FramePhaseClock::new(profile_start);
        self.frame.frame_number = self.frame.frame_number.saturating_add(1);
        let frame_number = self.frame.frame_number;
        phase!(self.frame.phase_observer, "begin");
        // Without anything to draw on, the frame ends after its layout.
        let begin_frame_profile = self.begin_frame();
        let draws = begin_frame_profile.is_some();
        #[cfg(test)]
        if self.frame.ends_after_commit {
            return false;
        }

        let mut timings = FrameTimings {
            begin_frame_ms: phase_clock.checkpoint_ms(),
            begin_frame_create_encoder_ms: begin_frame_profile
                .map_or(0., |profile| profile.create_encoder_ms),
            frontend: self.frame.frontend,
            frame_number,
            ..Default::default()
        };

        phase!(self.frame.phase_observer, "layout");
        // --- Layout ---
        crate::view::base_component::set_text_measure_profile_enabled(
            self.debug_options.trace_render_time,
        );
        let diagnostic_enabled = {
            #[cfg(feature = "renderer-test-support")]
            {
                self.frame.diagnostics_enabled
            }
            #[cfg(not(feature = "renderer-test-support"))]
            {
                false
            }
        };
        let _layout_profile = crate::view::base_component::enable_layout_profile_scoped(
            self.debug_options.trace_render_time || diagnostic_enabled,
        );
        let layout_started_at = Instant::now();
        let layout_result = self.run_layout_pass_with_registered_sync(false);
        timings.layout_measure_ms = layout_result.measure_ms;
        timings.layout_place_ms = layout_result.place_ms;
        timings.layout_invalidate_box_models_ms = layout_result.invalidate_box_models_ms;
        timings.layout_traversal_profile = layout_result.traversal_profile;
        timings.layout_text_measure_profile = layout_result.text_measure_profile;
        timings.layout_place_profile = layout_result.place_profile;
        timings.layout_ms = layout_started_at.elapsed().as_secs_f64() * 1000.0;

        // After layout is resolved for this frame, immediately run visual/style/scroll transitions
        // so their updated endpoints are visible in the same frame.
        let post_layout_transition_started_at = Instant::now();
        let post_layout_transition = self.run_post_layout_transitions(dt, now_seconds);
        timings.post_layout_transition_ms =
            post_layout_transition_started_at.elapsed().as_secs_f64() * 1000.0;

        // --- Relayout after transition (if needed) ---
        let relayout_started_at = Instant::now();
        if post_layout_transition.relayout_required {
            let relayout_result = self.run_relayout_pass();
            timings.relayout_measure_ms = relayout_result.measure_ms;
            timings.relayout_place_ms = relayout_result.place_ms;
            timings.relayout_invalidate_box_models_ms = relayout_result.invalidate_box_models_ms;
            timings.relayout_traversal_profile = relayout_result.traversal_profile;
            timings.relayout_place_profile = relayout_result.place_profile;
        }
        timings.relayout_ms = relayout_started_at.elapsed().as_secs_f64() * 1000.0;
        // Placement may have hidden a previously focused or captured subtree.
        self.focus.reveal_scrolled = false;
        self.sync_interaction();
        self.scene.node_arena.observe_new_scroll_watches();
        self.run_node_commands_after_layout();
        self.reveal_focus();
        self.reveal_caret();
        self.reveal_active_descendants();
        // A reveal after placement dirties the scroll owner's placement.
        // Finish it before sampling the scroll snapshot for this same frame.
        if self.focus.reveal_scrolled {
            let started = Instant::now();
            let result = self.run_relayout_pass();
            timings.relayout_measure_ms += result.measure_ms;
            timings.relayout_place_ms += result.place_ms;
            timings.relayout_invalidate_box_models_ms += result.invalidate_box_models_ms;
            timings.relayout_ms += started.elapsed().as_secs_f64() * 1000.0;
            self.sync_ime_geometry();
        }
        if self.scene.node_arena.has_unreported_scroll() {
            self.request_redraw();
        }

        timings.layout_total_ms = phase_clock.checkpoint_ms();
        // Layout-affecting transitions (scroll, layout) can move elements
        // under a stationary pointer. Hover is hit-tested again once this
        // frame is painted, so PointerEnter/PointerLeave fire without a real
        // PointerMove. This frame's style transitions have already run: a
        // hover style applied now would paint its end value for one frame
        // before its transition restarts from the old value.
        if post_layout_transition.relayout_required {
            self.frame.pointer_hover_resync_pending = true;
        }

        phase!(self.frame.phase_observer, "resources");
        // Scrollbar visibility depends on final scroll geometry. Resolve it
        // only after layout/relayout, using the viewport entry's sole
        // semantic time sample, before any property or paint observation.
        let post_layout_animation_changed = {
            let mut arena = std::mem::take(&mut self.scene.node_arena);
            let root_keys = self.scene.ui_root_keys.clone();
            // Layout cleared dirty bits, which drops the observations the
            // tick skips idle subtrees by. Observe again first: the walk
            // costs less than a tick of every node.
            for &root_key in &root_keys {
                arena.refresh_subtree_dirty_cache(root_key);
            }
            let changed = crate::view::base_component::tick_post_layout_animation_frames(
                &mut arena,
                &root_keys,
                semantic_now,
            );
            self.scene.node_arena = arena;
            changed
        };
        // Final layout is now stable. Freeze resource-backed paint payloads
        // exactly once for this frame before property-tree observation and
        // paint recording. This pass cannot mutate arena
        // topology; slot changes caused by async completion wait until the
        // next frame's pre-layout sync.
        self.scene.node_arena.prepare_registered_paint_resources(
            crate::view::base_component::PaintResourcePreparationContext {
                frame_number,
                device_scale: self.scale_factor,
                now: semantic_now,
            },
        );

        if !draws {
            self.finish_undrawn_frame();
            return post_layout_transition.redraw_changed;
        }

        #[cfg(test)]
        single_viewport_frame_test_support::run_after_resource_freeze(self);
        self.frame.surface_diagnostics.clear();
        self.prune_gpu_paint_sources();
        timings.prepare_paint_ms = phase_clock.checkpoint_ms();

        phase!(self.frame.phase_observer, "properties");
        // Freeze the final state after transition sampling and relayout.
        // Property changes survive layout dirty consumption and select CPU
        // planning work; complete recorded inputs still certify cache reuse.
        self.sync_compositor_property_trees();
        let render_changes = self.scene.node_arena.capture_render_changes();
        timings.sync_properties_ms = phase_clock.checkpoint_ms();

        phase!(self.frame.phase_observer, "graph");
        // --- Build frame graph ---
        crate::view::paint::work_profile::begin();
        self.clear_debug_overlay_geometry();
        let mut graph = FrameGraph::new();
        graph.set_max_texture_dimension_2d(self.max_texture_dimension_2d());
        graph.set_resident_shadow_templates(self.resident_shadow_templates());
        let root_keys_for_build = self.scene.ui_root_keys.clone();
        self.scene
            .node_arena
            .sync_popup_stack(&mut self.scene.popup_stack);
        let paint_select_started = self.debug_options.trace_render_time.then(Instant::now);
        let recorded = self.plan_scene(&root_keys_for_build);
        let clears_wide = crate::style::color::exceeds_srgb(self.clear_color.to_rgba_f32());
        self.choose_output(recorded.exceeds_srgb || clears_wide, semantic_now);
        graph.set_surface_desc(self.frame_surface_desc());
        phase!(self.frame.phase_observer, "graph");
        if let Some(started) = paint_select_started {
            timings.paint_select_ms = started.elapsed().as_secs_f64() * 1000.0;
        }
        // The root target holds premultiplied color, like everything drawn
        // into it.
        let [r, g, b, a] = self.clear_color.to_rgba_f32();
        let a = a.clamp(0.0, 1.0);
        let clear_rgba = [r * a, g * a, b * a, a];
        let root_target = self.draw_planned_scene(&mut graph, clear_rgba);
        self.push_retained_auto_debug_overlay();
        let has_overlay = self.debug_overlay_enabled();
        if let Some(root_target) = root_target {
            if has_overlay {
                graph.add_graphics_pass(
                    crate::view::render_pass::debug_overlay_pass::DebugOverlayPass::new(
                        crate::view::render_pass::draw_rect_pass::RenderTargetOut::with_handle(
                            root_target,
                        ),
                        false,
                    ),
                );
            }
            let present_pass =
                crate::view::render_pass::present_surface_pass::PresentSurfacePass::new(
                    crate::view::render_pass::present_surface_pass::PresentSurfaceParams {
                        conversion: self.gpu.surface_alpha.present_conversion(),
                        white: self.output_white(),
                        table: self.screen_table(),
                    },
                    crate::view::render_pass::present_surface_pass::PresentSurfaceInput {
                        source:
                            crate::view::render_pass::draw_rect_pass::RenderTargetIn::with_handle(
                                root_target,
                            ),
                    },
                    crate::view::render_pass::present_surface_pass::PresentSurfaceOutput::default(),
                );
            let present_handle = graph.add_graphics_pass(present_pass);
            graph
                .add_pass_sink(
                    present_handle,
                    crate::view::frame_graph::ExternalSinkKind::SurfacePresent,
                )
                .expect("surface present sink should register");
        }
        timings.build_graph_ms = phase_clock.checkpoint_ms();
        crate::view::paint::work_profile::finish(frame_number as u64, timings.build_graph_ms);

        phase!(self.frame.phase_observer, "compile");
        // --- Compile ---
        let mut compiled = root_target.and_then(|_| match graph.compile_scheduled(self) {
            Ok(scheduled) => {
                if self.debug_options.trace_render_time {
                    timings.compile_children = build_compile_trace_nodes(&scheduled.profile);
                }
                Some(scheduled)
            }
            Err(error) => {
                eprintln!("[warn] frame graph compile failed: {error:?}");
                None
            }
        });

        // Include cache transfer, diagnostic construction and errors, even
        // when compilation fails without returning an internal profile.
        timings.compile_ms = phase_clock.checkpoint_ms();

        phase!(self.frame.phase_observer, "execute");
        // --- Execute ---
        let mut disposition = match root_target {
            Some(_) => FrameDisposition::Abort,
            None => FrameDisposition::Unchanged,
        };
        if let Some(scheduled) = &mut compiled {
            match graph.execute_scheduled(self, scheduled) {
                Ok(()) => {
                    let profile = std::mem::take(&mut scheduled.profile.execute);
                    timings.execute_profile_ms = Some(profile.total_ms);
                    timings.execute_pass_count = profile.pass_count;
                    timings.execute_ordered_passes = profile.ordered_passes;
                    timings.execute_detail_ordered_passes = profile.detail_ordered;
                    disposition = FrameDisposition::SubmitAndPresent;
                }
                Err(crate::view::frame_graph::FrameGraphError::SurfaceUnavailable) => {}
                Err(error) => {
                    eprintln!("[warn] frame graph execution failed: {error:?}");
                }
            }
        }
        let succeeded = disposition != FrameDisposition::Abort;
        phase!(self.frame.phase_observer, "commit");
        // Failed execution still consumes this phase; a missing profile
        // must not turn the time spent into a zero-duration attempt.
        timings.execute_ms = phase_clock.checkpoint_ms();
        if let Some(frame) = &self.frame.frame_state {
            timings.surface_acquire_ms = frame.surface_acquire_ms;
            timings.surface_create_view_ms = frame.surface_create_view_ms;
        }
        let root_keys = self.scene.ui_root_keys.clone();
        finish_frame_dirty_lifecycle(&mut self.scene.node_arena, &root_keys, succeeded);
        if succeeded {
            self.scene.node_arena.commit_render_changes(render_changes);
        }
        if self.surface_diagnostics_requested() {
            self.frame.last_retained_auto_debug =
                Some(self.build_retained_auto_debug_capture(disposition, recorded));
        }
        if std::mem::take(&mut self.frame.retained_auto_report_pending) {
            let capture = self.capture_debug(crate::view::debug::DebugCaptureOptions {
                include_retained_auto: true,
                ..Default::default()
            });
            if let Some(report) = &capture.document().viewport.retained_auto {
                print!("{report}");
            }
        }

        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.frame.drawn_persistent_textures = compiled
                .as_ref()
                .map(|scheduled| graph.scheduled_persistent_textures(scheduled))
                .unwrap_or_default();
        }

        timings.finish_render_ms = phase_clock.checkpoint_ms();

        // --- Complete frame ---
        // Transaction rollback above must settle before the acquired frame is
        // either submitted or discarded. A terminal compile/execute failure
        // never submits a partially recorded encoder and never presents its
        // surface image.
        phase!(self.frame.phase_observer, "finish");
        let end_frame_profile = self.complete_frame(disposition);
        self.frame.drew_nothing = disposition == FrameDisposition::Unchanged;
        // The submission needed what it owns.
        drop(compiled);
        self.frame.drawn_lists.keep(graph.take_command_lists());
        self.gpu.output.has_shown |= disposition == FrameDisposition::SubmitAndPresent;
        self.frame.shown_background = match disposition {
            FrameDisposition::SubmitAndPresent => (!has_overlay).then_some(clear_rgba),
            FrameDisposition::Unchanged => self.frame.shown_background,
            FrameDisposition::Abort => None,
        };
        phase!(self.frame.phase_observer, "post_render");
        timings.end_frame_ms = phase_clock.checkpoint_ms();
        timings.end_frame = end_frame_profile;
        timings.total_ms = phase_clock.total_ms();
        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.frame.last_cpu_phases = [
                timings.total_ms,
                timings.begin_frame_ms,
                timings.layout_total_ms,
                timings.prepare_paint_ms,
                timings.sync_properties_ms,
                timings.build_graph_ms,
                timings.compile_ms,
                timings.execute_ms,
                timings.finish_render_ms,
                timings.end_frame_ms,
            ];
            self.frame.last_completion_phases = [
                timings.end_frame.staging_finish_ms,
                timings.end_frame.encoder_finish_ms,
                timings.end_frame.submit_ms,
                timings.end_frame.resource_cleanup_ms,
                timings.end_frame.present_ms,
                timings.end_frame.gpu_wait_ms,
            ];
        }

        #[cfg(test)]
        frame_timing_tests::assert_frame_accounting(&timings);

        #[cfg(feature = "renderer-test-support")]
        {
            self.frame.last_diagnostics = diagnostic_enabled.then(|| {
                downstream_test_support::RendererTestDiagnostics::capture(
                    &timings,
                    &self.compositor,
                    crate::view::base_component::take_layout_place_profile(),
                )
            });
        }

        // --- Trace output ---
        if self.debug_options.trace_render_time {
            println!("paint chunks={} ops={}", recorded.chunks, recorded.ops);
            if !self.frame.gpu_paint_sources.is_empty() {
                println!(
                    "gpu-paint frame={} sources={:?}",
                    frame_number,
                    self.gpu_paint_observations()
                );
            }
            self.print_retained_raster_diagnostics(frame_number);
            let trace_root = Self::build_frame_trace_tree(&timings, &self.debug_options);
            println!("{}", format_trace_render_tree(&trace_root));
        }
        crate::view::base_component::set_text_measure_profile_enabled(false);
        self.frame.frame_stats.record_frame(profile_start.elapsed());
        // This frame's text layout is done; the reused segmenter state must
        // not keep the last laid-out text alive until the next frame.
        crate::platform::word_segmenter::release_cached_text();
        // Animation dirtiness has already been painted in this frame. Only
        // retry it if submission failed; future samples use the deadline API.
        post_layout_transition.redraw_changed
            || (post_layout_animation_changed && !self.frame.frame_presented)
    }

    /// Reports a render pass the frame graph left out, once per message.
    pub(crate) fn report_skipped_render_pass(&mut self, message: String) {
        self.frame.left_out_count += 1;
        if !self.frame.skipped_render_passes.contains(&message) {
            eprintln!("[error] {message}");
            self.frame.skipped_render_passes.insert(message);
        }
    }

    /// Grows whenever something is left out, also when that was already
    /// reported.
    pub(crate) fn left_out_count(&self) -> u64 {
        self.frame.left_out_count
    }

    #[cfg(test)]
    pub(crate) fn skipped_render_passes_for_test(&self) -> usize {
        self.frame.skipped_render_passes.len()
    }

    /// Warns once about each node a frame leaves out, until it paints again.
    pub(super) fn report_left_out_paint(
        &mut self,
        left_out: &FxHashSet<crate::view::node_arena::NodeKey>,
    ) {
        for key in left_out {
            if !self.frame.left_out_paint.contains(key) {
                eprintln!(
                    "[warn] node {key:?} and its subtree are not painted: their paint inputs are incomplete"
                );
            }
        }
        self.frame.left_out_paint.clone_from(left_out);
    }

    pub(super) fn update_animation_frame_schedule(&mut self, now: Instant) {
        use crate::view::base_component::{AnimationFrameRequest, animation_frame_request};

        let request =
            animation_frame_request(&self.scene.node_arena, &self.scene.ui_root_keys, now)
                .merge(self.gesture_frame_request())
                .merge(self.autoscroll_frame_request())
                .merge(self.output_frame_request());
        self.scheduled_animation_request = request;
        // A new frame supersedes any outstanding animation wake-up.
        self.animation_redraw_pending.set(false);
        if let Some(timer) = &self.animation_timer {
            timer.cancel();
        }
        // The retry also carries any animation that is due before it.
        if let Some(delay) = self.abort_retry_delay() {
            self.schedule_animation_wake(now + delay);
            return;
        }
        match request {
            AnimationFrameRequest::None => {}
            AnimationFrameRequest::At(at) if at > now => self.schedule_animation_wake(at),
            AnimationFrameRequest::NextFrame | AnimationFrameRequest::At(_) => {
                self.request_next_frame(now);
            }
        }
    }

    /// Asks for the frame after this one. Drawing waits for the display, so
    /// after a frame that drew nothing the next one has to wait here. Else
    /// an animation nobody sees would run as fast as it can.
    fn request_next_frame(&mut self, now: Instant) {
        if self.frame.drew_nothing {
            self.redraw_requested = false;
            self.schedule_animation_wake(now + UNDRAWN_FRAME_INTERVAL);
        } else {
            self.request_redraw();
        }
    }

    fn schedule_animation_wake(&mut self, at: Instant) {
        let pending = self.animation_redraw_pending.clone();
        let timer = self.animation_timer.get_or_insert_with(|| {
            self.runtime.timer(move || {
                pending.set(true);
                crate::ui::request_timer_redraw();
            })
        });
        timer.schedule(at, None);
    }

    /// How long to wait before retrying a frame that could not be
    /// submitted. A surface can stay unavailable for as long as the screen
    /// is locked or the display sleeps, and every attempt redoes the frame's
    /// work, so the delay doubles from about one frame up to half a second.
    fn abort_retry_delay(&self) -> Option<crate::time::Duration> {
        if !self.frame.render_required || self.frame.consecutive_aborts == 0 {
            return None;
        }
        let doublings = (self.frame.consecutive_aborts - 1).min(5);
        Some(crate::time::Duration::from_millis(
            (16u64 << doublings).min(500),
        ))
    }

    /// Commits and renders a resolved tree. Trees holding user components
    /// must come from `viewport.with_ui_runtime(|| ui::render_root(build))`.
    pub fn render_rsx(&mut self, root: &RsxNode) -> Result<(), String> {
        // The sole semantic engine-time sample for this viewport frame. Every
        // retained animation tick and paint-resource freeze observes this
        // exact value; profiling clocks below remain observational only.
        self.render_rsx_at(root, self.runtime.now(), None)
    }

    pub(super) fn render_rsx_at(
        &mut self,
        root: &RsxNode,
        semantic_now: crate::time::Instant,
        app_profile: Option<(FrontendProfile, crate::ui::UiWorkProfile, Instant)>,
    ) -> Result<(), String> {
        let _runtime = self.runtime.enter();
        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.frame.last_cpu_phases = [0.; 10];
            self.frame.last_completion_phases = [0.; 6];
        }
        let _capture = crate::ui::work_profile::capture(
            self.debug_options.trace_render_time
                || cfg!(any(test, feature = "renderer-test-support")),
        );
        let before = app_profile
            .as_ref()
            .map_or_else(crate::ui::work_profile::snapshot, |(_, before, _)| *before);
        self.frame.frontend = FrontendProfile::default();
        let flush_start = Instant::now();
        if app_profile.is_none() {
            self.tick_gestures(semantic_now);
            self.dispatch_scroll_events();
            self.run_undo_requests();
        }
        let _state_frame = crate::ui::begin_state_frame();
        let (mut frontend, scene_start) = if let Some((frontend, _, start)) = app_profile {
            (frontend, start)
        } else {
            let scene_start = Instant::now();
            (
                FrontendProfile {
                    state_flush_ms: (scene_start - flush_start).as_secs_f64() * 1000.0,
                    ..Default::default()
                },
                scene_start,
            )
        };
        phase!(self.frame.phase_observer, "scene");
        let state_dirty = take_state_dirty();
        // Apply any viewport mutations that component event handlers
        // enqueued via `use_viewport()` during the previous tick. Must
        // run before dirty evaluation so toggles like trace_render_time
        // take effect on the upcoming frame.
        self.apply_pending_viewport_actions();
        // Reset the animation flag — transition plugins below will set
        // it back to true if any of them still want more frames.
        let was_animating = std::mem::replace(&mut self.is_animating, false);
        // Pointer equality certifies an unchanged tree. Otherwise reconcile
        // once, without an earlier structural equality walk. Placement and the
        // general translator consume the same root-relative patch schedule.
        let rooted_patches = self.scene.last_rsx_root.as_ref().map(|previous| {
            if RsxNode::ptr_eq(previous, root) {
                return Vec::new();
            }
            crate::ui::reconcile_multi(Some(&unpack_root_set(previous)), &unpack_root_set(root))
        });
        crate::ui::work_profile::count(|p| {
            p.patches += rooted_patches.as_ref().map_or(0, Vec::len)
        });
        let root_changed = rooted_patches
            .as_ref()
            .is_none_or(|patches| !patches.is_empty());
        if !root_changed {
            // A newly allocated but equal tree is now the accepted snapshot.
            // Subsequent redraws can use pointer equality instead of diffing
            // it again against the older allocation.
            self.scene.last_rsx_root = Some(root.clone());
        }
        let mut needs_rebuild = state_dirty.needs_rebuild() || root_changed;
        if root_changed
            && let Some(patches) = &rooted_patches
            && self.try_apply_placement_updates(root, patches)?
        {
            needs_rebuild = false;
        }
        let input_targets = self.input_target_ids();
        // Keep pre-commit scroll state until a possibly partial failed batch
        // has completed its cold recovery too.
        let mut incremental_scroll_offsets = FxHashMap::default();
        // Incremental Fiber-commit path.
        //
        // Only engaged when ALL of:
        //   - incremental commit is enabled (default true),
        //   - a previous `last_rsx_root` exists (not a cold start),
        //   - the full-rebuild path below would otherwise run,
        //   - we have at least one arena root,
        //   - every reconcile patch can be translated into FiberWork
        //     and applied safely.
        //
        // Any failure leaves `needs_rebuild` untouched and falls
        // through to the full-rebuild path.
        if needs_rebuild
            && self.scene.use_incremental_commit
            && self.scene.last_rsx_root.is_some()
            && !self.scene.ui_root_keys.is_empty()
        {
            let previous_root = self.scene.last_rsx_root.as_ref().unwrap();
            // 軌 1 #4 Fragment-at-root: unpack Fragment root into its
            // children so `reconcile_multi` sees the same arity that
            // the arena stores (Fragment root → N arena roots).
            let old_roots = unpack_root_set(previous_root);
            let new_roots = unpack_root_set(root);
            let translate_profile =
                crate::ui::work_profile::scope(crate::ui::work_profile::Phase::Translate);
            let descriptor_ctx = crate::view::fiber_work::DescriptorContext {
                new_rsx_root: root,
                // 軌 1 #6: pass the previous tree so the translator
                // can identity-validate parent_path walks for
                // InsertChild patches.
                old_rsx_root: Some(previous_root),
                origin: Default::default(),
                inherited_style: &self.style,
                viewport_width: self.logical_width,
                viewport_height: self.logical_height,
            };
            let translated = crate::view::fiber_work::translate_rooted_patches_all_or_nothing(
                rooted_patches.unwrap_or_default(),
                self.scene.node_arena.stable_id_index(),
                &self.scene.node_arena,
                &self.scene.ui_root_keys,
                &old_roots,
                &new_roots,
                Some(&descriptor_ctx),
            );
            drop(translate_profile);
            if let Some(works) = translated {
                crate::ui::work_profile::count(|p| p.fiber_works += works.len());
                let all_committable = works
                    .iter()
                    .all(|w| w.is_committable(&self.scene.node_arena));
                if all_committable {
                    let _commit_profile = crate::ui::work_profile::scope(
                        crate::ui::work_profile::Phase::IncrementalCommit,
                    );
                    incremental_scroll_offsets =
                        Self::save_replaced_scroll_states(&self.scene.node_arena, &works);
                    let apply_ctx = crate::view::fiber_work::ApplyContext {
                        viewport_style: &self.style,
                        viewport_width: self.logical_width,
                        viewport_height: self.logical_height,
                    };
                    let incremental_result = crate::view::fiber_work::apply_fiber_works(
                        &mut self.scene.node_arena,
                        apply_ctx,
                        works,
                    );
                    match incremental_result {
                        Ok(()) => {
                            // Keep the arena roots view in lockstep: ReplaceRoot
                            // mints a new root NodeKey, so always refresh from
                            // the arena after a committed batch.
                            let refreshed_roots = self.scene.node_arena.roots().to_vec();
                            self.scene.ui_root_keys = refreshed_roots;
                            Self::restore_replaced_scroll_states(
                                &self.scene.node_arena,
                                &incremental_scroll_offsets,
                            );
                            self.scene.last_rsx_root = Some(root.clone());
                            needs_rebuild = false;
                        }
                        Err(error) => {
                            // Earlier work in this non-transactional batch may
                            // already have rewritten the arena root set. The
                            // cold path below must remove the current roots as
                            // well as any still-live roots from the stale
                            // viewport mirror, or newly-created subtrees and
                            // their stable-id/sync registrations would leak.
                            self.scene
                                .refresh_roots_for_cold_rebuild_after_incremental_failure();
                            eprintln!(
                                "[render_rsx] incremental apply failed; cold rebuild: {error:?}"
                            );
                        }
                    }
                }
            }
        }
        if needs_rebuild {
            let _commit_profile =
                crate::ui::work_profile::scope(crate::ui::work_profile::Phase::ColdCommit);
            // Clear and save current scroll states
            self.scene.scroll_offsets.clear();
            Self::save_scroll_states(
                &self.scene.node_arena,
                &self.scene.ui_root_keys,
                &mut self.scene.scroll_offsets,
            );
            self.scene.scroll_offsets.extend(incremental_scroll_offsets);
            let layout_snapshots =
                crate::view::viewport::transitions_tick::collect_layout_transition_snapshots(
                    &self.scene.node_arena,
                    &self.scene.ui_root_keys,
                );
            let (converted_descriptors, conversion_errors) =
                crate::view::renderer_adapter::rsx_to_descriptors_with_context(
                    root,
                    &self.style,
                    self.logical_width,
                    self.logical_height,
                );
            if !conversion_errors.is_empty() {
                eprintln!(
                    "[render_rsx] skipped {} invalid node(s):\n{}",
                    conversion_errors.len(),
                    conversion_errors.join("\n")
                );
            }
            // An empty tree, such as one a render panic unmounted, still
            // replaces the previous one.
            if converted_descriptors.is_empty() && !conversion_errors.is_empty() {
                eprintln!("[render_rsx] no valid root nodes converted; keep previous render tree");
                self.scene.last_rsx_root = Some(root.clone());
                drop(_commit_profile);
                frontend.scene_update_ms = scene_start.elapsed().as_secs_f64() * 1000.0;
                frontend.work = crate::ui::work_profile::snapshot().since(before);
                self.frame.frontend = frontend;
                return Ok(());
            }
            // Approach-C: drop the previous arena subtree and commit the
            // freshly-built descriptor trees as new arena roots. `ui_roots`
            // (the legacy boxed mirror) stays empty — arena is the source
            // of truth; render and layout below walk the arena via root keys
            // instead.
            let old_keys = std::mem::take(&mut self.scene.ui_root_keys);
            self.scene.node_arena.remove_subtrees(&old_keys);
            let mut new_root_keys = Vec::with_capacity(converted_descriptors.len());
            for desc in converted_descriptors {
                let key = crate::view::renderer_adapter::commit_descriptor_tree(
                    &mut self.scene.node_arena,
                    None,
                    desc,
                );
                new_root_keys.push(key);
            }
            self.scene.ui_root_keys = new_root_keys.clone();
            self.scene.node_arena.set_roots(new_root_keys);
            self.scene.last_rsx_root = Some(root.clone());

            // Restore scroll states into new elements
            Self::restore_scroll_states(
                &self.scene.node_arena,
                &self.scene.ui_root_keys,
                &self.scene.scroll_offsets,
            );
            {
                let mut arena = std::mem::take(&mut self.scene.node_arena);
                let root_keys = self.scene.ui_root_keys.clone();
                crate::view::viewport::transitions_tick::seed_layout_transition_snapshots(
                    &mut arena,
                    &root_keys,
                    &layout_snapshots,
                );
                self.scene.node_arena = arena;
            }
            // Drop tracks for channels the rebuilt tree no longer declares
            // before applying in-flight samples — otherwise a removed
            // transition would re-stamp the stale interpolated value over
            // the freshly synced target.
            let _ = self.cancel_disallowed_transition_tracks();
            let has_inflight_transition = self.sync_inflight_transition_state();
            if has_inflight_transition {
                self.request_redraw();
            }
        }
        self.sync_viewport_font_sizes();
        let menu = (self.scene.context_menu_open)
            .then(|| self.scene.ui_root_keys.last().copied())
            .flatten();
        self.scene.node_arena.set_context_menu(menu);
        let behind = usize::from(self.scene.context_menu_open);
        let mark = (self.scene.autoscroll_mark_shown)
            .then(|| self.scene.ui_root_keys.iter().rev().nth(behind).copied())
            .flatten();
        self.scene.node_arena.set_untouchable(mark);
        // Both commit paths are done; only now can a ref carried by two
        // elements be told apart from one moving between them.
        self.scene.node_arena.report_node_ref_conflicts();
        self.sweep_undo();
        self.fix_up_input_targets(input_targets);
        self.sync_focus_dispatch();
        let animation_changed = {
            let mut arena = std::mem::take(&mut self.scene.node_arena);
            let root_keys = self.scene.ui_root_keys.clone();
            let changed = crate::view::base_component::tick_animation_frames(
                &mut arena,
                &root_keys,
                semantic_now,
            );
            self.scene.node_arena = arena;
            changed
        };
        let canceled_tracks = self.cancel_disallowed_transition_tracks();
        // Reconciling runtime transition state is a whole-tree walk; when
        // no claims are active now AND none were active last frame there
        // is no per-node state left to clear, so the walk is a no-op.
        let claims_empty = self.transitions.transition_claims.is_empty();
        let reconcile_skippable = claims_empty && self.transitions.claims_were_empty;
        self.transitions.claims_were_empty = claims_empty;
        let reconciled_transition_state = if reconcile_skippable {
            false
        } else {
            let mut arena = std::mem::take(&mut self.scene.node_arena);
            let root_keys = self.scene.ui_root_keys.clone();
            let result =
                crate::view::viewport::transitions_tick::reconcile_transition_runtime_state(
                    &mut arena,
                    &root_keys,
                    &active_channels_by_node(&self.transitions.transition_claims),
                );
            self.scene.node_arena = arena;
            result
        };
        let (dt, now_seconds) = self.transition_timing(semantic_now);
        let transition_changed_before_render = canceled_tracks
            || reconciled_transition_state
            || self.run_pre_layout_transitions(dt, now_seconds);
        frontend.scene_update_ms = scene_start.elapsed().as_secs_f64() * 1000.0;
        frontend.work = crate::ui::work_profile::snapshot().since(before);
        self.frame.frontend = frontend;
        let hover_changed_before_render = self.sync_pointer_hover_visual(needs_rebuild);
        // An empty tree still renders, so the frame it replaced is cleared.
        let transition_changed_after_layout = self.render_render_tree(
            dt,
            now_seconds,
            semantic_now,
            state_dirty.has_any()
                || root_changed
                || animation_changed
                || transition_changed_before_render
                || was_animating
                || hover_changed_before_render,
        );
        let hover_resynced = std::mem::take(&mut self.frame.pointer_hover_resync_pending)
            && self.resync_pointer_hover();
        let hover_changed = self.frame.frame_presented && self.sync_pointer_hover_visual(false);
        let wants_next_frame = self.frame.render_required
            || hover_resynced
            || hover_changed
            || (animation_changed && !self.frame.frame_presented)
            || transition_changed_before_render
            || transition_changed_after_layout
            || self.redraw_requested;
        // Scroll can change without a layout pass, including on a host
        // without an attached surface. Observe the final coordinates here.
        self.sync_ime_geometry();
        self.update_animation_frame_schedule(semantic_now);
        // After an aborted frame the retry is scheduled already.
        if wants_next_frame && self.abort_retry_delay().is_none() {
            self.request_next_frame(semantic_now);
        }
        self.frame.frame_presented = false;
        Ok(())
    }

    fn sync_pointer_hover_visual(&mut self, rebuilt: bool) -> bool {
        let next_hover_target = self.pointer_position_viewport().and_then(|(x, y)| {
            Self::hit_test_pointer_target(
                &self.scene.node_arena,
                &self.scene.popup_stack,
                &self.scene.ui_root_keys,
                x,
                y,
            )
            .map(|(_, t)| t)
        });
        // Re-applying hover flags is a whole-tree walk; skip it when the
        // hover target is unchanged and the arena was not rebuilt this
        // frame (a rebuild drops the per-node hover flags).
        if next_hover_target == self.input_state.hovered_node_id && !rebuilt {
            false
        } else {
            let mut arena = std::mem::take(&mut self.scene.node_arena);
            let root_keys = self.scene.ui_root_keys.clone();
            let result = Self::sync_hover_visual_only(
                &mut arena,
                &root_keys,
                &mut self.input_state.hovered_node_id,
                next_hover_target,
                &mut self.input_state.hover_text_recascade,
            );
            self.scene.node_arena = arena;
            self.recascade_hover_text();
            result
        }
    }

    /// Build RSX (if dirty) and render a frame in one call.
    ///
    /// Requires a live `App` set via `set_app`. Checks global dirty
    /// state, runs `App::build` through [`crate::ui::render_root`] when a
    /// rebuild is needed, then delegates to `render_rsx` for the GPU work.
    pub fn render_frame(&mut self) -> super::RenderFrameResult {
        self.begin_host_call();
        self.update_platform_info();
        self.run_accessibility_requests();
        let result = self.render_app_frame();
        self.update_accessibility();
        self.flush_platform();
        result
    }

    fn render_app_frame(&mut self) -> super::RenderFrameResult {
        phase!(self.frame.phase_observer, "frontend");
        crate::ui::flush_host_updates();
        let _runtime = self.runtime.enter();
        let _capture = crate::ui::work_profile::capture(
            self.debug_options.trace_render_time
                || cfg!(any(test, feature = "renderer-test-support")),
        );
        let before = crate::ui::work_profile::snapshot();
        let flush_start = Instant::now();
        crate::ui::deliver_channel_values();
        self.tick_gestures(self.runtime.now());
        self.dispatch_scroll_events();
        self.run_undo_requests();
        // A slot that comes or goes with this frame is there or gone in the
        // tree this frame builds.
        if self.resource_redraw.dirty() {
            self.scene.node_arena.sync_registered_elements();
        }
        let _state_frame = crate::ui::begin_state_frame();
        let build_start = Instant::now();
        let mut frontend = FrontendProfile {
            state_flush_ms: (build_start - flush_start).as_secs_f64() * 1000.0,
            ..Default::default()
        };
        self.frame.frontend = FrontendProfile::default();
        if self.app.is_none() {
            return super::RenderFrameResult::Ok;
        }

        if peek_state_dirty().needs_rebuild() || crate::ui::app_redraw_pending() {
            self.needs_rebuild = true;
        }

        let mut scene_start = build_start;
        if self.needs_rebuild || self.cached_rsx.is_none() {
            phase!(self.frame.phase_observer, "build");
            let mut menu = None;
            let rsx = self.with_app(|app, ctx| {
                crate::ui::render_root(|| {
                    menu = app.menu_bar(ctx);
                    let mark = crate::ui::rsx! { <crate::view::autoscroll_mark::AutoscrollSlot/> };
                    let slot = crate::ui::rsx! { <crate::view::menu::ContextMenuSlot/> };
                    RsxNode::fragment(vec![app.build(ctx), mark, slot])
                })
            });
            self.cached_rsx = Some(join_roots(rsx));
            self.set_menu_bar(menu.unwrap_or_default());
            self.needs_rebuild = false;
            scene_start = Instant::now();
            frontend.rsx_build_ms = (scene_start - build_start).as_secs_f64() * 1000.0;
        }
        // The rest waits, or animations would run before anyone sees them.
        if self.has_early_graphics() {
            return super::RenderFrameResult::Ok;
        }

        if let Some(rsx) = self.cached_rsx.clone() {
            let mut slots = (unpack_root_set(&rsx).into_iter().rev())
                .map(|slot| matches!(slot, RsxNode::Element(_)));
            self.scene.context_menu_open = slots.next().unwrap_or(false);
            self.scene.autoscroll_mark_shown = slots.next().unwrap_or(false);
            let _ = self.render_rsx_at(
                &rsx,
                self.runtime.now(),
                Some((frontend, before, scene_start)),
            );
        }

        // Only inspect roots for layout readiness. Diagnostic box models are
        // collected on demand; an intentionally zero-sized root is valid.
        let has_layout_root = self.scene.ui_root_keys.iter().any(|&key| {
            self.scene.node_arena.get(key).is_some_and(|node| {
                let (width, height) = node.element.measured_size();
                width.is_finite() && height.is_finite() && width >= 0. && height >= 0.
            })
        });
        // A tree that renders nothing, such as one a render panic unmounted,
        // has no layout to wait for.
        let renders_something = (self.cached_rsx.as_ref())
            .is_some_and(|rsx| crate::view::fiber_work::arena_root_count(rsx) > 0);
        if renders_something && !has_layout_root {
            super::RenderFrameResult::NeedsRetry
        } else {
            super::RenderFrameResult::Ok
        }
    }

    /// Front-end CPU observations from the latest render attempt. Detailed
    /// work counts require tracing or `ui::profile_ui_work`; failed attempts
    /// without a completed scene update report a cleared sample.
    pub fn frontend_profile(&self) -> FrontendProfile {
        self.frame.frontend
    }

    /// Drain the runtime queue populated by `ui::use_viewport()` and
    /// apply each action to this viewport. Called at the top of
    /// `render_rsx` so event handlers from the prior frame land
    /// before dirty flags are read.
    fn apply_pending_viewport_actions(&mut self) {
        let actions = crate::ui::drain_viewport_actions();
        if actions.is_empty() {
            return;
        }
        let mut options = self.debug_options;
        for action in actions {
            match action {
                crate::ui::ViewportAction::SetDebugTraceFps(on) => {
                    options.trace_fps = on;
                }
                crate::ui::ViewportAction::SetDebugTraceRenderTime(on) => {
                    options.trace_render_time = on;
                }
                crate::ui::ViewportAction::SetDebugTraceLayoutDetail(on) => {
                    options.trace_layout_detail = on;
                }
                crate::ui::ViewportAction::SetDebugTraceCompileDetail(on) => {
                    options.trace_compile_detail = on;
                }
                crate::ui::ViewportAction::SetDebugTraceExecuteDetail(on) => {
                    options.trace_execute_detail = on;
                }
                crate::ui::ViewportAction::SetDebugGeometryOverlay(on) => {
                    options.geometry_overlay = on;
                }
                crate::ui::ViewportAction::SetDebugRetainedAutoOverlay(on) => {
                    options.retained_auto_overlay = on;
                }
                crate::ui::ViewportAction::SetDebugRetainedAutoShowReuse(on) => {
                    options.retained_auto_show_reuse = on;
                }
                crate::ui::ViewportAction::SetDebugRetainedAutoShowReraster(on) => {
                    options.retained_auto_show_reraster = on;
                }
                crate::ui::ViewportAction::SetDebugRetainedAutoShowTransient(on) => {
                    options.retained_auto_show_transient = on;
                }
                crate::ui::ViewportAction::SetClearColor(color) => {
                    self.set_clear_color(Box::new(color));
                }
                crate::ui::ViewportAction::SetColorConfig(config) => {
                    self.set_color_config(config);
                }
                crate::ui::ViewportAction::SetCursor(cursor) => {
                    self.set_cursor(cursor);
                }
                crate::ui::ViewportAction::RequestRedraw => {
                    self.frame.render_required = true;
                    self.frame.draw_required = true;
                    self.request_redraw();
                }
            }
        }
        if options != self.debug_options {
            self.set_debug_options(options);
        }
    }

    fn begin_frame(&mut self) -> Option<BeginFrameProfile> {
        // If a frame is already in progress (e.g. recursive render call),
        // return a zero-cost profile so the caller proceeds with the
        // existing encoder rather than skipping the frame entirely.
        if self.frame.frame_state.is_some() {
            return Some(BeginFrameProfile {
                create_encoder_ms: 0.0,
            });
        }
        #[cfg(feature = "renderer-test-support")]
        if self.frame.offscreen_redraw_target.is_some() {
            return self.prepare_offscreen_redraw_for_test();
        }
        let has_target = self.gpu.surface.is_some() || self.frame.draws_picture;
        if !has_target || !self.apply_pending_reconfigure() {
            return None;
        }
        self.frame.offscreen_render_target_pool.begin_frame();
        self.reclaim_idle_frame_gpu_pools();
        self.reset_rect_instance_frame();
        self.reset_composite_layer_geometry_frame();
        self.reset_text_globals_frame();
        self.reset_texture_composite_draw_frame();
        crate::view::render_pass::draw_rect_pass::begin_draw_rect_resources_frame();
        crate::view::render_pass::composite_layer_pass::begin_composite_layer_resources_frame(
            self.render_resource_scope_id(),
        );
        crate::view::render_pass::texture_composite_pass::begin_texture_composite_resources_frame(
            self.render_resource_scope_id(),
        );
        crate::view::render_pass::shadow_module::begin_shadow_resources_frame();
        crate::view::render_pass::text_pass::begin_text_resources_frame_for_scope(
            self.render_resource_scope_id(),
        );

        let device = self.gpu.device.as_ref()?;

        let create_encoder_started_at = Instant::now();
        let encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        let create_encoder_ms = create_encoder_started_at.elapsed().as_secs_f64() * 1000.0;

        self.frame.frame_state = Some(FrameState {
            render_texture: None,
            #[cfg(any(test, feature = "renderer-test-support"))]
            offscreen_texture: None,
            view: None,
            surface_acquire_ms: 0.,
            surface_create_view_ms: 0.,
            resolve_view: None,
            encoder,
            depth_view: self.gpu.depth_view.clone(),
        });
        Some(BeginFrameProfile { create_encoder_ms })
    }

    pub(crate) fn scheduled_cache(&mut self) -> &mut crate::view::frame_graph::ScheduledCache {
        &mut self.frame.scheduled_cache
    }

    /// The surface this frame presents to, with the depth/stencil attachment
    /// the frame records with when it covers the whole surface.
    pub(crate) fn frame_surface_desc(&self) -> Option<crate::view::frame_graph::SurfaceDesc> {
        let width = self.gpu.surface_config.width;
        let height = self.gpu.surface_config.height;
        let frame_depth_view = self
            .frame
            .frame_state
            .as_ref()
            .is_some_and(|frame| frame.depth_view.is_some());
        let depth_stencil_format = self
            .gpu
            .depth_texture
            .as_ref()
            .filter(|texture| {
                frame_depth_view
                    && texture.width() == width
                    && texture.height() == height
                    && texture.sample_count() == 1
            })
            .map(|texture| texture.format());
        Some(crate::view::frame_graph::SurfaceDesc {
            width,
            height,
            format: self.gpu.surface_target_format,
            sample_count: 1,
            depth_stencil_format,
        })
    }

    #[cfg(any(test, feature = "renderer-test-support"))]
    pub(super) fn prepare_offscreen_test_frame(
        &mut self,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Result<(), String> {
        if self.frame.frame_state.is_some() {
            return Err("an offscreen test frame is already active".to_string());
        }
        let width = width.max(1);
        let height = height.max(1);
        let device_changed = self.gpu.device.as_ref() != Some(&device);
        self.gpu.device = Some(device.clone());
        self.gpu.queue = Some(queue);
        self.gpu.surface = None;
        self.gpu.surface_config.width = width;
        self.gpu.surface_config.height = height;
        self.gpu.surface_config.format = format;
        self.gpu.surface_config.usage =
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        self.gpu.surface_config.view_formats.clear();
        if self.gpu.output.usual_format != format {
            self.gpu.output.reset(format, false);
        }
        self.gpu.surface_target_format = format;
        self.gpu.msaa_sample_count = 1;
        // A surface-sized depth/stencil attachment, as a window frame has.
        if device_changed
            || !self
                .gpu
                .depth_texture
                .as_ref()
                .is_some_and(|texture| texture.width() == width && texture.height() == height)
        {
            self.create_frame_attachments();
        }
        self.scale_factor = 1.0;
        self.logical_width = width as f32;
        self.logical_height = height as f32;

        self.frame.offscreen_render_target_pool.begin_frame();
        self.reset_rect_instance_frame();
        self.reset_composite_layer_geometry_frame();
        self.reset_text_globals_frame();
        self.reset_texture_composite_draw_frame();
        crate::view::render_pass::draw_rect_pass::begin_draw_rect_resources_frame();
        crate::view::render_pass::composite_layer_pass::begin_composite_layer_resources_frame(
            self.render_resource_scope_id(),
        );
        crate::view::render_pass::texture_composite_pass::begin_texture_composite_resources_frame(
            self.render_resource_scope_id(),
        );
        crate::view::render_pass::shadow_module::begin_shadow_resources_frame();
        crate::view::render_pass::text_pass::begin_text_resources_frame_for_scope(
            self.render_resource_scope_id(),
        );

        let encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        self.frame.frame_state = Some(FrameState {
            render_texture: None,
            offscreen_texture: None,
            view: None,
            surface_acquire_ms: 0.,
            surface_create_view_ms: 0.,
            resolve_view: None,
            encoder,
            depth_view: self.gpu.depth_view.clone(),
        });
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn encode_offscreen_test_readback(
        &mut self,
        buffer: &wgpu::Buffer,
        padded_bytes_per_row: u32,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let frame = self
            .frame
            .frame_state
            .as_mut()
            .ok_or_else(|| "no active offscreen test frame".to_string())?;
        let texture = frame
            .offscreen_texture
            .as_ref()
            .ok_or_else(|| "active test frame has no offscreen texture".to_string())?;
        frame.encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn end_offscreen_test_frame(&mut self) -> Result<(), String> {
        if self.frame.frame_state.is_none() {
            return Err("no active offscreen test frame".to_string());
        }
        let _ = self.submit_and_present_frame();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn abort_offscreen_test_frame(&mut self) {
        let _ = self.abort_frame();
    }

    fn complete_frame(&mut self, disposition: FrameDisposition) -> EndFrameProfile {
        match disposition {
            FrameDisposition::SubmitAndPresent => self.submit_and_present_frame(),
            FrameDisposition::Unchanged => self.skip_frame(),
            FrameDisposition::Abort => self.abort_frame(),
        }
    }

    /// Ends a frame that has nothing to draw on. Events find the new layout.
    /// What changed stays marked for the next frame that draws.
    fn finish_undrawn_frame(&mut self) {
        let scene = &mut self.scene;
        scene.node_arena.sync_popup_stack(&mut scene.popup_stack);
        self.frame.frame_presented = true;
        self.frame.render_required = false;
        self.frame.consecutive_aborts = 0;
        crate::view::base_component::set_text_measure_profile_enabled(false);
        crate::platform::word_segmenter::release_cached_text();
    }

    /// Ends a frame that would show what the surface shows already.
    fn skip_frame(&mut self) -> EndFrameProfile {
        if let Some(frame) = self.frame.frame_state.take() {
            frame.discard_unsubmitted();
        }
        self.frame.offscreen_render_target_pool.finish_frame();
        self.finish_scene_targets(true);
        self.frame.frame_presented = true;
        self.frame.render_required = false;
        self.frame.consecutive_aborts = 0;
        self.frame.missing_work_retries = 0;
        EndFrameProfile::default()
    }

    fn abort_frame(&mut self) -> EndFrameProfile {
        let started_at = Instant::now();
        self.frame.frame_presented = false;
        let Some(frame) = self.frame.frame_state.take() else {
            return EndFrameProfile::default();
        };

        frame.discard_unsubmitted();
        self.frame.misses_work = false;
        self.frame.consecutive_aborts = self.frame.consecutive_aborts.saturating_add(1);
        self.finish_gpu_paint_frame(false);
        self.finish_shadow_template_frame(false);
        self.finish_scene_targets(false);
        self.forget_rect_instances();
        self.frame.offscreen_render_target_pool.finish_frame();

        #[cfg(not(target_arch = "wasm32"))]
        {
            // StagingBelt has no abort/reset operation. `recall()` is only
            // valid after every encoder containing its copies was submitted,
            // so abandon the belt and lazily recreate it on the next upload.
            self.gpu.upload_staging_belt = None;
        }
        #[cfg(target_arch = "wasm32")]
        crate::view::render_pass::destroy_frame_transient_buffers();

        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.frame.completion_counts.aborts =
                self.frame.completion_counts.aborts.saturating_add(1);
        }

        EndFrameProfile {
            abort_cleanup_ms: started_at.elapsed().as_secs_f64() * 1000.0,
            ..Default::default()
        }
    }

    fn submit_and_present_frame(&mut self) -> EndFrameProfile {
        let mut clock = super::frame::FramePhaseClock::new(Instant::now());
        let frame = match self.frame.frame_state.take() {
            Some(frame) => frame,
            None => return EndFrameProfile::default(),
        };
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(staging_belt) = self.gpu.upload_staging_belt.as_mut() {
            phase!(self.frame.phase_observer, "staging_finish");
            staging_belt.finish();
            phase!(self.frame.phase_observer, "finish");
        }

        let mut profile = EndFrameProfile {
            staging_finish_ms: clock.checkpoint_ms(),
            ..Default::default()
        };
        phase!(self.frame.phase_observer, "encoder_finish");
        let command_buffer = frame.encoder.finish();
        phase!(self.frame.phase_observer, "finish");
        profile.encoder_finish_ms = clock.checkpoint_ms();
        let queue = self.gpu.queue.as_ref().unwrap();
        phase!(self.frame.phase_observer, "submit");
        let _submission_index = queue.submit(Some(command_buffer));
        phase!(self.frame.phase_observer, "cleanup");
        profile.submit_ms = clock.checkpoint_ms();
        #[cfg(any(test, feature = "renderer-test-support"))]
        {
            self.frame.completion_counts.submits =
                self.frame.completion_counts.submits.saturating_add(1);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(staging_belt) = self.gpu.upload_staging_belt.as_mut() {
            staging_belt.recall();
        }
        #[cfg(target_arch = "wasm32")]
        crate::view::render_pass::destroy_frame_transient_buffers();
        self.frame.offscreen_render_target_pool.finish_frame();
        profile.resource_cleanup_ms = clock.checkpoint_ms();

        if let Some(render_texture) = frame.render_texture {
            phase!(self.frame.phase_observer, "present");
            queue.present(render_texture);
            if let (Some(held), Some(device)) = (&mut self.gpu.held_surfaces, &self.gpu.device) {
                held.presented(|| {
                    let _ = device.poll(wgpu::PollType::wait_indefinitely());
                });
            }
            #[cfg(any(test, feature = "renderer-test-support"))]
            {
                self.frame.completion_counts.presents =
                    self.frame.completion_counts.presents.saturating_add(1);
            }
        }
        phase!(self.frame.phase_observer, "cleanup");
        profile.present_ms = clock.checkpoint_ms();
        self.finish_gpu_paint_frame(true);
        self.finish_shadow_template_frame(true);
        self.finish_scene_targets(true);
        self.retire_stale_frame_buffers();
        profile.resource_cleanup_ms += clock.checkpoint_ms();
        #[cfg(not(target_arch = "wasm32"))]
        {
            // Surface latency limits acquired swapchain images, but it does not
            // bound every resource referenced by submitted command buffers.
            // Keep a small native submission pipeline and wait only when the
            // oldest frame falls outside it, so per-frame buffers and bind
            // groups can be retired instead of accumulating indefinitely.
            const MAX_IN_FLIGHT_SUBMISSIONS: usize = 2;
            self.gpu.in_flight_submissions.extend(_submission_index);
            if self.gpu.in_flight_submissions.len() > MAX_IN_FLIGHT_SUBMISSIONS {
                let oldest = self
                    .gpu
                    .in_flight_submissions
                    .pop_front()
                    .expect("submission queue exceeded its non-zero limit");
                if let Some(device) = self.gpu.device.as_ref() {
                    phase!(self.frame.phase_observer, "poll");
                    let wait_started_at = Instant::now();
                    let _ = device.poll(wgpu::PollType::Wait {
                        submission_index: Some(oldest),
                        timeout: None,
                    });
                    phase!(self.frame.phase_observer, "cleanup");
                    profile.gpu_wait_ms = wait_started_at.elapsed().as_secs_f64() * 1000.0;
                    profile.gpu_waited = true;
                }
            }
        }
        self.frame.frame_presented = true;
        self.frame.render_required = false;
        self.frame.draw_required = false;
        self.frame.consecutive_aborts = 0;
        self.check_submitted_frame();
        profile
    }

    #[cfg(any(test, feature = "renderer-test-support"))]
    fn frame_completion_counts_for_test(&self) -> (u64, u64, u64) {
        let counts = self.frame.completion_counts;
        (counts.submits, counts.presents, counts.aborts)
    }
}

#[cfg(test)]
mod frame_recording_tests;
#[cfg(test)]
mod frame_timing_tests;
#[cfg(test)]
mod incremental_layout_tests;
#[cfg(test)]
mod paint_isolation_tests;

/// The roots of the app and the place of the context menu, side by side.
fn join_roots(root: RsxNode) -> RsxNode {
    let RsxNode::Fragment(fragment) = &root else {
        return root;
    };
    // A panic unmounts all of them.
    let [RsxNode::Fragment(app), slots @ ..] = &fragment.children[..] else {
        return root;
    };
    RsxNode::fragment(app.children.iter().chain(slots).cloned().collect())
}

/// Flatten a Fragment-at-root into its children so multi-root reconcile
/// sees the same arity as the arena (Fragment root → N arena roots).
/// Non-Fragment roots pass through as a single-element slice.
fn unpack_root_set(root: &crate::ui::RsxNode) -> Vec<&crate::ui::RsxNode> {
    match root {
        crate::ui::RsxNode::Fragment(frag) => frag.children.iter().collect(),
        other => vec![other],
    }
}

#[cfg(feature = "renderer-test-support")]
pub(super) mod downstream_test_support;
