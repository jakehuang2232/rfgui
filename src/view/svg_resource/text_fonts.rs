//! Fonts for the text in SVGs. They are the fonts that `Text` uses.

use crate::view::font_system::{ParleyTextContext, font_snapshot};
use crate::view::inline_formatting_context::parley_font_family;
use parley::fontique::{Attributes, Blob, GenericFamily, QueryFamily};
use parley::{FontStyle, FontWeight, FontWidth, PositionedLayoutItem, StyleProperty};
use resvg::usvg::fontdb::{Database, ID, Source, Style};
use resvg::usvg::{self, FontResolver, FontStretch, Options};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The fonts of the thread that starts loading an SVG. The loader threads
/// share them.
pub(super) struct TextFonts(Arc<Mutex<ParleyTextContext>>);

impl TextFonts {
    pub(super) fn current() -> Self {
        Self(font_snapshot())
    }

    pub(super) fn options(&self) -> Options<'_> {
        Options {
            // Used by text that names no font.
            font_family: String::from("sans-serif"),
            font_resolver: FontResolver {
                select_font: Box::new(|font, faces| self.select(font, faces)),
                select_fallback: Box::new(|missing, used, faces| {
                    self.select_fallback(missing, used, faces)
                }),
            },
            ..Options::default()
        }
    }

    fn lock(&self) -> MutexGuard<'_, ParleyTextContext> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn select(&self, font: &usvg::Font, faces: &mut Arc<Database>) -> Option<ID> {
        let names = font.families().iter().map(family_name).collect::<Vec<_>>();
        let mut context = self.lock();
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
            font_style(font.style().into()),
            FontWeight::new(f32::from(font.weight())),
        ));
        let found = query.first_available_font()?;
        add_face(faces, &found.blob, found.index)
    }

    /// Finds the font that `Text` would draw `missing` with.
    fn select_fallback(&self, missing: char, used: &[ID], faces: &mut Arc<Database>) -> Option<ID> {
        let base = faces.face(*used.first()?)?;
        let (style, weight) = (font_style(base.style), f32::from(base.weight.0));
        let mut text_buffer = [0; 4];
        let text = &*missing.encode_utf8(&mut text_buffer);

        let mut context = self.lock();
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
        // usvg asks again for as long as a character is missing, so a font
        // that did not help must not be its answer twice.
        add_face(faces, &found.data, found.index).filter(|id| !used.contains(id))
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

fn font_style(style: Style) -> FontStyle {
    match style {
        Style::Normal => FontStyle::Normal,
        Style::Italic => FontStyle::Italic,
        Style::Oblique => FontStyle::Oblique(None),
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

/// Adds one face of a font file to the faces of an SVG, unless it is there.
///
/// The bytes are the ones the font context holds, not a copy.
fn add_face(faces: &mut Arc<Database>, data: &Blob<u8>, index: u32) -> Option<ID> {
    let known = faces.faces().find(|face| {
        face.index == index
            && matches!(&face.source, Source::Binary(bytes)
                if std::ptr::eq((**bytes).as_ref(), data.as_ref()))
    });
    if let Some(face) = known {
        return Some(face.id);
    }
    // Loading adds every face of the file, and a collection can have dozens.
    let mut file = Database::new();
    file.load_font_source(Source::Binary(Arc::new(data.clone())));
    let face = file.faces().find(|face| face.index == index)?.clone();
    Some(Arc::make_mut(faces).push_face_info(face))
}

#[cfg(test)]
mod tests;
