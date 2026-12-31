//! Which targets need a format with room for more colors than sRGB has.

use rustc_hash::FxHashMap;
use wgpu::TextureFormat;

use super::{Entry, Targets};
use crate::view::frame_graph::scene::Scene;
use crate::view::frame_graph::scene::isolate::SectionKey;

/// The targets that show colors sRGB does not have.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct WideTargets {
    pub root: bool,
    /// In the order of [`Targets::targets`]. Empty if none is wide.
    others: Vec<bool>,
}

impl WideTargets {
    pub(crate) fn of<C>(scene: &Scene<C>, targets: &Targets) -> Self {
        // Most scenes have no such command, and need not be walked to know.
        if !scene.exceeds_srgb() {
            return Self::default();
        }
        let mut found = Finder {
            scene,
            wide: FxHashMap::default(),
        };
        // Each comes before the one that shows it.
        let others = targets.targets.iter().map(|target| {
            let is_wide = found.has_wide(&target.entries);
            found.wide.insert(target.key, is_wide);
            is_wide
        });
        let others: Vec<_> = others.collect();
        Self {
            root: found.has_wide(&targets.root),
            others,
        }
    }
}

struct Finder<'a, C> {
    scene: &'a Scene<C>,
    wide: FxHashMap<SectionKey, bool>,
}

impl<C> Finder<'_, C> {
    fn has_wide(&self, entries: &[Entry]) -> bool {
        entries.iter().any(|entry| match entry {
            Entry::Draw(draw) => (self.scene.command(draw.command))
                .is_some_and(|command| command.traits.exceeds_srgb),
            Entry::Composite(composite) => {
                self.wide.get(&composite.target).copied().unwrap_or(false)
            }
            Entry::Layer(layer) => self.has_wide(&layer.entries),
            Entry::PushMask(_) | Entry::PopMask(_) => false,
        })
    }
}

/// The format of each target's texture.
#[derive(Clone, Debug)]
pub(crate) struct TargetFormats {
    pub root: TextureFormat,
    usual: TextureFormat,
    /// For the wide ones.
    extended: Option<TextureFormat>,
    wide: WideTargets,
}

impl TargetFormats {
    /// Without an `extended` format, every target has the `usual` one, and
    /// colors end at the edge of sRGB.
    pub(crate) fn new(
        root: TextureFormat,
        usual: TextureFormat,
        extended: Option<TextureFormat>,
        wide: WideTargets,
    ) -> Self {
        Self {
            root,
            usual,
            extended,
            wide,
        }
    }

    /// Of the target at `index` in [`Targets::targets`].
    pub(crate) fn of(&self, index: usize) -> TextureFormat {
        let is_wide = self.wide.others.get(index).copied().unwrap_or(false);
        (self.extended.filter(|_| is_wide)).unwrap_or(self.usual)
    }
}
