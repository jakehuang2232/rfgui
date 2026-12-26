use super::*;
use rustc_hash::FxHashMap;

/// One value per source. Most contexts hold a single text, so the first
/// source is compared directly and only further ones are indexed.
pub(super) struct BySource<T> {
    entries: Vec<(InlineIfcSourceId, T)>,
    further: FxHashMap<InlineIfcSourceId, usize>,
    last: usize,
}

impl<T> Default for BySource<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            further: FxHashMap::default(),
            last: 0,
        }
    }
}

impl<T> BySource<T> {
    fn index_of(&self, source: InlineIfcSourceId) -> Option<usize> {
        match self.entries.first() {
            Some((first, _)) if *first == source => Some(0),
            _ => self.further.get(&source).copied(),
        }
    }

    pub(super) fn get(&self, source: InlineIfcSourceId) -> Option<&T> {
        self.index_of(source).map(|index| &self.entries[index].1)
    }

    /// The value of `source`, which starts as `new` returns it.
    fn entry(&mut self, source: InlineIfcSourceId, new: impl FnOnce() -> T) -> &mut T {
        // Glyphs come in runs of one source.
        if (self.entries.get(self.last)).is_none_or(|(last, _)| *last != source) {
            self.last = self.index_of(source).unwrap_or_else(|| {
                let index = self.entries.len();
                if index > 0 {
                    self.further.insert(source, index);
                }
                self.entries.push((source, new()));
                index
            });
        }
        &mut self.entries[self.last].1
    }

    fn map<U>(self, mut value: impl FnMut(T) -> U) -> BySource<U> {
        let entries = self.entries.into_iter();
        BySource {
            entries: entries.map(|(source, old)| (source, value(old))).collect(),
            further: self.further,
            last: self.last,
        }
    }
}

/// Where one glyph is, in the order of the lines and along them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct InlineIfcGlyphBox {
    pub(super) source: InlineIfcSourceId,
    pub(super) line_index: u32,
    /// Byte range of the glyph's cluster in the backing text.
    pub(super) cluster_start: u32,
    pub(super) cluster_end: u32,
    pub(super) left: f32,
    pub(super) right: f32,
    /// The ascent and descent of the font around the aligned baseline.
    pub(super) top: f32,
    pub(super) bottom: f32,
}

impl InlineIfcGlyphBox {
    fn of(glyph: &VisitedGlyph<'_>) -> Self {
        Self {
            source: glyph.source,
            line_index: glyph.line_index as u32,
            cluster_start: glyph.cluster_range.start as u32,
            cluster_end: glyph.cluster_range.end as u32,
            left: glyph.x,
            right: glyph.x + glyph.advance,
            top: glyph.top,
            bottom: glyph.bottom,
        }
    }
}

/// What each source paints: the lines holding its glyphs and the glyphs,
/// without decorations.
#[derive(Default)]
pub(crate) struct InlineIfcSourceTexts(BySource<InlineIfcTextPassPaintInput>);

impl InlineIfcSourceTexts {
    /// Hands out the payload of `source`, which is empty when it has no
    /// glyphs or was handed out before.
    pub(crate) fn take(&mut self, source: InlineIfcSourceId) -> InlineIfcTextPassPaintInput {
        self.0
            .index_of(source)
            .map(|index| std::mem::take(&mut self.0.entries[index].1))
            .unwrap_or_default()
    }
}

impl InlineFormattingContext {
    /// The payloads of all sources. The caller owns them: a context that is
    /// kept must not hold a second copy of every glyph.
    pub(crate) fn take_source_texts(&self) -> InlineIfcSourceTexts {
        self.source_texts
            .take()
            .unwrap_or_else(|| self.read_source_texts())
    }

    /// Reads the payloads ahead of `take_source_texts`, for a caller that
    /// needs the glyph boxes first: both come from one walk of the layout.
    pub(super) fn prepare_source_texts(&self) {
        if self.glyph_boxes_cache.get().is_none() {
            self.source_texts.set(Some(self.read_source_texts()));
        }
    }

    /// Walks the layout once for the payload of every source and for the
    /// glyph boxes.
    fn read_source_texts(&self) -> InlineIfcSourceTexts {
        let mut boxes = Vec::with_capacity(self.backing_text.len());
        let mut texts = BySource::<InlineIfcTextPassPaintInput>::default();
        self.visit_glyphs(|glyph| {
            boxes.push(InlineIfcGlyphBox::of(&glyph));
            let text = texts.entry(glyph.source, || InlineIfcTextPassPaintInput {
                glyphs: Vec::with_capacity(glyph.same_source_bytes),
                ..Default::default()
            });
            if (text.lines.last()).is_none_or(|line| line.line_index != glyph.line_index)
                && let Some(line) = self.layout.get(glyph.line_index)
            {
                text.lines.push(line_input(glyph.line_index, &line));
            }
            let line = text.lines.len() as u32 - 1;
            text.push_glyph(&glyph, line);
        });
        let _ = self.glyph_boxes_cache.set(boxes);
        InlineIfcSourceTexts(texts.map(|text| InlineIfcTextPassPaintInput {
            lines: into_exact_vec(text.lines),
            glyphs: into_exact_vec(text.glyphs),
            batches: into_exact_vec(text.batches),
            rules: into_exact_vec(text.rules),
            decorations: text.decorations,
        }))
    }

    pub(super) fn glyph_boxes(&self) -> &[InlineIfcGlyphBox] {
        self.glyph_boxes_cache.get_or_init(|| {
            let mut boxes = Vec::with_capacity(self.backing_text.len());
            self.visit_glyphs(|glyph| boxes.push(InlineIfcGlyphBox::of(&glyph)));
            boxes
        })
    }

    pub(super) fn glyph_boxes_of_line(&self, line_index: usize) -> &[InlineIfcGlyphBox] {
        let boxes = self.glyph_boxes();
        let line_index = line_index as u32;
        let start = boxes.partition_point(|glyph| glyph.line_index < line_index);
        let len = boxes[start..].partition_point(|glyph| glyph.line_index == line_index);
        &boxes[start..start + len]
    }

    /// Per-line rects of `source`'s text where `y`/`height` track the text
    /// box (parley run ascent/descent above and below the baseline) rather
    /// than the full line box, so a Text node owned by a unified root
    /// reports the position its glyphs actually paint at. Returns
    /// `(line_index, rect)` pairs in IFC content coordinates.
    pub(crate) fn source_text_line_rects(
        &self,
        source: InlineIfcSourceId,
    ) -> &[(usize, InlineIfcPaintRect)] {
        self.source_text_line_rects_by_source()
            .get(source)
            .map_or(&[], Vec::as_slice)
    }

    /// Built for every source at once: per-segment callers (one per TextArea
    /// run) would otherwise scan every glyph for each.
    fn source_text_line_rects_by_source(&self) -> &BySource<Vec<(usize, InlineIfcPaintRect)>> {
        self.source_text_line_rects_cache.get_or_init(|| {
            let mut edges = BySource::<Vec<(usize, [f32; 4])>>::default();
            for glyph in self.glyph_boxes() {
                let lines = edges.entry(glyph.source, Vec::new);
                let line_index = glyph.line_index as usize;
                match lines.last_mut() {
                    Some((index, [left, right, top, bottom])) if *index == line_index => {
                        *left = left.min(glyph.left);
                        *right = right.max(glyph.right);
                        *top = top.min(glyph.top);
                        *bottom = bottom.max(glyph.bottom);
                    }
                    _ => lines.push((
                        line_index,
                        [glyph.left, glyph.right, glyph.top, glyph.bottom],
                    )),
                }
            }
            edges.map(|lines| {
                let shown = lines
                    .into_iter()
                    .filter(|(_, [left, right, top, bottom])| !(right <= left || bottom <= top));
                shown
                    .map(|(line_index, [left, right, top, bottom])| {
                        let rect = InlineIfcPaintRect {
                            x: left,
                            y: top,
                            width: right - left,
                            height: (bottom - top).max(1.0),
                        };
                        (line_index, rect)
                    })
                    .collect()
            })
        })
    }

    /// Every line of the layout, whether it holds glyphs or not.
    pub(crate) fn line_inputs(&self) -> Vec<InlineIfcTextPassLineInput> {
        let lines = self.layout.lines().enumerate();
        into_exact_vec(
            lines
                .map(|(index, line)| line_input(index, &line))
                .collect(),
        )
    }
}
