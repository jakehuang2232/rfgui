//! What an element does to the picture behind it.

use std::hash::{Hash, Hasher};

use super::{Angle, Interpolate, Length, NoPercent};

/// One effect on what is already drawn behind an element, for the `backdrop`
/// style.
///
/// A list of them applies in order:
///
/// ```
/// use rfgui::style::{Backdrop, Length};
///
/// let frosted = [
///     Backdrop::blur(Length::px(10.0)),
///     Backdrop::saturate(1.8),
/// ];
/// ```
///
/// This is not the material of a window on Windows, which `rfgui-platform`
/// also calls `Backdrop`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop(Step);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Blur(Length<NoPercent>),
    Brightness(f32),
    Contrast(f32),
    Saturate(f32),
    Glass(Glass),
}

impl Backdrop {
    /// Blurs what is behind the element. The same number blurs as much as in
    /// [`BoxShadow::blur`](super::BoxShadow::blur). A negative radius counts
    /// as zero, which leaves the picture as it is.
    ///
    /// Colors from outside the element, up to `radius` away, reach into its
    /// edge, as they do with frosted glass.
    pub const fn blur(radius: Length<NoPercent>) -> Self {
        Self(Step::Blur(radius))
    }

    /// Multiplies the colors: `0.0` is black, `1.0` changes nothing, and more
    /// is brighter. A negative amount counts as zero.
    pub const fn brightness(amount: f32) -> Self {
        Self(Step::Brightness(amount))
    }

    /// Moves the colors away from middle gray, or towards it: `0.0` is all
    /// gray, `1.0` changes nothing. A negative amount counts as zero.
    pub const fn contrast(amount: f32) -> Self {
        Self(Step::Contrast(amount))
    }

    /// Makes the colors more or less vivid: `0.0` is black and white, `1.0`
    /// changes nothing. A negative amount counts as zero.
    pub const fn saturate(amount: f32) -> Self {
        Self(Step::Saturate(amount))
    }

    /// Bends what is behind the element as a thick piece of glass with round
    /// edges does, and puts light on the edges.
    ///
    /// The other effects of the list come first, wherever this one is: a blur
    /// makes the glass frosted. A list has one glass, and the last one counts.
    ///
    /// ```
    /// use rfgui::style::{Backdrop, Glass, Length};
    ///
    /// let glass = [
    ///     Backdrop::blur(Length::px(2.0)),
    ///     Backdrop::glass(Glass::new().depth(Length::px(24.0)).dispersion(0.5)),
    /// ];
    /// ```
    pub const fn glass(glass: Glass) -> Self {
        Self(Step::Glass(glass))
    }

    /// The same effect, but it leaves the picture as it is.
    const fn without_effect(self) -> Self {
        Self(match self.0 {
            Step::Blur(_) => Step::Blur(Length::Zero),
            Step::Brightness(_) => Step::Brightness(1.0),
            Step::Contrast(_) => Step::Contrast(1.0),
            Step::Saturate(_) => Step::Saturate(1.0),
            Step::Glass(glass) => Step::Glass(glass.refraction(0.0).highlight(0.0)),
        })
    }

    /// `None` between different effects, which have nothing in between.
    fn between(self, to: Self, t: f32) -> Option<Self> {
        let mix = |from: f32, to: f32| f32::interpolate(&from.max(0.0), &to.max(0.0), t);
        Some(Self(match (self.0, to.0) {
            (Step::Blur(from), Step::Blur(to)) => Step::Blur(Length::interpolate(&from, &to, t)),
            (Step::Brightness(from), Step::Brightness(to)) => Step::Brightness(mix(from, to)),
            (Step::Contrast(from), Step::Contrast(to)) => Step::Contrast(mix(from, to)),
            (Step::Saturate(from), Step::Saturate(to)) => Step::Saturate(mix(from, to)),
            (Step::Glass(from), Step::Glass(to)) => Step::Glass(Glass {
                depth: Length::interpolate(&from.depth, &to.depth, t),
                refraction: mix(from.refraction, to.refraction),
                dispersion: mix(from.dispersion, to.dispersion),
                highlight: mix(from.highlight, to.highlight),
                light: Angle::interpolate(&from.light, &to.light, t),
            }),
            _ => return None,
        }))
    }

    /// The list on the way from one to the other. What only one of them has
    /// comes or goes by and by. `None` if they have different effects at the
    /// same place.
    pub(crate) fn blend(from: &[Self], to: &[Self], t: f32) -> Option<Vec<Self>> {
        let steps = (0..from.len().max(to.len())).map(|index| {
            let [from, to] = [from.get(index), to.get(index)].map(Option::<&Self>::copied);
            let from_or_none = from.or(to.map(Self::without_effect))?;
            let to_or_none = to.or(from.map(Self::without_effect))?;
            from_or_none.between(to_or_none, t)
        });
        steps.collect()
    }

    /// Whether the size of the window decides what it does.
    pub(crate) fn depends_on_viewport(self) -> bool {
        let (Step::Blur(length) | Step::Glass(Glass { depth: length, .. })) = self.0 else {
            return false;
        };
        length.resolve_without_percent_base(0.0, 0.0)
            != length.resolve_without_percent_base(100.0, 100.0)
    }
}

/// How the glass of [`Backdrop::glass`] looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    depth: Length<NoPercent>,
    refraction: f32,
    dispersion: f32,
    highlight: f32,
    light: Angle,
}

impl Default for Glass {
    fn default() -> Self {
        Self::new()
    }
}

impl Glass {
    /// Clear glass with a little color at its edges, lit from the top left.
    pub const fn new() -> Self {
        Self {
            depth: Length::Px(20.0),
            refraction: 1.0,
            dispersion: 0.2,
            highlight: 0.6,
            light: Angle::Deg(-45.0),
        }
    }

    /// How thick the glass is, which is also how far its round edge reaches
    /// into the element. Behind the flat part further inside, the picture
    /// stays as it is. More than half of the shorter side counts as that half.
    pub const fn depth(mut self, depth: Length<NoPercent>) -> Self {
        self.depth = depth;
        self
    }

    /// How much the edge bends the picture: `0.0` not at all, `1.0` as much as
    /// glass does. It never shows what is outside of the element. A negative
    /// amount counts as zero.
    pub const fn refraction(mut self, amount: f32) -> Self {
        self.refraction = amount;
        self
    }

    /// How far the colors come apart where the picture bends, from `0.0`, not
    /// at all, to `1.0`.
    pub const fn dispersion(mut self, amount: f32) -> Self {
        self.dispersion = amount;
        self
    }

    /// How bright the light on the edge is, from `0.0`, none, to `1.0`.
    pub const fn highlight(mut self, amount: f32) -> Self {
        self.highlight = amount;
        self
    }

    /// Where the light comes from: from above at 0 degrees, and from the
    /// right at 90. It stays there when a `transform` turns the element.
    pub const fn light(mut self, from: Angle) -> Self {
        self.light = from;
        self
    }
}

/// A [`Glass`] that shows. All of its numbers are finite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassLook {
    /// In logical pixels, above zero.
    pub(crate) depth: f32,
    pub(crate) refraction: f32,
    /// Up to 1, as is `highlight`.
    pub(crate) dispersion: f32,
    pub(crate) highlight: f32,
    /// Towards the light, on the screen.
    pub(crate) light: [f32; 2],
}

impl GlassLook {
    /// `None` if it leaves the picture as it is.
    fn of(glass: Glass, [width, height]: [f32; 2]) -> Option<Self> {
        let amount = |value: f32| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        let depth = amount(glass.depth.resolve_without_percent_base(width, height));
        let (sin, cos) = finite_radians(glass.light).sin_cos();
        let look = Self {
            depth,
            refraction: amount(glass.refraction),
            dispersion: amount(glass.dispersion).min(1.0),
            highlight: amount(glass.highlight).min(1.0),
            light: [sin, -cos],
        };
        (depth > 0.0 && (look.refraction > 0.0 || look.highlight > 0.0)).then_some(look)
    }
}

fn finite_radians(angle: Angle) -> f32 {
    let radians = angle.to_radians();
    if radians.is_finite() { radians } else { 0.0 }
}

/// Of colors encoded as sRGB: rows for red, green and blue. The last column
/// is added.
pub(crate) type ColorMatrix = [[f32; 4]; 3];

const UNCHANGED: ColorMatrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A blur, and the change of colors before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BackdropBlur {
    pub(crate) colors: Option<ColorMatrix>,
    /// In logical pixels.
    pub(crate) radius: f32,
}

/// A `backdrop` list with as few steps as give the same picture. All of its
/// numbers are finite.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BackdropLook {
    pub(crate) blurs: Vec<BackdropBlur>,
    /// After the last blur.
    pub(crate) colors: Option<ColorMatrix>,
    /// After everything else.
    pub(crate) glass: Option<GlassLook>,
}

impl Eq for BackdropLook {}

impl Hash for BackdropLook {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let colors = |colors: &Option<ColorMatrix>| colors.map(|rows| rows.map(bits));
        self.blurs.len().hash(state);
        for blur in &self.blurs {
            (colors(&blur.colors), blur.radius.to_bits()).hash(state);
        }
        colors(&self.colors).hash(state);
        let glass = self.glass.map(|glass| {
            let [x, y] = glass.light;
            let amounts = [
                glass.depth,
                glass.refraction,
                glass.dispersion,
                glass.highlight,
            ];
            (bits(amounts), bits([x, y]))
        });
        glass.hash(state);
    }
}

fn bits<const N: usize>(row: [f32; N]) -> [u32; N] {
    // Equal looks have equal hashes, whatever the sign of a zero.
    row.map(|value| (value + 0.0).to_bits())
}

impl BackdropLook {
    /// `None` if the list leaves the picture as it is.
    pub(crate) fn of(steps: &[Backdrop], [width, height]: [f32; 2]) -> Option<Self> {
        let mut blurs: Vec<BackdropBlur> = Vec::new();
        let mut colors = UNCHANGED;
        let mut glass = None;
        for Backdrop(step) in steps {
            match *step {
                Step::Blur(radius) => {
                    let radius = radius.resolve_without_percent_base(width, height);
                    if !(radius.is_finite() && radius > 0.0) {
                        continue;
                    }
                    let before = changed(std::mem::replace(&mut colors, UNCHANGED));
                    match blurs.last_mut() {
                        Some(last) if before.is_none() => {
                            last.radius = last.radius.hypot(radius).min(f32::MAX);
                        }
                        _ => blurs.push(BackdropBlur {
                            colors: before,
                            radius,
                        }),
                    }
                }
                Step::Brightness(amount) => {
                    if let Some(amount) = factor(amount) {
                        colors = then(colors, scaled(amount, 0.0));
                    }
                }
                Step::Contrast(amount) => {
                    if let Some(amount) = factor(amount) {
                        colors = then(colors, scaled(amount, 0.5 - 0.5 * amount));
                    }
                }
                Step::Saturate(amount) => {
                    if let Some(amount) = factor(amount) {
                        colors = then(colors, saturated(amount));
                    }
                }
                Step::Glass(it) => glass = GlassLook::of(it, [width, height]),
            }
        }
        let colors = changed(colors);
        let changes = !blurs.is_empty() || colors.is_some() || glass.is_some();
        changes.then_some(Self {
            blurs,
            colors,
            glass,
        })
    }
}

fn changed(colors: ColorMatrix) -> Option<ColorMatrix> {
    (colors != UNCHANGED).then_some(colors)
}

/// `None` for an amount that changes nothing.
fn factor(amount: f32) -> Option<f32> {
    (amount.is_finite() && amount != 1.0).then_some(amount.max(0.0))
}

fn scaled(by: f32, add: f32) -> ColorMatrix {
    [
        [by, 0.0, 0.0, add],
        [0.0, by, 0.0, add],
        [0.0, 0.0, by, add],
    ]
}

fn saturated(amount: f32) -> ColorMatrix {
    const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];
    let mut colors = scaled(amount, 0.0);
    for row in &mut colors {
        for (value, share) in row.iter_mut().zip(LUMINANCE) {
            *value += share * (1.0 - amount);
        }
    }
    colors
}

/// `first`, and `next` after it.
fn then(first: ColorMatrix, next: ColorMatrix) -> ColorMatrix {
    // Far more than any color needs, and far from overflowing.
    const LIMIT: f32 = 1.0e6;
    next.map(|row| {
        std::array::from_fn(|column| {
            let sum: f32 = (0..3).map(|k| row[k] * first[k][column]).sum();
            let sum = if column == 3 { sum + row[3] } else { sum };
            sum.clamp(-LIMIT, LIMIT)
        })
    })
}

#[cfg(test)]
mod tests;
