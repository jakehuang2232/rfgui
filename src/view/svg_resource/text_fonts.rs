//! Fonts for the text in SVGs. They are the fonts that `Text` uses.

use crate::view::font_system::{ParleyTextContext, font_snapshot};
use crate::view::inline_formatting_context::parley_font_family;
use parley::fontique::{Attributes, Blob, GenericFamily, QueryFamily};
use parley::{FontStyle, FontWeight, FontWidth, PositionedLayoutItem, StyleProperty};
use resvg::usvg::{self, FontData, FontKey, FontResolver, FontStretch, Options, Resolvers, Tree};
use std::sync::{Arc, Mutex, PoisonError};

/// The fonts of the thread that starts loading an SVG. The loader threads
/// share them.
pub(super) struct TextFonts(Arc<Mutex<ParleyTextContext>>);

impl TextFonts {
    pub(super) fn current() -> Self {
        Self(font_snapshot())
    }

    pub(super) fn parse(&self, svg_text: &str) -> Result<Tree, usvg::Error> {
        let options = Options {
            // Used by text that names no font.
            font_family: String::from("sans-serif"),
            ..Options::default()
        };
        let fonts = SvgFonts {
            context: &self.0,
            faces: Mutex::default(),
        };
        let resolvers = Resolvers {
            font: &fonts,
            ..Resolvers::default()
        };
        Tree::from_str(svg_text, &options, &resolvers)
    }
}

/// Finds the fonts of one SVG.
struct SvgFonts<'a> {
    context: &'a Mutex<ParleyTextContext>,
    /// The font files used so far, each with the index of a face in it. A
    /// `FontKey` counts through them.
    faces: Mutex<Vec<(Blob<u8>, u32)>>,
}

impl SvgFonts<'_> {
    fn key(&self, data: &Blob<u8>, index: u32) -> FontKey {
        let mut faces = self.faces.lock().unwrap_or_else(PoisonError::into_inner);
        let known = faces
            .iter()
            .position(|face| face.0.id() == data.id() && face.1 == index);
        let position = known.unwrap_or_else(|| {
            faces.push((data.clone(), index));
            faces.len() - 1
        });
        FontKey(position as u64)
    }
}

impl FontResolver for SvgFonts<'_> {
    fn select_font(&self, font: &usvg::Font) -> Option<FontKey> {
        let names = font.families().iter().map(family_name).collect::<Vec<_>>();
        let mut context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        let fonts = &mut context.font;
        let mut query = fonts.collection.query(&mut fonts.source_cache);
        query.set_families(
            names
                .iter()
                .map(|name| match GenericFamily::parse(name) {
                    Some(generic) => QueryFamily::Generic(generic),
                    None => QueryFamily::Named(name),
                })
                .chain([QueryFamily::Generic(GenericFamily::SansSerif)]),
        );
        query.set_attributes(Attributes::new(
            font_width(font.stretch()),
            font_style(font.style()),
            FontWeight::new(f32::from(font.weight())),
        ));
        let found = query.first_available_font()?;
        Some(self.key(&found.blob, found.index))
    }

    /// Finds the font that `Text` would draw `missing` with.
    fn select_fallback(
        &self,
        missing: char,
        font: &usvg::Font,
        _used: &[FontKey],
    ) -> Option<FontKey> {
        let (style, weight) = (font_style(font.style()), f32::from(font.weight()));
        let mut text_buffer = [0; 4];
        let text = &*missing.encode_utf8(&mut text_buffer);

        let mut context = self.context.lock().unwrap_or_else(PoisonError::into_inner);
        let ParleyTextContext { font, layout } = &mut *context;
        let mut builder = layout.ranged_builder(font, text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(parley_font_family(&[])));
        builder.push_default(StyleProperty::FontStyle(style));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(weight)));
        let mut shaped = builder.build(text);
        shaped.break_all_lines(None);
        let found = shaped
            .lines()
            .flat_map(|line| line.items())
            .find_map(|item| match item {
                PositionedLayoutItem::GlyphRun(run) => run
                    .glyphs()
                    .all(|glyph| glyph.id != 0)
                    .then(|| run.run().font().clone()),
                PositionedLayoutItem::InlineBox(_) => None,
            })?;
        Some(self.key(&found.data, found.index))
    }

    /// The bytes are the ones the font context holds, not a copy.
    fn load(&self, key: FontKey) -> Option<FontData> {
        let faces = self.faces.lock().unwrap_or_else(PoisonError::into_inner);
        let (data, index) = faces.get(usize::try_from(key.0).ok()?)?;
        Some(FontData::new(data.clone(), *index))
    }
}

fn family_name(family: &usvg::FontFamily) -> String {
    use usvg::FontFamily;
    match family {
        FontFamily::Serif => "serif".into(),
        FontFamily::SansSerif => "sans-serif".into(),
        FontFamily::Cursive => "cursive".into(),
        FontFamily::Fantasy => "fantasy".into(),
        FontFamily::Monospace => "monospace".into(),
        FontFamily::Named(name) => name.clone(),
    }
}

fn font_style(style: usvg::FontStyle) -> FontStyle {
    match style {
        usvg::FontStyle::Normal => FontStyle::Normal,
        usvg::FontStyle::Italic => FontStyle::Italic,
        usvg::FontStyle::Oblique => FontStyle::Oblique(None),
    }
}

fn font_width(stretch: FontStretch) -> FontWidth {
    match stretch {
        FontStretch::UltraCondensed => FontWidth::ULTRA_CONDENSED,
        FontStretch::ExtraCondensed => FontWidth::EXTRA_CONDENSED,
        FontStretch::Condensed => FontWidth::CONDENSED,
        FontStretch::SemiCondensed => FontWidth::SEMI_CONDENSED,
        FontStretch::Normal => FontWidth::NORMAL,
        FontStretch::SemiExpanded => FontWidth::SEMI_EXPANDED,
        FontStretch::Expanded => FontWidth::EXPANDED,
        FontStretch::ExtraExpanded => FontWidth::EXTRA_EXPANDED,
        FontStretch::UltraExpanded => FontWidth::ULTRA_EXPANDED,
    }
}

#[cfg(test)]
mod tests;
