use glam::{Mat4, Vec3};

use super::error::{ResolveError, Resolved};
use super::positions::Positions;
use super::properties::{self, PropertySource};
use crate::view::base_component::compose_transform_about_origin;
use crate::view::compositor::property_tree::TransformNodeId;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ResolvedTransform {
    /// The transform about its own origin, in viewport space.
    pub matrix: Mat4,
    pub class: TransformClass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransformClass {
    /// Moves the plane within itself and does nothing else.
    Translation,
    Affine,
    Projective,
}

impl TransformClass {
    /// Compares without a tolerance: a matrix that is almost a translation is
    /// not one. The sign of a zero does not count.
    pub(crate) fn of(matrix: Mat4) -> Self {
        let offset = Vec3::new(matrix.w_axis.x, matrix.w_axis.y, 0.0);
        if matrix == Mat4::from_translation(offset) {
            Self::Translation
        } else if matrix.row(3) == glam::Vec4::W {
            Self::Affine
        } else {
            Self::Projective
        }
    }
}

pub(super) fn resolve<P: PropertySource>(
    properties: &P,
    positions: &mut Positions<'_, P>,
    id: TransformNodeId,
) -> Resolved<ResolvedTransform> {
    let node = properties::transform(properties, id)?;
    let frame = positions.frame_origin(node.owner)?;
    let origin = Vec3::new(
        frame.x + node.local_origin.x,
        frame.y + node.local_origin.y,
        node.local_origin.z,
    );
    let matrix = compose_transform_about_origin(node.local_matrix, origin);
    if !matrix.is_finite() {
        return Err(ResolveError::Invalid(id.into()));
    }
    Ok(ResolvedTransform {
        matrix,
        class: TransformClass::of(matrix),
    })
}
