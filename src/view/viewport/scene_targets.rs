//! The textures of the scene's targets, kept between frames.

use rustc_hash::FxHashSet;

use super::Viewport;
use crate::view::frame_graph::PersistentTextureKey;
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::targets::Targets;
use crate::view::frame_graph::scene::targets::draw::target_texture;
use crate::view::frame_graph::scene::targets::raster::Raster;
use crate::view::frame_graph::scene::targets::retain::{Supply, TargetTexture, TargetUse};
use crate::view::gpu_paint::GpuPaintSource;
use crate::view::raster_cost::texture_desc_payload_bytes;

impl Viewport {
    /// What the frame does with each target. `claim` is asked whether the
    /// cache has room for that many bytes, and `input` which GPU source a
    /// command shows.
    pub(crate) fn plan_scene_targets<C>(
        &mut self,
        scene: &Scene<C>,
        targets: &Targets,
        format: wgpu::TextureFormat,
        mut claim: impl FnMut(u64) -> bool,
        input: impl Fn(&C) -> Option<GpuPaintSource>,
    ) -> Vec<TargetUse> {
        let desc = |raster: &Raster| target_texture(raster, format);
        let pool = &self.frame.offscreen_render_target_pool;
        let supply = Supply {
            input: &input,
            claim: &mut |raster| claim(texture_desc_payload_bytes(&desc(raster)).bytes),
            is_resident: &|texture, raster| {
                let desc = desc(raster);
                let samples = desc.sample_count().max(1);
                pool.has_compatible_persistent(texture.into(), &desc, samples)
            },
        };
        let (uses, released) = self.frame.scene_targets.plan(scene, targets, supply);
        self.release_scene_targets(released);
        // Also those only a kept target shows, which the graph never sees.
        for texture in self.frame.scene_targets.held() {
            let pool = &mut self.frame.offscreen_render_target_pool;
            pool.touch_persistent(texture.into());
        }
        uses
    }

    pub(crate) fn finish_scene_targets(&mut self, submitted: bool) {
        let released = self.frame.scene_targets.end(submitted);
        self.release_scene_targets(released);
    }

    /// The frame left something out of these textures.
    pub(crate) fn distrust_scene_targets(
        &mut self,
        keys: impl IntoIterator<Item = PersistentTextureKey>,
    ) {
        let textures: FxHashSet<_> = keys
            .into_iter()
            .filter_map(|key| match key {
                PersistentTextureKey::SceneTarget(id) => Some(TargetTexture(id)),
                _ => None,
            })
            .collect();
        self.frame.scene_targets.distrust(&textures);
    }

    fn release_scene_targets(&mut self, textures: Vec<TargetTexture>) {
        for texture in textures {
            self.release_persistent_render_target_pair(texture.into());
        }
    }
}
