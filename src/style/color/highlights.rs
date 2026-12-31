//! Parts of a picture that are brighter than white. Linear sRGB in which white
//! is 1 stands for them with larger numbers.

/// From linear sRGB to linear BT.2020, which has every color that a picture is
/// likely to have. There, no color is above 1 without being brighter than
/// white. In sRGB, the red of Display P3 is.
const SRGB_TO_BT2020: [[f32; 3]; 3] = [
    // `texture_composite.wgsl` has the same numbers.
    [0.627_404, 0.329_283, 0.043_313],
    [0.069_097, 0.919_541, 0.011_362],
    [0.016_391, 0.088_013, 0.895_595],
];

/// How many times as bright as white a color is, by its strongest part.
pub(crate) fn brightness([r, g, b]: [f32; 3]) -> f32 {
    let parts = SRGB_TO_BT2020.map(|row| row[0] * r + row[1] * g + row[2] * b);
    parts.into_iter().fold(0.0, f32::max)
}

/// Fits what is brighter than `limit` under it, without cutting it off: up to
/// half of the limit everything stays as it is, and above that the steps get
/// smaller, so that the brightest part of the picture reaches the limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Highlights {
    pub limit: f32,
    /// How close the picture comes to not needing this: 1 if it is only as
    /// bright as the limit, and close to 0 if it is much brighter.
    pub closeness: f32,
}

impl Highlights {
    /// `None` if a picture whose brightest part is `peak` has nothing to fit.
    pub(crate) fn new(peak: f32, limit: f32) -> Option<Self> {
        let knee = limit * 0.5;
        let over = (peak - knee) / (limit - knee);
        (peak > limit).then(|| Self {
            limit,
            closeness: over.powi(-2),
        })
    }

    /// Leaves everything up to `limit` as it is, and cuts off the rest.
    pub(crate) fn cut(limit: f32) -> Option<Self> {
        limit.is_finite().then_some(Self {
            limit,
            closeness: 1.0,
        })
    }

    #[cfg(any(feature = "image-codecs", test))]
    pub(crate) fn fit(self, color: [f32; 3]) -> [f32; 3] {
        // `texture_composite.wgsl` does the same.
        let brightness = brightness(color);
        let knee = self.limit * 0.5;
        if brightness <= knee {
            return color;
        }
        let over = (brightness - knee) / (self.limit - knee);
        let fitted = over * (1.0 + over * self.closeness) / (1.0 + over);
        let fitted = (knee + (self.limit - knee) * fitted).min(self.limit);
        color.map(|part| part * fitted / brightness)
    }
}

#[cfg(test)]
mod tests;
