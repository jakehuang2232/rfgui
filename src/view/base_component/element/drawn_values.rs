//! The values an [`Element`] draws and lays out with where they are not the
//! computed ones: samples of running transitions and animations, and what a
//! setter wrote. Every other element reads its computed style.

use super::*;
use crate::style::TransformStyle;

/// A new computed style starts over with no overrides, and so does writing
/// the computed value back.
#[derive(Default)]
pub(super) struct DrawnOverrides {
    lengths: Option<Box<BoxLengths>>,
    colors: Option<Box<BoxColors>>,
    transform: Option<Box<TransformStyle>>,
}

/// Padding, border widths and gap as layout resolves them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct BoxLengths {
    pub(super) padding: crate::style::EdgeInsets<Length>,
    pub(super) border_widths: crate::style::EdgeInsets<Length>,
    pub(super) gap: Length,
}

/// [`BoxLengths`] where they are stored.
#[derive(Clone, Copy)]
pub(super) struct BoxLengthsRef<'a> {
    pub(super) padding: &'a crate::style::EdgeInsets<Length>,
    pub(super) border_widths: &'a crate::style::EdgeInsets<Length>,
    pub(super) gap: Length,
}

#[derive(PartialEq)]
struct BoxColors {
    background: StoredColor,
    foreground: Color,
    borders: crate::style::EdgeInsets<Color>,
}

impl BoxLengths {
    fn get_mut(&mut self, field: StyleField) -> Option<&mut Length> {
        Some(match field {
            StyleField::PaddingTop => &mut self.padding.top,
            StyleField::PaddingRight => &mut self.padding.right,
            StyleField::PaddingBottom => &mut self.padding.bottom,
            StyleField::PaddingLeft => &mut self.padding.left,
            StyleField::BorderTopWidth => &mut self.border_widths.top,
            StyleField::BorderRightWidth => &mut self.border_widths.right,
            StyleField::BorderBottomWidth => &mut self.border_widths.bottom,
            StyleField::BorderLeftWidth => &mut self.border_widths.left,
            StyleField::Gap => &mut self.gap,
            _ => return None,
        })
    }

    pub(super) fn view(&self) -> BoxLengthsRef<'_> {
        BoxLengthsRef {
            padding: &self.padding,
            border_widths: &self.border_widths,
            gap: self.gap,
        }
    }
}

impl<'a> BoxLengthsRef<'a> {
    pub(super) fn of(computed: &'a SharedStyle) -> Self {
        Self {
            padding: &computed.padding,
            border_widths: &computed.border_widths,
            gap: computed.gap,
        }
    }

    pub(super) fn get(self, field: StyleField) -> Option<Length> {
        Some(match field {
            StyleField::PaddingTop => self.padding.top,
            StyleField::PaddingRight => self.padding.right,
            StyleField::PaddingBottom => self.padding.bottom,
            StyleField::PaddingLeft => self.padding.left,
            StyleField::BorderTopWidth => self.border_widths.top,
            StyleField::BorderRightWidth => self.border_widths.right,
            StyleField::BorderBottomWidth => self.border_widths.bottom,
            StyleField::BorderLeftWidth => self.border_widths.left,
            StyleField::Gap => self.gap,
            _ => return None,
        })
    }

    pub(super) fn to_owned(self) -> BoxLengths {
        BoxLengths {
            padding: *self.padding,
            border_widths: *self.border_widths,
            gap: self.gap,
        }
    }
}

/// Changes the value drawn in place of `computed`, and keeps it only if it
/// differs from that.
fn write_override<T: PartialEq>(
    slot: &mut Option<Box<T>>,
    computed: impl Fn() -> T,
    write: impl FnOnce(&mut T),
) {
    let mut value = slot.take().unwrap_or_else(|| Box::new(computed()));
    write(&mut value);
    if *value != computed() {
        *slot = Some(value);
    }
}

impl Element {
    pub(super) fn box_lengths(&self) -> BoxLengthsRef<'_> {
        match &self.drawn_overrides.lengths {
            Some(lengths) => lengths.view(),
            None => BoxLengthsRef::of(&self.computed_style),
        }
    }

    pub(super) fn drawn_background_color(&self) -> &dyn ColorLike {
        match &self.drawn_overrides.colors {
            Some(colors) => &colors.background,
            None => &self.computed_style.background_color,
        }
    }

    pub(super) fn drawn_foreground_color(&self) -> Color {
        match &self.drawn_overrides.colors {
            Some(colors) => colors.foreground,
            None => self.computed_style.color,
        }
    }

    pub(super) fn drawn_border_colors(&self) -> &crate::style::EdgeInsets<Color> {
        match &self.drawn_overrides.colors {
            Some(colors) => &colors.borders,
            None => &self.computed_style.border_colors,
        }
    }

    pub(super) fn drawn_transform(&self) -> &TransformStyle {
        self.drawn_overrides
            .transform
            .as_deref()
            .unwrap_or(&self.computed_style.transform)
    }

    pub(super) fn drawn_backdrop(&self) -> &[Backdrop] {
        match &self.features.backdrop_sample {
            Some(steps) => steps,
            None => &self.computed_style.backdrop,
        }
    }

    /// Also while a transition starts from none, or ends there.
    pub(super) fn uses_backdrop(&self) -> bool {
        !self.computed_style.backdrop.is_empty() || !self.drawn_backdrop().is_empty()
    }

    pub(super) fn write_backdrop(&mut self, steps: &[Backdrop]) {
        let sample = (steps != self.computed_style.backdrop).then(|| steps.to_vec());
        set_rare!(self.features, backdrop_sample, sample);
    }

    /// Draws the computed values again.
    pub(super) fn clear_drawn_overrides(&mut self) {
        self.drawn_overrides = DrawnOverrides::default();
        set_rare!(self.features, backdrop_sample, None);
    }

    pub(super) fn clear_drawn_transform(&mut self) {
        self.drawn_overrides.transform = None;
    }

    pub(super) fn write_box_length(&mut self, field: StyleField, length: Length) {
        write_override(
            &mut self.drawn_overrides.lengths,
            || BoxLengthsRef::of(&self.computed_style).to_owned(),
            |lengths| {
                if let Some(slot) = lengths.get_mut(field) {
                    *slot = length;
                }
            },
        );
    }

    fn write_colors(&mut self, write: impl FnOnce(&mut BoxColors)) {
        write_override(
            &mut self.drawn_overrides.colors,
            || BoxColors {
                background: StoredColor::Plain(self.computed_style.background_color),
                foreground: self.computed_style.color,
                borders: self.computed_style.border_colors,
            },
            write,
        );
    }

    pub(super) fn write_background_color(&mut self, color: StoredColor) {
        self.write_colors(|colors| colors.background = color);
    }

    pub(super) fn write_foreground_color(&mut self, color: Color) {
        self.write_colors(|colors| colors.foreground = color);
    }

    pub(super) fn write_border_color(
        &mut self,
        write: impl FnOnce(&mut crate::style::EdgeInsets<Color>),
    ) {
        self.write_colors(|colors| write(&mut colors.borders));
    }

    pub(super) fn write_transform(&mut self, write: impl FnOnce(&mut TransformStyle)) {
        write_override(
            &mut self.drawn_overrides.transform,
            || TransformStyle::clone(&self.computed_style.transform),
            write,
        );
    }
}

#[cfg(test)]
mod tests;
