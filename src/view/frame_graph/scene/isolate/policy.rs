//! What is drawn directly for now.
//!
//! Drawing directly is allowed wherever a section's content can take the
//! effect on itself. Not all of that gives the same pixels as a target of
//! its own, so only the cases that do are enabled here. Enabling one more is
//! a change to this file, together with its pixel differences.
//!
//! Before a transform with content of its own is drawn directly, the clips
//! below it have to move with it: they are resolved in the viewport.

use super::{LoneCommand, Run, Section, SectionEffect, SectionItem};
use crate::view::frame_graph::scene::resolve::transform::TransformClass;

/// An opacity on a single command at the bottom of the root target, when
/// nothing but the opacity applies to it.
pub(super) fn fades_directly<C>(
    section: &Section,
    run: &Run,
    lone: LoneCommand<'_, C>,
    fades_exactly: impl Fn(LoneCommand<'_, C>) -> bool,
) -> bool {
    let SectionEffect::Opacity(opacity) = section.effect else {
        return false;
    };
    opacity > 0.0
        && opacity < 1.0
        && section.parent.is_none()
        && section.boundary.is_none()
        && run.clip.is_none()
        && run.masks.is_empty()
        && lone.view.host_offset == [0.0; 2]
        && fades_exactly(lone)
}

/// A translation around exactly one other section, which can be placed that
/// much further instead. Returns that section.
///
/// `contents_are_clipped` says whether the owner of a section clips what is
/// inside it.
pub(super) fn moves_only(
    sections: &[Section],
    index: usize,
    contents_are_clipped: impl Fn(&Section) -> bool,
) -> Option<usize> {
    let section = &sections[index];
    let &[SectionItem::Section(inner)] = section.items.as_slice() else {
        return None;
    };
    // The clips on either side of the translation are in different places.
    let unclipped = section.boundary.is_none()
        && sections[inner].boundary.is_none()
        && sections[inner].masks.is_empty()
        && !contents_are_clipped(&sections[inner]);
    (is_translation(section) && unclipped && is_level(sections, section)).then_some(inner)
}

fn is_translation(section: &Section) -> bool {
    let SectionEffect::Transform { class, .. } = section.effect else {
        return false;
    };
    class == TransformClass::Translation
}

/// Whether the next transform outwards is a translation too, if there is one.
fn is_level(sections: &[Section], section: &Section) -> bool {
    let mut outer = std::iter::successors(section.parent, |&index| sections[index].parent);
    let transform = outer.find(|&index| {
        let effect = sections[index].effect;
        matches!(effect, SectionEffect::Transform { .. })
    });
    transform.is_none_or(|index| is_translation(&sections[index]))
}
