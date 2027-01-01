//! Images of glyphs, fitted to the pixel grid where a screen needs it.
use super::{ParleyFontData, swash_font_ref};
use rustc_hash::FxHashMap;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{
    DrawSettings, Engine, GlyphStyles, HintingInstance, HintingOptions, OutlineGlyphFormat,
    OutlinePen, SmoothMode, Target,
};
use skrifa::raw::{TableProvider, types::Tag};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use swash::scale::image::{Content, Image};
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Command, Format, Mask, Origin, Transform, Vector};

const MAX_HINTERS: usize = 16;
const MAX_FONTS: usize = 64;

type FontId = (u64, u32);

/// Draws glyphs into images of coverage, or of color.
#[derive(Default)]
pub(crate) struct GlyphImager {
    context: ScaleContext,
    /// By font, how the letters of a font without instructions of its own are
    /// built. `None` for all other fonts.
    styles: FxHashMap<FontId, Option<GlyphStyles>>,
    hinters: Vec<Hinter>,
    draws: u64,
}

struct Hinter {
    font: FontId,
    size: f32,
    coords: Vec<NormalizedCoord>,
    instance: HintingInstance,
    last_used: u64,
}

pub(super) struct GlyphOutline<'a> {
    pub(super) font: &'a ParleyFontData,
    pub(super) glyph_id: u32,
    /// In pixels.
    pub(super) size: f32,
    pub(super) coords: &'a [i16],
    /// Degrees to lean by.
    pub(super) skew: i8,
    pub(super) hints: bool,
}

impl GlyphImager {
    pub(super) fn draw(&mut self, glyph: &GlyphOutline<'_>) -> Option<Image> {
        let font = swash_font_ref(glyph.font)?;
        let skew = (glyph.skew != 0)
            .then(|| Transform::skew(Angle::from_degrees(f32::from(glyph.skew)), Angle::ZERO));
        // Many fonts come without instructions, as most of those for the web
        // do, and swash leaves glyphs as they are then.
        let fitted = (glyph.hints).then(|| self.fitted_outline(glyph)).flatten();
        let mut scaler = (self.context.builder(font))
            .size(glyph.size)
            .hint(glyph.hints)
            .normalized_coords(glyph.coords)
            .build();
        let sources = [
            Source::ColorBitmap(StrikeWith::BestFit),
            Source::ColorOutline(0),
            Source::Bitmap(StrikeWith::BestFit),
            Source::Outline,
        ];
        let sources = match fitted {
            Some(_) => &sources[..3],
            None => &sources,
        };
        let mut image = Image::new();
        if Render::new(sources)
            .format(Format::Alpha)
            .transform(skew)
            .render_into(&mut scaler, glyph.glyph_id as u16, &mut image)
        {
            return Some(image);
        }
        let mut image = Image::new();
        let outline = fitted?;
        // `inspect` also settles the size, which the placement needs.
        image.placement = Mask::new(&outline)
            .origin(Origin::BottomLeft)
            .transform(skew)
            .inspect(|format, width, height| {
                image.data.resize(format.buffer_size(width, height), 0);
            })
            .render_into(&mut image.data, None);
        image.content = Content::Mask;
        Some(image)
    }

    /// The outline of a glyph fitted to the pixel grid, if its font leaves
    /// that to us.
    fn fitted_outline(&mut self, glyph: &GlyphOutline<'_>) -> Option<Vec<Command>> {
        let id = (glyph.font.data.id(), glyph.font.index);
        let font = FontRef::from_index(glyph.font.data.data(), glyph.font.index).ok()?;
        if self.styles.len() >= MAX_FONTS && !self.styles.contains_key(&id) {
            self.styles.clear();
        }
        let styles = self.styles.entry(id).or_insert_with(|| {
            (!has_instructions(&font)).then(|| GlyphStyles::new(&font.outline_glyphs()))
        });
        let styles = styles.as_ref()?;
        let outlines = font.outline_glyphs();
        self.draws += 1;
        let found = self.hinters.iter().position(|hinter| {
            hinter.font == id && hinter.size == glyph.size && is_at(&hinter.coords, glyph.coords)
        });
        let index = match found {
            Some(index) => index,
            None => {
                let coords = glyph.coords.iter().copied().map(NormalizedCoord::from_bits);
                let coords = coords.collect::<Vec<_>>();
                let options = HintingOptions {
                    engine: Engine::Auto(Some(styles.clone())),
                    target: Target::Smooth {
                        mode: SmoothMode::Light,
                        symmetric_rendering: true,
                        preserve_linear_metrics: true,
                    },
                };
                let size = Size::new(glyph.size);
                let location = LocationRef::new(&coords);
                let instance = HintingInstance::new(&outlines, size, location, options).ok()?;
                if self.hinters.len() >= MAX_HINTERS {
                    let hinters = self.hinters.iter().enumerate();
                    let (oldest, _) = hinters.min_by_key(|(_, hinter)| hinter.last_used)?;
                    self.hinters.swap_remove(oldest);
                }
                self.hinters.push(Hinter {
                    font: id,
                    size: glyph.size,
                    coords,
                    instance,
                    last_used: 0,
                });
                self.hinters.len() - 1
            }
        };
        let hinter = &mut self.hinters[index];
        hinter.last_used = self.draws;
        let mut pen = Commands::default();
        (outlines.get(GlyphId::new(glyph.glyph_id))?)
            .draw(DrawSettings::hinted(&hinter.instance, false), &mut pen)
            .ok()?;
        Some(pen.0)
    }
}

fn is_at(location: &[NormalizedCoord], coords: &[i16]) -> bool {
    location.len() == coords.len()
        && (location.iter().zip(coords)).all(|(at, coord)| at.to_bits() == *coord)
}

/// Whether a font brings its own instructions for small sizes. Many have only
/// a stub that turns them on, which FreeType tells by the same rule.
fn has_instructions(font: &FontRef<'_>) -> bool {
    if font.outline_glyphs().format() != Some(OutlineGlyphFormat::Glyf) {
        return true;
    }
    let length = |tag| {
        font.data_for_tag(Tag::new(tag))
            .map_or(0, |data| data.len())
    };
    let longest = font
        .maxp()
        .ok()
        .and_then(|maxp| maxp.max_size_of_instructions());
    longest.unwrap_or(0) > 0 || length(b"fpgm") > 0 || length(b"prep") > 7
}

#[derive(Default)]
struct Commands(Vec<Command>);

impl OutlinePen for Commands {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(Command::MoveTo(Vector::new(x, y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(Command::LineTo(Vector::new(x, y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (control, to) = (Vector::new(cx, cy), Vector::new(x, y));
        self.0.push(Command::QuadTo(control, to));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (first, second) = (Vector::new(cx0, cy0), Vector::new(cx1, cy1));
        self.0
            .push(Command::CurveTo(first, second, Vector::new(x, y)));
    }

    fn close(&mut self) {
        self.0.push(Command::Close);
    }
}

#[cfg(test)]
mod tests;
