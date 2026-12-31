//! Hue, saturation and brightness, and where they are in the areas that mix
//! them. Points are relative to the center of the area, with y down.
use rfgui::style::{Color, ColorLike};

pub(super) type Point = [f32; 2];

/// What a picker holds. It says more than a color does: a gray has no hue,
/// and black no saturation either.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hsv {
    /// In degrees, from 0 up to 360.
    pub hue: f32,
    /// From 0 to 1, as is `value`.
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    /// Leaves out the alpha.
    pub fn of(color: Color) -> Self {
        let [r, g, b, _] = ColorLike::to_rgba_u8(&color).map(|channel| f32::from(channel) / 255.0);
        let value = r.max(g).max(b);
        let range = value - r.min(g).min(b);
        let sector = if range == 0.0 {
            0.0
        } else if value == r {
            (g - b) / range
        } else if value == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        Self {
            hue: (sector * 60.0).rem_euclid(360.0),
            saturation: if value == 0.0 { 0.0 } else { range / value },
            value,
        }
    }

    /// `self` while it still stands for `color`, or else what `color` is, with
    /// the parts of `self` that `color` does not tell.
    pub fn following(self, color: Color) -> Self {
        let [r, g, b, _] = ColorLike::to_rgba_u8(&color);
        let own = self.rgb().map(|channel| (channel * 255.0).round() as u8);
        if own == [r, g, b] {
            return self;
        }
        let mut next = Self::of(color);
        if next.saturation == 0.0 {
            next.hue = self.hue;
        }
        if next.value == 0.0 {
            next.saturation = self.saturation;
        }
        next
    }

    /// In sRGB, as it is encoded.
    pub fn rgb(self) -> [f32; 3] {
        [5.0, 3.0, 1.0].map(|offset: f32| {
            let at = (offset + self.hue / 60.0) % 6.0;
            let distance = at.min(4.0 - at).clamp(0.0, 1.0);
            self.value * (1.0 - self.saturation * distance)
        })
    }

    pub fn color(self, alpha: u8) -> Color {
        let [r, g, b] = self.rgb().map(|channel| (channel * 255.0).round() as u8);
        Color::rgba(r, g, b, alpha)
    }
}

impl Hsv {
    /// The hue alone, as bright as it gets.
    pub fn full(hue: f32) -> Self {
        Self {
            hue,
            saturation: 1.0,
            value: 1.0,
        }
    }

    /// The saturation and lightness of HSL, whose hue is the same.
    pub fn hsl(self) -> [f32; 2] {
        let lightness = self.value * (1.0 - self.saturation / 2.0);
        let room = lightness.min(1.0 - lightness);
        let saturation = if room > 0.0 {
            (self.value - lightness) / room
        } else {
            0.0
        };
        [saturation, lightness]
    }

    pub fn with_hsl(self, [saturation, lightness]: [f32; 2]) -> Self {
        let value = lightness + saturation * lightness.min(1.0 - lightness);
        Self {
            saturation: if value > 0.0 {
                2.0 * (1.0 - lightness / value)
            } else {
                self.saturation
            },
            value,
            ..self
        }
    }

    pub fn turned(self, by: f32) -> Self {
        Self {
            hue: (self.hue + by).rem_euclid(360.0),
            ..self
        }
    }

    pub fn mixed(self, saturation: f32, value: f32) -> Self {
        Self {
            saturation: (self.saturation + saturation).clamp(0.0, 1.0),
            value: (self.value + value).clamp(0.0, 1.0),
            ..self
        }
    }
}

/// The hue in this direction. Red is at the top, and yellow to its right.
pub(super) fn hue_at([x, y]: Point) -> f32 {
    x.atan2(-y).to_degrees().rem_euclid(360.0)
}

/// Where `hue` is on a circle.
pub(super) fn on_circle(hue: f32, radius: f32) -> Point {
    let (sin, cos) = hue.to_radians().sin_cos();
    [sin * radius, -cos * radius]
}

/// Where the hue is mixed with black and white.
#[derive(Clone, Copy)]
pub(super) enum Area {
    Triangle(Triangle),
    Rectangle(Rectangle),
}

impl Area {
    /// Whether `point` is in the area or at most this far from it.
    pub fn contains(self, point: Point, margin: f32) -> bool {
        match self {
            Self::Triangle(triangle) => triangle.contains(point, margin),
            Self::Rectangle(Rectangle { size, .. }) => {
                (0..2).all(|axis| point[axis].abs() <= size[axis] / 2.0 + margin)
            }
        }
    }

    pub fn position(self, color: Hsv) -> Point {
        match self {
            Self::Triangle(triangle) => triangle.position(color),
            Self::Rectangle(rectangle) => rectangle.position(color),
        }
    }

    /// `color` with the saturation and value of the nearest place in the area.
    pub fn pick(self, point: Point, color: Hsv) -> Hsv {
        match self {
            Self::Triangle(triangle) => triangle.pick(point, color),
            Self::Rectangle(rectangle) => rectangle.pick(point, color),
        }
    }
}

/// The saturation goes up to the right, and the brightness to the top.
#[derive(Clone, Copy)]
pub(super) struct Rectangle {
    pub size: [f32; 2],
    /// Shows the same as the place next to it, so that a handle on an edge
    /// stays inside.
    pub margin: f32,
}

impl Rectangle {
    fn position(self, color: Hsv) -> Point {
        let [width, height] = self.size.map(|side| side - self.margin * 2.0);
        [
            (color.saturation - 0.5) * width,
            (0.5 - color.value) * height,
        ]
    }

    fn pick(self, [x, y]: Point, color: Hsv) -> Hsv {
        let [width, height] = self.size.map(|side| side - self.margin * 2.0);
        Hsv {
            saturation: (x / width + 0.5).clamp(0.0, 1.0),
            value: (0.5 - y / height).clamp(0.0, 1.0),
            ..color
        }
    }
}

/// The triangle in the ring. One corner is the full color and points to its
/// hue. The next ones are black and white. What is between them is the mix.
#[derive(Clone, Copy)]
pub(super) struct Triangle {
    pub hue: f32,
    /// From the center to a corner.
    pub radius: f32,
}

impl Triangle {
    /// Full color, black and white.
    fn corners(self) -> [Point; 3] {
        [0.0, 120.0, 240.0].map(|turn| on_circle(self.hue + turn, self.radius))
    }

    /// How much of each corner is in the color at `point`: 1 altogether, and
    /// below 0 on the other side of the edge across from the corner.
    fn weights(self, [x, y]: Point) -> [f32; 3] {
        let square = self.radius * self.radius;
        (self.corners()).map(|[cx, cy]| (1.0 + 2.0 * (x * cx + y * cy) / square) / 3.0)
    }

    /// Whether `point` is in the triangle or at most this far from an edge.
    pub fn contains(self, point: Point, margin: f32) -> bool {
        let height = self.radius * 1.5;
        (self.weights(point))
            .iter()
            .all(|weight| weight * height >= -margin)
    }

    pub fn position(self, color: Hsv) -> Point {
        let white = color.value * (1.0 - color.saturation);
        let weights = [color.value - white, 1.0 - color.value, white];
        self.mix(weights)
    }

    fn mix(self, weights: [f32; 3]) -> Point {
        let corners = self.corners();
        [0, 1].map(|axis| (0..3).map(|i| corners[i][axis] * weights[i]).sum())
    }

    /// `color` with the saturation and value of the nearest place in the
    /// triangle.
    pub fn pick(self, point: Point, color: Hsv) -> Hsv {
        let [full, _, white] = self.nearest(point);
        let value = (full + white).min(1.0);
        let saturation = if value > 0.0 {
            full / value
        } else {
            color.saturation
        };
        Hsv {
            saturation,
            value,
            ..color
        }
    }

    fn nearest(self, point: Point) -> [f32; 3] {
        let weights = self.weights(point);
        if weights.iter().all(|&weight| weight >= 0.0) {
            return weights;
        }
        let corners = self.corners();
        let on_edges = [(0, 1), (1, 2), (2, 0)].map(|(from, to)| {
            let along = [0, 1].map(|axis| corners[to][axis] - corners[from][axis]);
            let offset = [0, 1].map(|axis| point[axis] - corners[from][axis]);
            let share = dot(offset, along) / dot(along, along);
            let mut weights = [0.0; 3];
            weights[to] = share.clamp(0.0, 1.0);
            weights[from] = 1.0 - weights[to];
            weights
        });
        let distance = |weights: &[f32; 3]| {
            let at = self.mix(*weights);
            let offset = [0, 1].map(|axis| at[axis] - point[axis]);
            dot(offset, offset)
        };
        let nearest = on_edges
            .into_iter()
            .min_by(|a, b| distance(a).total_cmp(&distance(b)));
        nearest.unwrap_or([0.0, 1.0, 0.0])
    }
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[cfg(test)]
mod tests;
