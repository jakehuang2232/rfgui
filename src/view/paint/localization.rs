//! Moves recorded commands between coordinate spaces, and takes out the
//! opacity the recorder baked into them.

use super::{PaintOp, PreparedInlineIfcDecorationOp, PreparedShadowOp, PreparedTextOp};

fn translate_nested_scroll_position(position: &mut [f32; 2], delta: [f32; 2]) -> Option<()> {
    position[0] += delta[0];
    position[1] += delta[1];
    position.iter().all(|value| value.is_finite()).then_some(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArtifactSurfacePaintOpKind {
    DrawRect,
    InlineIfcDecoration,
    Shadow,
    ScrollbarOverlay,
    Text,
    Image,
    Svg,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArtifactSurfaceLocalizationError {
    NonFiniteTranslation,
    EmbeddedClip(ArtifactSurfacePaintOpKind),
    InvalidLocalizedOp(ArtifactSurfacePaintOpKind),
}

fn artifact_surface_paint_op_kind(op: &PaintOp) -> ArtifactSurfacePaintOpKind {
    match op {
        PaintOp::DrawRect(_) => ArtifactSurfacePaintOpKind::DrawRect,
        PaintOp::PreparedInlineIfcDecoration(_) => ArtifactSurfacePaintOpKind::InlineIfcDecoration,
        PaintOp::PreparedShadow(_) => ArtifactSurfacePaintOpKind::Shadow,
        PaintOp::PreparedScrollbarOverlay(_) => ArtifactSurfacePaintOpKind::ScrollbarOverlay,
        PaintOp::PreparedText(_) => ArtifactSurfacePaintOpKind::Text,
        PaintOp::PreparedImage(_) => ArtifactSurfacePaintOpKind::Image,
        PaintOp::PreparedSvg(_) => ArtifactSurfacePaintOpKind::Svg,
        PaintOp::PreparedGpu(_) => ArtifactSurfacePaintOpKind::Gpu,
    }
}

fn translate_artifact_surface_texture_params(
    params: &mut crate::view::render_pass::texture_composite_pass::TextureCompositeParams,
    delta: [f32; 2],
    kind: ArtifactSurfacePaintOpKind,
) -> Result<(), ArtifactSurfaceLocalizationError> {
    if params.scissor_rect.is_some() {
        return Err(ArtifactSurfaceLocalizationError::EmbeddedClip(kind));
    }
    params.bounds[0] += delta[0];
    params.bounds[1] += delta[1];
    if let Some(quad) = &mut params.quad_positions {
        for point in quad {
            point[0] += delta[0];
            point[1] += delta[1];
        }
    }
    params
        .bounds
        .iter()
        .copied()
        .chain(params.quad_positions.iter().flatten().flatten().copied())
        .all(f32::is_finite)
        .then_some(())
        .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))
}

/// The op moved by `delta`. An op with a clip of its own is refused: clips
/// belong to the clip tree, not to a prepared payload.
pub(crate) fn localize_artifact_surface_op(
    op: &PaintOp,
    delta: [f32; 2],
) -> Result<PaintOp, ArtifactSurfaceLocalizationError> {
    if delta.into_iter().any(|value| !value.is_finite()) {
        return Err(ArtifactSurfaceLocalizationError::NonFiniteTranslation);
    }
    let kind = artifact_surface_paint_op_kind(op);
    let invalid = || ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind);
    match op {
        PaintOp::PreparedGpu(gpu) => {
            let mut localized = gpu.clone();
            translate_artifact_surface_texture_params(&mut localized.params, delta, kind)?;
            Ok(PaintOp::PreparedGpu(localized))
        }

        PaintOp::DrawRect(rect) => {
            let mut localized = rect.clone();
            translate_nested_scroll_position(&mut localized.params.position, delta)
                .ok_or_else(invalid)?;
            Ok(PaintOp::DrawRect(localized))
        }
        PaintOp::PreparedInlineIfcDecoration(decoration) => {
            let mut fill = decoration.fill.clone();
            translate_nested_scroll_position(&mut fill.position, delta).ok_or_else(invalid)?;
            let border = match &decoration.border {
                Some(border) => {
                    let mut border = border.clone();
                    translate_nested_scroll_position(&mut border.position, delta)
                        .ok_or_else(invalid)?;
                    Some(border)
                }
                None => None,
            };
            PreparedInlineIfcDecorationOp::new(decoration.descriptor.clone(), fill, border)
                .map(PaintOp::inline_decoration)
                .ok_or_else(invalid)
        }
        PaintOp::PreparedShadow(shadow) => {
            let mut origin = [shadow.shape.x, shadow.shape.y];
            translate_nested_scroll_position(&mut origin, delta).ok_or_else(invalid)?;
            let shape = crate::view::render_pass::ShadowShape {
                x: origin[0],
                y: origin[1],
                ..shadow.shape
            };
            PreparedShadowOp::new(shape, shadow.params)
                .map(PaintOp::PreparedShadow)
                .ok_or_else(invalid)
        }
        PaintOp::PreparedScrollbarOverlay(overlay) => overlay
            .translated_by(delta)
            .map(PaintOp::scrollbar_overlay)
            .ok_or_else(invalid),
        PaintOp::PreparedText(text) => {
            let mut localized = text.clone();
            translate_artifact_surface_text(&mut localized, delta)?;
            Ok(PaintOp::PreparedText(localized))
        }
        PaintOp::PreparedImage(image) => {
            let mut localized = image.clone();
            translate_artifact_surface_texture_params(&mut localized.params, delta, kind)?;
            Ok(PaintOp::PreparedImage(localized))
        }
        PaintOp::PreparedSvg(svg) => {
            let mut localized = svg.clone();
            translate_artifact_surface_texture_params(&mut localized.params, delta, kind)?;
            Ok(PaintOp::PreparedSvg(localized))
        }
    }
}

/// Text with a clip of its own is refused, like any other op.
fn translate_artifact_surface_text(
    text: &mut PreparedTextOp,
    delta: [f32; 2],
) -> Result<(), ArtifactSurfaceLocalizationError> {
    let kind = ArtifactSurfacePaintOpKind::Text;
    if text.params.scissor_rect.is_some() || text.params.stencil_clip_id.is_some() {
        return Err(ArtifactSurfaceLocalizationError::EmbeddedClip(kind));
    }
    text.translate(delta)
        .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))
}

pub(super) fn neutralize_artifact_surface_opacity(
    op: PaintOp,
) -> Result<PaintOp, ArtifactSurfaceLocalizationError> {
    // The recorder bakes an owner-local effect into every opacity it writes.
    // Its group applies the effect once instead.
    let kind = artifact_surface_paint_op_kind(&op);
    let neutral = 1.0_f32;
    let rebuilt = match op {
        PaintOp::PreparedGpu(mut gpu) => {
            gpu.params.opacity = neutral;
            PaintOp::PreparedGpu(gpu)
        }
        PaintOp::DrawRect(mut rect) => {
            rect.params.opacity = neutral;
            PaintOp::DrawRect(rect)
        }
        PaintOp::PreparedInlineIfcDecoration(decoration) => {
            let decoration = std::sync::Arc::unwrap_or_clone(decoration);
            let mut fill = decoration.fill;
            fill.opacity = neutral;
            let border = decoration.border.map(|mut border| {
                border.opacity = neutral;
                border
            });
            PreparedInlineIfcDecorationOp::new(decoration.descriptor, fill, border)
                .map(PaintOp::inline_decoration)
                .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))?
        }
        PaintOp::PreparedShadow(shadow) => {
            let mut params = shadow.params;
            params.opacity = neutral;
            PreparedShadowOp::new(shadow.shape, params)
                .map(PaintOp::PreparedShadow)
                .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))?
        }
        PaintOp::PreparedScrollbarOverlay(overlay) => overlay
            .with_baked_opacity(neutral)
            .map(PaintOp::scrollbar_overlay)
            .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))?,
        PaintOp::PreparedText(text) => {
            let mut params = std::sync::Arc::unwrap_or_clone(text.params);
            for glyph in &mut params.staging_input.glyphs {
                glyph.paint.opacity = neutral;
            }
            PreparedTextOp::new(params)
                .map(PaintOp::PreparedText)
                .ok_or(ArtifactSurfaceLocalizationError::InvalidLocalizedOp(kind))?
        }
        PaintOp::PreparedImage(mut image) => {
            image.params.opacity = neutral;
            PaintOp::PreparedImage(image)
        }
        PaintOp::PreparedSvg(mut svg) => {
            svg.params.opacity = neutral;
            PaintOp::PreparedSvg(svg)
        }
    };
    Ok(rebuilt)
}
