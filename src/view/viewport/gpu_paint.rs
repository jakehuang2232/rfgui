use super::*;
use crate::view::frame_graph::PersistentTextureKey;
use crate::view::gpu_paint::{
    Content, GpuPaintObservation, GpuPaintPlan, GpuPaintProgram, GpuPaintSource, GpuPaintWork,
    passes::PassResourcesByType, render::SourceResources,
};
use std::sync::Arc;

/// A shadow template is valid once a submitted frame wrote it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ShadowTemplateResidency {
    valid: bool,
    written: bool,
}

pub(super) struct CachedSource {
    source: GpuPaintSource,
    /// Only of sources that are a single draw call.
    resources: Option<Arc<SourceResources>>,
    valid: bool,
    pending: bool,
    written: bool,
    work: Option<GpuPaintWork>,
}
/// What the surface cache did with one surface or GPU source this frame.
/// Recorded only while the debug overlay, the render-time trace or an F9
/// report needs it.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceDiagnostic {
    pub(crate) owner: crate::view::node_arena::NodeKey,
    pub(crate) kind: crate::view::debug::DebugSurfaceKind,
    pub(crate) action: crate::view::debug::DebugSurfaceAction,
    /// Of the texture that is kept, if one is.
    pub(crate) key: Option<crate::view::frame_graph::PersistentTextureKey>,
    pub(crate) desc: crate::view::frame_graph::texture_resource::TextureDesc,
    pub(crate) scale_factor: f32,
}

impl Viewport {
    pub(crate) fn surface_diagnostics_requested(&self) -> bool {
        self.debug_options.trace_render_time
            || self.debug_options.retained_auto_overlay
            || self.frame.retained_auto_report_pending
    }

    pub(crate) fn record_surface_diagnostics(&mut self, entries: Vec<SurfaceDiagnostic>) {
        self.frame.surface_diagnostics = entries;
    }

    // These are planner decisions. A parent Reuse or a clipped composite can
    // leave a candidate unexecuted; Reraster alone is not a GPU-write witness.
    pub(super) fn print_retained_raster_diagnostics(&self, frame: u64) {
        for entry in &self.frame.surface_diagnostics {
            println!(
                "retained-raster frame={frame} kind={:?} key={:?} extent={}x{} planned_action={:?} resident={}",
                entry.kind,
                entry.key,
                entry.desc.width(),
                entry.desc.height(),
                entry.action,
                entry.key.is_some_and(|key| {
                    self.has_compatible_persistent_render_target(key, &entry.desc)
                })
            );
        }
    }

    /// Whether `source`'s kept output is still valid and resident, so a
    /// retained source can be reused instead of produced.
    fn gpu_paint_source_reusable(&self, source: &GpuPaintSource) -> bool {
        // A stable key is insufficient: the physical backing must still exist.
        let resident = self.has_compatible_persistent_render_target(
            source.key(),
            &source.descriptor(self.max_texture_dimension_2d()),
        );
        self.frame
            .gpu_paint_sources
            .get(&source.id.get())
            .is_some_and(|entry| entry.valid && resident && entry.source == *source)
    }

    /// The sources whose kept output is what `plan` would draw again.
    pub(crate) fn reusable_gpu_paint_sources(&self, plan: &GpuPaintPlan) -> FxHashSet<u64> {
        let kept = plan.sources.iter().filter(|(id, source)| {
            !plan.transient.contains(id) && self.gpu_paint_source_reusable(source)
        });
        kept.map(|(&id, _)| id).collect()
    }

    /// Starts drawing `source`, whose content is a call of `program`, and
    /// returns its pipeline.
    pub(crate) fn prepare_gpu_paint_source(
        &mut self,
        source: &GpuPaintSource,
        program: &GpuPaintProgram,
    ) -> Arc<SourceResources> {
        let last = self.frame.gpu_paint_sources.get(&source.id.get());
        let resources = last
            .filter(|last| last.source.output_format == source.output_format)
            .filter(|last| match &last.source.content {
                Content::Draw(last) => *last.program == *program,
                Content::Passes(_) => false,
            })
            .and_then(|last| last.resources.clone())
            .unwrap_or_else(|| {
                let device = self.device().expect("active GPU frame");
                Arc::new(SourceResources::new(device, program, source.output_format))
            });
        self.begin_gpu_paint_source(source, Some(resources.clone()));
        resources
    }

    /// From here on the kept output is no longer that of an earlier frame.
    pub(crate) fn begin_gpu_paint_source(
        &mut self,
        source: &GpuPaintSource,
        resources: Option<Arc<SourceResources>>,
    ) {
        self.frame.gpu_paint_sources.insert(
            source.id.get(),
            CachedSource {
                source: source.clone(),
                resources,
                valid: false,
                pending: true,
                written: false,
                work: None,
            },
        );
    }

    /// The resources of all passes that `plan` may have to run.
    pub(crate) fn gpu_paint_pass_resources(
        &mut self,
        plan: &GpuPaintPlan,
        reusable: &FxHashSet<u64>,
    ) -> PassResourcesByType {
        let mut result = PassResourcesByType::default();
        for (id, source) in &plan.sources {
            let Content::Passes(passes) = &source.content else {
                continue;
            };
            let passes_type = passes.passes_type();
            if reusable.contains(id) || result.contains_key(&passes_type) {
                continue;
            }
            let kept = self.frame.gpu_paint_pass_resources.get(&passes_type);
            let resources = match (kept, self.device()) {
                (Some(kept), _) => Ok(kept.clone()),
                (None, Some(device)) => passes.create_resources(device),
                (None, None) => continue,
            };
            if let Ok(resources) = &resources {
                let kept = &mut self.frame.gpu_paint_pass_resources;
                kept.insert(passes_type, resources.clone());
            }
            result.insert(passes_type, resources);
        }
        result
    }
    /// A produced output becomes reusable only if it was `kept`; a frame-local
    /// output leaves the source to be produced again and frees its old backing.
    pub(crate) fn note_gpu_paint_source_written(&mut self, owner: u64, kept: bool) {
        if let Some(entry) = self.frame.gpu_paint_sources.get_mut(&owner) {
            entry.written = kept;
            entry.work = Some(GpuPaintWork::Rendered);
        }
    }
    pub(crate) fn note_gpu_paint_source_reused(&mut self, id: u64) {
        if let Some(entry) = self.frame.gpu_paint_sources.get_mut(&id) {
            entry.work = Some(GpuPaintWork::Reused);
        }
    }
    /// Source GPU work, distinct from native raster actions and pool allocations.
    pub fn gpu_paint_observations(&self) -> Vec<GpuPaintObservation> {
        let mut result: Vec<_> = self
            .frame
            .gpu_paint_sources
            .values()
            .map(|entry| GpuPaintObservation {
                id: entry.source.id,
                revision: entry.source.revision,
                extent: entry.source.extent,
                work: entry.work,
                valid_resident: entry.valid
                    && self.has_compatible_persistent_render_target(
                        entry.source.key(),
                        &entry.source.descriptor(self.max_texture_dimension_2d()),
                    ),
            })
            .collect();
        result.sort_by_key(|entry| entry.id.get());
        result
    }
    pub(crate) fn finish_gpu_paint_frame(&mut self, submitted: bool) {
        let mut release = Vec::new();
        for entry in self.frame.gpu_paint_sources.values_mut() {
            if entry.pending {
                entry.valid = submitted && entry.written;
                if !entry.valid {
                    release.push(entry.source.key());
                }
            }
            entry.pending = false;
            entry.written = false;
        }
        for key in release {
            self.release_persistent_render_target(key);
        }
    }
    /// Valid templates whose backing is still resident. Evicted or
    /// incompatible entries, and writes whose frame never reported submit
    /// or abort, are forgotten and must be produced again.
    pub(crate) fn resident_shadow_templates(
        &mut self,
    ) -> FxHashSet<crate::view::render_pass::shadow_module::ShadowTemplateKey> {
        let mut stale = Vec::new();
        let mut resident = FxHashSet::default();
        for (key, state) in &self.frame.shadow_templates {
            let persistent = crate::view::frame_graph::PersistentTextureKey::ShadowTemplate(*key);
            if state.valid
                && !state.written
                && self.has_compatible_persistent_render_target(persistent, &key.texture_desc())
            {
                resident.insert(*key);
            } else {
                stale.push(*key);
            }
        }
        for key in stale {
            self.frame.shadow_templates.remove(&key);
            self.release_persistent_render_target(
                crate::view::frame_graph::PersistentTextureKey::ShadowTemplate(key),
            );
        }
        resident
    }

    pub(crate) fn note_shadow_template_written(
        &mut self,
        key: crate::view::render_pass::shadow_module::ShadowTemplateKey,
    ) {
        self.frame.shadow_templates.entry(key).or_default().written = true;
    }

    /// Nothing drew what a kept texture was to hold after this frame.
    pub(crate) fn note_output_missing(&mut self, key: PersistentTextureKey) {
        match key {
            PersistentTextureKey::ShadowTemplate(key) => {
                // The first of its passes already noted it.
                if let Some(state) = self.frame.shadow_templates.get_mut(&key) {
                    state.written = false;
                }
            }
            _ => {
                let mut sources = self.frame.gpu_paint_sources.values_mut();
                if let Some(entry) = sources.find(|entry| entry.source.key() == key) {
                    entry.written = false;
                }
            }
        }
    }

    pub(crate) fn finish_shadow_template_frame(&mut self, submitted: bool) {
        let mut release = Vec::new();
        self.frame.shadow_templates.retain(|key, state| {
            if std::mem::take(&mut state.written) {
                state.valid = submitted;
            }
            if !state.valid {
                release.push(*key);
            }
            state.valid
        });
        for key in release {
            self.release_persistent_render_target(
                crate::view::frame_graph::PersistentTextureKey::ShadowTemplate(key),
            );
        }
    }

    pub(super) fn prune_gpu_paint_sources(&mut self) {
        if self.frame.gpu_paint_sources.is_empty() {
            return;
        }
        for entry in self.frame.gpu_paint_sources.values_mut() {
            entry.work = None;
        }
        let live: FxHashSet<u64> = self
            .scene
            .node_arena
            .iter()
            .filter_map(|(_, node)| node.element.prepared_gpu_paint_source().map(|s| s.id.get()))
            .collect();
        let mut release = Vec::new();
        self.frame.gpu_paint_sources.retain(|owner, entry| {
            if live.contains(owner) {
                true
            } else {
                release.push(entry.source.key());
                false
            }
        });
        for key in release {
            self.release_persistent_render_target(key);
        }
    }
}
