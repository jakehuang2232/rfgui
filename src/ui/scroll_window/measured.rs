//! Measured, unwrapped vertical flow. The component chooses which rows
//! to mount. Placement reports their real heights back to this list instance.
use super::{VerticalScrollWindow, Window, heights::Heights};
use crate::ui::{Binding, use_state};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Source {
    count: usize,
    estimate: f32,
    revision: u64,
}

#[derive(Debug, PartialEq)]
struct Cache {
    source: Source,
    width: Option<f32>,
    heights: Heights,
    measured: Range<usize>,
    viewport: Option<f32>,
    revealed: Option<(usize, u64)>,
    offset: f32,
}

impl Cache {
    fn new(source: Source) -> Self {
        Self {
            source,
            width: None,
            heights: Heights::new(source.count, source.estimate),
            measured: 0..0,
            viewport: None,
            revealed: None,
            offset: 0.,
        }
    }

    fn reveal_offset(&self, target: Option<(usize, u64)>, height: f32, offset: f32) -> f32 {
        if self.revealed != target
            && let Some((index, _)) = target
        {
            return super::reveal_offset(
                offset,
                self.heights.top(index) as f32,
                self.heights.top(index + 1) as f32,
                height,
            );
        }
        offset
    }

    fn range(&self, height: f32, overscan: usize, reveal: Option<(usize, u64)>) -> Range<usize> {
        let sizes = &self.heights;
        if sizes.count == 0 || height == 0. {
            return 0..0;
        }
        let offset = f64::from(self.reveal_offset(reveal, height, self.offset))
            .min((sizes.top(sizes.count) - f64::from(height)).max(0.));
        let bottom = offset + f64::from(height);
        let first = sizes.index_at(offset);
        let end = sizes.index_at(bottom);
        let end = end + usize::from(end < sizes.count && sizes.top(end) < bottom);
        let mut visible = first..end;
        // If the last slice came up short, fill the gap using its observed
        // density. Don't change the estimate for unrelated parts of the list.
        let sample = &self.measured;
        if sample.start < end && first < sample.end {
            let top = sizes.top(sample.start);
            let base = sizes.top(sample.end);
            let average = ((base - top) / sample.len() as f64).max(1.);
            if offset < top {
                let extra = ((top - offset) / average).ceil() as usize;
                visible.start = first.min(sample.start.saturating_sub(extra));
            }
            if bottom > base {
                let extra = ((bottom - base) / average).ceil() as usize;
                visible.end = end.max(sample.end.saturating_add(extra));
            }
        }
        visible.start.saturating_sub(overscan)
            ..visible.end.saturating_add(overscan).min(sizes.count)
    }
}

/// Build a window for a vertical flow with one auto-height child per row.
/// Mount precisely the returned indices in order, without gaps or wrapping.
/// Change revision when unmounted rows may have changed size. A new
/// (row index, request serial) reveals that row once after measurement.
pub fn use_measured_rows(
    count: usize,
    estimate: f32,
    height: f32,
    overscan: usize,
    revision: u64,
    reveal: Option<(usize, u64)>,
) -> (Range<usize>, VerticalScrollWindow) {
    assert!(
        estimate.is_finite() && estimate >= 1.,
        "estimated row height must be at least one pixel"
    );
    assert!(
        height.is_finite() && height >= 0.,
        "height must be finite and nonnegative"
    );
    assert!(
        (estimate * count as f32).is_finite(),
        "list extent exceeds layout coordinates"
    );
    let source = Source {
        count,
        estimate,
        revision,
    };
    let cache = use_state(|| Rc::new(RefCell::new(Cache::new(source)))).get();
    let refresh = use_state(|| false).binding();
    let reveal = reveal.filter(|(i, _)| *i < count && height > 0.);
    let range = {
        let previous = cache.borrow();
        if previous.source == source {
            previous.range(
                previous.viewport.unwrap_or(height).min(height),
                overscan,
                reveal,
            )
        } else {
            // Build is speculative. Do not discard the committed measurements
            // until the replacement children reach layout.
            let mut next = Cache::new(source);
            let i = previous.heights.index_at(previous.offset.into()).min(count);
            next.offset = next.heights.top(i) as f32;
            next.range(height, overscan, reveal)
        }
    };
    let measured = Measured {
        reveal,
        refresh_at_build: refresh.get(),
        refresh,
        pending: Cell::new(false),
        source,
        cache,
        height,
        mounted: range.clone(),
    };
    (
        range,
        VerticalScrollWindow(Rc::new(Window::Measured(measured))),
    )
}

#[derive(Debug)]
pub(super) struct Measured {
    source: Source,
    cache: Rc<RefCell<Cache>>,
    height: f32,
    mounted: Range<usize>,
    pub(super) reveal: Option<(usize, u64)>,
    refresh: Binding<bool>,
    refresh_at_build: bool,
    pending: Cell<bool>,
}

impl PartialEq for Measured {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.height == other.height
            && self.reveal == other.reveal
            && self.mounted == other.mounted
            && self.refresh == other.refresh
            && Rc::ptr_eq(&self.cache, &other.cache)
    }
}

impl Measured {
    pub fn measure(
        &self,
        width: f32,
        height: f32,
        requested: f32,
        rows: impl Iterator<Item = f32>,
    ) -> f32 {
        let mut cache = self.cache.borrow_mut();
        // Preserve the visible logical row, including a partially clipped top.
        let before = &cache.heights;
        let old_limit = before.top(before.count) as f32 - cache.viewport.unwrap_or(height);
        let at_end = old_limit > 0. && requested >= old_limit && self.source.count == before.count;
        let anchor = before
            .index_at(requested.into())
            .min(before.count.saturating_sub(1));
        let within = (f64::from(requested) - before.top(anchor)).max(0.);
        if cache.source != self.source || cache.width != Some(width) {
            *cache = Cache::new(self.source);
            cache.width = Some(width);
        }
        cache.viewport = Some(height);
        cache.measured = self.mounted.clone();
        let sizes = &mut cache.heights;
        for (index, actual) in self.mounted.clone().zip(rows) {
            if actual.is_finite() && actual >= 1. {
                sizes.update(index, actual);
            }
        }
        if self.reveal != cache.revealed {
            let offset = cache.reveal_offset(self.reveal, height, requested);
            cache.revealed = self.reveal;
            if self.reveal.is_some() {
                return offset;
            }
        }
        let sizes = &cache.heights;
        if at_end || anchor >= sizes.count {
            return (sizes.top(sizes.count) as f32 - height).max(0.);
        }
        let start = sizes.top(anchor);
        let length = sizes.top(anchor + 1) - start;
        (start
            + if within < length {
                within
            } else {
                (length - 1.).max(0.)
            }) as f32
    }

    pub fn extent(&self) -> f32 {
        self.cache.borrow().heights.top(self.source.count) as f32
    }

    pub fn leading(&self) -> f32 {
        self.cache.borrow().heights.top(self.mounted.start) as f32
    }

    pub fn resolve(&self, requested: f32, limit: f32) -> f32 {
        let mut cache = self.cache.borrow_mut();
        if cache.source != self.source {
            return requested;
        }
        cache.offset = requested;
        let height = cache.viewport.unwrap_or(self.height);
        let sizes = &cache.heights;
        // A newly measured tail can be shorter than the viewport. Compare
        // against the actual mounted start before constraining the display.
        let low = sizes.top(self.mounted.start) as f32;
        let high = if self.mounted.end == sizes.count {
            limit
        } else {
            ((sizes.top(self.mounted.end) - f64::from(height)) as f32).min(limit)
        };
        // Even the current window may be too small after measurement. In that
        // case use the new index to extend it on the next component commit.
        let missing = height > 0. && (requested < low || requested > high);
        drop(cache);
        if self.pending.replace(missing) != missing {
            self.refresh.set(self.refresh_at_build ^ missing);
        }
        requested.clamp(low.min(limit), high.max(low).min(limit))
    }
}
