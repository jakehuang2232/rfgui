//! Bridge between a scroll owner and a component that builds a slice of its content.
use super::{Binding, FromPropValue, IntoPropValue, PropValue, SharedPropValue, use_state};
use std::{cell::Cell, ops::RangeInclusive, rc::Rc};

mod heights;
mod measured;
pub use measured::use_measured_rows;

/// Vertical offsets for which the currently mounted children cover the viewport.
/// A scroll beyond this interval schedules a new slice through the binding.
/// The scroll owner retains the requested offset and constrains painting
/// and hit testing to the mounted span. A newly measured span may itself
/// be shorter than the viewport until the next commit adds more rows.
#[derive(Clone, Debug)]
pub struct VerticalScrollWindow(Rc<Window>);

#[derive(Debug)]
enum Window {
    Fixed(FixedWindow),
    Measured(measured::Measured),
}

#[derive(Debug)]
struct FixedWindow {
    covered: RangeInclusive<f32>,
    anchor: Binding<bool>,
    built_at: bool,
    pending: Cell<bool>,
    reveal: Option<(usize, u64)>,
    position: Rc<Cell<(Option<(usize, u64)>, f32)>>,
    planned: f32,
}

/// Scroll just enough to expose a row. Oversize rows align to their top.
fn reveal_offset(offset: f32, top: f32, bottom: f32, height: f32) -> f32 {
    offset.clamp((bottom - height).min(top), top)
}

/// Plan a fixed-pitch slice. A new (row, request serial) reveals its target
/// once, so later wheel scrolling can freely leave it behind.
pub fn use_fixed_rows(
    count: usize,
    pitch: f32,
    height: f32,
    overscan: usize,
    reveal: Option<(usize, u64)>,
) -> (std::ops::Range<usize>, VerticalScrollWindow) {
    let anchor = use_state(|| false).binding();
    let position = use_state(|| Rc::new(Cell::new((None, 0.0_f32)))).get();
    let (previous, mut offset) = position.get();
    let reveal = reveal.filter(|(i, _)| *i < count && height > 0.);
    if reveal != previous
        && let Some((i, _)) = reveal
    {
        offset = reveal_offset(offset, i as f32 * pitch, (i + 1) as f32 * pitch, height);
    }
    let rows = Rows::plan(count, pitch, height, offset, overscan);
    let fixed = FixedWindow {
        covered: rows.top..=rows.last_top,
        built_at: anchor.get(),
        anchor,
        pending: Cell::new(false),
        reveal,
        position,
        planned: offset.clamp(0., (rows.extent - height).max(0.)),
    };
    (
        rows.indices,
        VerticalScrollWindow(Rc::new(Window::Fixed(fixed))),
    )
}

impl VerticalScrollWindow {
    pub(crate) fn allows_active_reveal(&self) -> bool {
        match &*self.0 {
            Window::Fixed(window) => window.reveal.is_some(),
            Window::Measured(window) => window.reveal.is_some(),
        }
    }

    pub(crate) fn measure_rows(
        &self,
        width: f32,
        height: f32,
        requested: f32,
        rows: impl Iterator<Item = f32>,
    ) -> Option<(f32, Option<f32>)> {
        match &*self.0 {
            Window::Measured(m) => {
                Some((m.measure(width, height, requested, rows), Some(m.extent())))
            }
            Window::Fixed(fixed) => {
                let (previous, offset) = fixed.position.get();
                fixed.position.set((fixed.reveal, offset));
                if previous != fixed.reveal && fixed.reveal.is_some() {
                    return Some((fixed.planned, None));
                }
                None
            }
        }
    }

    pub(crate) fn leading(&self) -> f32 {
        match &*self.0 {
            Window::Measured(m) => m.leading(),
            Window::Fixed(_) => 0.,
        }
    }

    pub(crate) fn extent(&self) -> Option<f32> {
        match &*self.0 {
            Window::Measured(m) => Some(m.extent()),
            Window::Fixed(_) => None,
        }
    }

    pub(crate) fn resolve(&self, requested: f32, limit: f32) -> f32 {
        let window = match &*self.0 {
            Window::Measured(m) => return m.resolve(requested, limit),
            Window::Fixed(fixed) => fixed,
        };
        window.position.set((window.position.get().0, requested));
        let low = window.covered.start().min(limit);
        let high = window.covered.end().min(limit);
        let displayed = requested.clamp(low, high);
        // Wheel dispatch probes the destination and restores the origin before
        // animating. The last sample of a batch must win, including a reversal.
        let missing = displayed != requested;
        if window.pending.replace(missing) != missing {
            window.anchor.set(window.built_at ^ missing);
        }
        displayed
    }
}

impl IntoPropValue for VerticalScrollWindow {
    fn into_prop_value(self) -> PropValue {
        PropValue::Shared(SharedPropValue::with_value_eq(self.0, |old, new| {
            match (old.downcast_ref::<Window>(), new.downcast_ref::<Window>()) {
                (Some(Window::Fixed(a)), Some(Window::Fixed(b))) => {
                    a.covered == b.covered
                        && a.anchor == b.anchor
                        && a.reveal == b.reveal
                        && Rc::ptr_eq(&a.position, &b.position)
                }
                (Some(Window::Measured(a)), Some(Window::Measured(b))) => a == b,
                _ => false,
            }
        }))
    }
}

impl FromPropValue for VerticalScrollWindow {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        if let PropValue::Shared(shared) = value {
            if let Ok(window) = shared.into_inner().downcast::<Window>() {
                return Ok(Self(window));
            }
        }
        Err("expected a VerticalScrollWindow".into())
    }
}

struct Rows {
    indices: std::ops::Range<usize>,
    extent: f32,
    top: f32,
    last_top: f32,
}

impl Rows {
    fn plan(count: usize, pitch: f32, height: f32, offset: f32, overscan: usize) -> Self {
        assert!(
            pitch.is_finite() && pitch > 0.,
            "row_height must be finite and positive"
        );
        assert!(
            height.is_finite() && height >= 0.,
            "height must be finite and nonnegative"
        );
        let extent = count as f32 * pitch;
        assert!(
            extent.is_finite(),
            "virtual list extent exceeds layout coordinates"
        );
        let offset = offset.clamp(0., (extent - height).max(0.));
        if count == 0 || height == 0. {
            return Self {
                indices: 0..0,
                extent,
                top: 0.,
                last_top: extent,
            };
        }
        // Half-open viewport. An item beginning exactly at the bottom is hidden.
        let first = (offset as f64 / pitch as f64).floor() as usize;
        let end = ((offset as f64 + height as f64) / pitch as f64).ceil() as usize;
        let indices = first.saturating_sub(overscan)..end.saturating_add(overscan).min(count);
        let top = (indices.start as f32 * pitch).min(offset);
        let last_top = (indices.end as f32 * pitch - height).max(offset);
        Self {
            indices,
            extent,
            top,
            last_top,
        }
    }
}

#[cfg(test)]
mod tests;
