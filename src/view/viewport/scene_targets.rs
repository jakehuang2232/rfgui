//! The textures of the scene's targets, kept between frames.

use rustc_hash::FxHashSet;

use super::Viewport;
use crate::view::frame_graph::PersistentTextureKey;
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::targets::draw::target_texture;
use crate::view::frame_graph::scene::targets::formats::TargetFormats;
use crate::view::frame_graph::scene::targets::retain::{Supply, TargetTexture, TargetUse};
use crate::view::frame_graph::scene::targets::{Target, Targets};
use crate::view::frame_graph::scene::view::View;
use crate::view::gpu_paint::GpuPaintSource;
use crate::view::raster_cost::texture_desc_payload_bytes;

impl Viewport {
    /// What the frame does with each target, or `None` if the root target
    /// shows it already, which takes that it `is_root_kept`. `claim` is asked
    /// whether the cache has room for that many bytes, and `input` which GPU
    /// source a command shows, if it is one that shows any.
    pub(crate) fn plan_scene_targets<C>(
        &mut self,
        scene: &Scene<C>,
        targets: &Targets,
        view: &View,
        (formats, is_root_kept): (&TargetFormats, bool),
        mut claim: impl FnMut(u64) -> bool,
        input: impl Fn(&C) -> Option<Option<GpuPaintSource>>,
    ) -> Option<Vec<TargetUse>> {
        let desc =
            |(index, target): (usize, &Target)| target_texture(&target.raster, formats.of(index));
        let pool = &self.frame.offscreen_render_target_pool;
        let supply = Supply {
            input: &input,
            claim: &mut |target| claim(texture_desc_payload_bytes(&desc(target)).bytes),
            is_resident: &|texture, target| {
                let desc = desc(target);
                let samples = desc.sample_count().max(1);
                pool.has_compatible_persistent(texture.into(), &desc, samples)
            },
            root_is_kept: is_root_kept,
        };
        let (uses, released) = self.frame.scene_targets.plan(scene, targets, view, supply);
        self.release_scene_targets(released);
        // Also those only a kept target shows, which the graph never sees.
        for texture in self.frame.scene_targets.held() {
            let pool = &mut self.frame.offscreen_render_target_pool;
            pool.touch_persistent(texture.into());
        }
        uses
    }

    pub(crate) fn finish_scene_targets(&mut self, submitted: bool) {
        self.frame.scene_targets.end(submitted);
    }

    /// Makes room for what the open frame needs.
    pub(super) fn release_unshown_scene_targets(&mut self) {
        let released = self.frame.scene_targets.release_unshown();
        self.release_scene_targets(released);
    }

    /// These textures do not hold what the frame was to draw into them.
    pub(crate) fn distrust_scene_targets(
        &mut self,
        keys: impl IntoIterator<Item = PersistentTextureKey>,
        is_complete: bool,
    ) {
        let textures: FxHashSet<_> = keys
            .into_iter()
            .filter_map(|key| match key {
                PersistentTextureKey::SceneTarget(id) => Some(TargetTexture(id)),
                _ => None,
            })
            .collect();
        self.frame.scene_targets.distrust(&textures, is_complete);
    }

    /// The same commands draw something else from now on.
    pub(super) fn forget_scene_targets(&mut self) {
        self.frame.scene_targets.forget();
    }

    fn release_scene_targets(&mut self, textures: Vec<TargetTexture>) {
        for texture in textures {
            self.release_persistent_render_target(texture.into());
        }
    }
}
