//! Height of an unvisited row is implicit. Store only corrections to the
//! estimate, using a one-based Fenwick tree for prefix sums and inverse lookup.
use rustc_hash::FxHashMap;

#[derive(Debug, PartialEq)]
pub(super) struct Heights {
    pub count: usize,
    estimate: f64,
    corrections: FxHashMap<usize, f64>,
}

impl Heights {
    pub fn new(count: usize, estimate: f32) -> Self {
        Self {
            count,
            estimate: estimate.into(),
            corrections: FxHashMap::default(),
        }
    }

    /// Top of row i. The sentinel at count is the full content height.
    pub fn top(&self, mut i: usize) -> f64 {
        debug_assert!(i <= self.count);
        let mut sum = self.estimate * i as f64;
        while i > 0 {
            sum += self.corrections.get(&i).copied().unwrap_or_default();
            i &= i - 1;
        }
        sum
    }

    pub fn update(&mut self, index: usize, height: f32) {
        debug_assert!(index < self.count);
        let delta = f64::from(height) - (self.top(index + 1) - self.top(index));
        if delta == 0. {
            return;
        }
        let mut i = index + 1;
        while i <= self.count {
            let correction = self.corrections.entry(i).or_default();
            *correction += delta;
            if *correction == 0. {
                self.corrections.remove(&i);
            }
            let Some(next) = i.checked_add(i & i.wrapping_neg()) else {
                break;
            };
            i = next;
        }
    }

    /// Number of complete rows at or before y, including an exact boundary.
    pub fn index_at(&self, y: f64) -> usize {
        if self.count == 0 {
            return 0;
        }
        let mut step = 1usize << self.count.ilog2();
        let mut i = 0;
        let mut sum = 0.;
        while step > 0 {
            let next = i + step;
            if next <= self.count {
                let end = sum
                    + self.estimate * step as f64
                    + self.corrections.get(&next).copied().unwrap_or_default();
                if end <= y {
                    i = next;
                    sum = end;
                }
            }
            step >>= 1;
        }
        i
    }
}

#[cfg(test)]
mod tests;
