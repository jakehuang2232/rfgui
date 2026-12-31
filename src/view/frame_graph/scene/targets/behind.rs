//! How an element that has a target of its own sees what is behind it.
//!
//! Into its own target it could only draw what is in there, which is nothing
//! yet. So what it does to the picture behind it is drawn into the receiver
//! instead, right before the target composites, where that is going to be.
//! Its own target then does not depend on what is behind.

use glam::{DMat3, DVec2, DVec3};
use rustc_hash::FxHashMap;

use super::{Composite, DrawState, Entry, Target};
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::scene::{CommandId, Scene};
use crate::view::frame_graph::schedule::input::TargetId;
use crate::view::frame_graph::texture_resource::TextureHandle;
use crate::view::render_pass::render_target::GraphicsPassContext;
use crate::view::render_pass::text_pass::TextOriginTranslation;

/// Where a command shows what is behind the target it belongs to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BehindBrush {
    /// The receiver.
    pub target: TargetId,
    pub pass_context: GraphicsPassContext,
    /// From the command's coordinates into `to_pixels`'s.
    pub translation: TextOriginTranslation,
    /// Into physical pixels of the receiver.
    pub to_pixels: DMat3,
    /// Without an opacity there is none.
    pub fade: Option<Fade>,
}

/// What an opacity needs to come to the same as if the picture behind was
/// drawn into the target below everything else.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fade {
    /// Of the target that composites.
    pub texture: TextureHandle,
    /// From physical pixels of the receiver to texels.
    pub to_texels: DMat3,
    /// It composites with this.
    pub opacity: f32,
    /// Of all groups of the element.
    pub total: f32,
}

/// A command that shows what is behind a target, seen from that target.
#[derive(Clone, Copy)]
pub(super) struct Behind {
    pub command: CommandId,
    pub state: DrawState,
    /// From where `state` puts it into the target, in logical pixels.
    pub to_target: DMat3,
    /// Of the element's groups inside of the target.
    pub opacity: f32,
}

/// What `target` leaves to its receiver. `found` has the same of the targets
/// before it.
pub(super) fn behind<C>(
    scene: &Scene<C>,
    target: &Target,
    found: &FxHashMap<SectionKey, Vec<Behind>>,
) -> Vec<Behind> {
    let owner = target.key.group.owner();
    let mut all = Vec::new();
    for entry in target.entries.iter() {
        match entry {
            Entry::Draw(draw) => {
                let command = scene.command(draw.command);
                if command.is_some_and(|command| command.traits.backdrop_of == Some(owner)) {
                    all.push(Behind {
                        command: draw.command,
                        state: draw.state,
                        to_target: DMat3::IDENTITY,
                        opacity: 1.0,
                    });
                }
            }
            Entry::Composite(composite) if composite.target.group.owner() == owner => {
                let inner = found.get(&composite.target);
                if let Some((inner, mapping)) = inner.zip(mapping(composite)) {
                    all.extend(inner.iter().map(|behind| Behind {
                        to_target: mapping * behind.to_target,
                        opacity: composite.opacity * behind.opacity,
                        ..*behind
                    }));
                }
            }
            _ => {}
        }
    }
    all
}

/// From the target that composites into its receiver, both in logical pixels.
pub(super) fn mapping(composite: &Composite) -> Option<DMat3> {
    let [x, y, width, height] = composite.source.map(f64::from);
    let Some(quad) = composite.quad else {
        let [to_x, to_y, ..] = composite.destination.map(f64::from);
        return Some(DMat3::from_translation(DVec2::new(to_x - x, to_y - y)));
    };
    let into_unit = DMat3::from_scale(DVec2::new(1.0 / width, 1.0 / height))
        * DMat3::from_translation(DVec2::new(-x, -y));
    let mapping = from_unit_square(quad.map(|[x, y]| DVec2::new(x.into(), y.into())))? * into_unit;
    mapping.is_finite().then_some(mapping)
}

/// What takes the corners of the square between 0 and 1 to these.
fn from_unit_square([bottom_left, bottom_right, top_right, top_left]: [DVec2; 4]) -> Option<DMat3> {
    let across = top_right - bottom_right;
    let down = bottom_left - bottom_right;
    let skew = top_left - top_right + bottom_right - bottom_left;
    let area = across.perp_dot(down);
    if area == 0.0 {
        return None;
    }
    let g = skew.perp_dot(down) / area;
    let h = across.perp_dot(skew) / area;
    let column = |to: DVec2, w: f64| (to - top_left + w * to).extend(w);
    Some(DMat3::from_cols(
        column(top_right, g),
        column(bottom_left, h),
        DVec3::new(top_left.x, top_left.y, 1.0),
    ))
}

#[cfg(test)]
mod tests;
