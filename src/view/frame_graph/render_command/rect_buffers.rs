//! Memory of long rectangle arrays, kept from frame to frame.

use rustc_hash::FxHashMap;

use super::CommandList;
use crate::view::render_pass::draw_rect_pass::RunRect;

/// Shorter arrays are cheap to grow anew.
const MIN_BYTES: usize = 1024 * 1024;

/// The empty arrays of the last frame's lists, by the index of the list.
///
/// macOS leaves freed blocks of several megabytes resident, and growing an
/// array goes through many of them, which adds up to far more than the array.
#[derive(Default)]
pub(crate) struct RectBuffers(FxHashMap<usize, Vec<RunRect>>);

impl RectBuffers {
    pub(crate) fn take(&mut self, list: usize) -> Vec<RunRect> {
        self.0.remove(&list).unwrap_or_default()
    }

    /// Takes the arrays back once the lists are drawn. What this frame did not
    /// need is freed, unless it drew no rectangle at all: the next one that
    /// does is likely to need the same again.
    pub(crate) fn reclaim(&mut self, lists: &mut [CommandList]) {
        let is_used = lists.iter().any(|list| !list.rects.is_empty());
        if is_used {
            self.0.clear();
        }
        for (index, list) in lists.iter_mut().enumerate() {
            let mut rects = std::mem::take(&mut list.rects);
            let used = rects.len();
            rects.clear();
            if is_used && used < rects.capacity() / 4 {
                rects.shrink_to(used * 2);
            }
            if rects.capacity() * size_of::<RunRect>() >= MIN_BYTES {
                self.0.insert(index, rects);
            }
        }
    }
}
