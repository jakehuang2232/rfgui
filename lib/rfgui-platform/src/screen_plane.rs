//! The plane that all screens lie in. The system counts it in physical pixels,
//! while the engine wants logical ones, and each screen has its own scale.
use rfgui::ui::Rect;

/// In physical pixels, as the system places it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    fn right(self) -> i32 {
        self.x + self.width as i32
    }

    fn bottom(self) -> i32 {
        self.y + self.height as i32
    }

    fn size(self) -> (f64, f64) {
        (self.width.into(), self.height.into())
    }

    /// Where a window of this size has its corner when it is in the middle.
    pub(crate) fn centered(self, (width, height): (u32, u32)) -> (i32, i32) {
        let middle = |start: i32, all: u32, own: u32| start + (all as i32 - own as i32) / 2;
        (
            middle(self.x, self.width, width),
            middle(self.y, self.height, height),
        )
    }
}

struct Placed {
    area: Area,
    scale: f64,
    /// In logical pixels.
    corner: (f64, f64),
}

impl Placed {
    fn logical_size(&self) -> (f64, f64) {
        let (width, height) = self.area.size();
        (width / self.scale, height / self.scale)
    }

    fn to_logical(&self, (x, y): (i32, i32)) -> (f64, f64) {
        (
            self.corner.0 + f64::from(x - self.area.x) / self.scale,
            self.corner.1 + f64::from(y - self.area.y) / self.scale,
        )
    }

    /// The corner of a screen that is next to this one. They stay next to each
    /// other, and what is level between them stays level.
    fn neighbor(&self, area: Area, scale: f64) -> Option<(f64, f64)> {
        let (width, height) = area.size();
        let (own_width, own_height) = self.logical_size();
        let own = self.area;
        // The part before this screen lies on the other, and so has its scale.
        let along = |offset: i32| f64::from(offset) / if offset < 0 { scale } else { self.scale };
        let beside = area.y < own.bottom() && own.y < area.bottom();
        let above_or_below = area.x < own.right() && own.x < area.right();
        let (dx, dy) = if beside && area.x == own.right() {
            (own_width, along(area.y - own.y))
        } else if beside && area.right() == own.x {
            (-width / scale, along(area.y - own.y))
        } else if above_or_below && area.y == own.bottom() {
            (along(area.x - own.x), own_height)
        } else if above_or_below && area.bottom() == own.y {
            (along(area.x - own.x), -height / scale)
        } else {
            return None;
        };
        Some((self.corner.0 + dx, self.corner.1 + dy))
    }
}

#[derive(Default)]
pub(crate) struct Plane(Vec<Placed>);

impl Plane {
    /// The main screen comes first.
    pub(crate) fn new(screens: impl IntoIterator<Item = (Area, f64)>) -> Self {
        let mut waiting: Vec<_> = screens.into_iter().collect();
        let mut placed: Vec<Placed> = Vec::new();
        while !waiting.is_empty() {
            let next = waiting
                .iter()
                .enumerate()
                .find_map(|(index, &(area, scale))| {
                    let corner = (placed.iter()).find_map(|other| other.neighbor(area, scale))?;
                    Some((index, corner))
                });
            // One that touches no other has no right place.
            let (index, corner) = next.unwrap_or_else(|| {
                let (area, _) = waiting[0];
                let corner = (placed.first()).map(|main| main.to_logical((area.x, area.y)));
                (0, corner.unwrap_or_default())
            });
            let (area, scale) = waiting.remove(index);
            placed.push(Placed {
                area,
                scale,
                corner,
            });
        }
        Self(placed)
    }

    /// The screen with this point, or the nearest one.
    fn screen(&self, distance: impl Fn(&Placed) -> f64) -> Option<&Placed> {
        (self.0.iter()).min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    pub(crate) fn to_logical(&self, point: (i32, i32)) -> (i32, i32) {
        let (x, y) = (point.0.into(), point.1.into());
        let screen = self.screen(|screen| {
            let area = screen.area;
            let corner = (area.x.into(), area.y.into());
            distance((x, y), corner, area.size())
        });
        let (x, y) = screen.map_or((x, y), |screen| screen.to_logical(point));
        (x.round() as i32, y.round() as i32)
    }

    pub(crate) fn to_physical(&self, point: (i32, i32)) -> (i32, i32) {
        let (x, y) = (point.0.into(), point.1.into());
        let screen = self.screen(|screen| distance((x, y), screen.corner, screen.logical_size()));
        let Some(screen) = screen else { return point };
        let from = |at: f64, corner: f64, start: i32| {
            start + ((at - corner) * screen.scale).round() as i32
        };
        (
            from(x, screen.corner.0, screen.area.x),
            from(y, screen.corner.1, screen.area.y),
        )
    }

    /// A part of the screen that is at `screen`, in logical pixels.
    pub(crate) fn part(&self, screen: Area, part: Area) -> Rect {
        let Some(screen) = self.0.iter().find(|placed| placed.area == screen) else {
            return Rect::default();
        };
        let (x, y) = screen.to_logical((part.x, part.y));
        let (width, height) = part.size();
        let [x, y, width, height] =
            [x, y, width / screen.scale, height / screen.scale].map(|length| length as f32);
        Rect::new(x, y, width, height)
    }
}

/// From a point to a rectangle, squared. Zero inside.
fn distance((x, y): (f64, f64), corner: (f64, f64), size: (f64, f64)) -> f64 {
    let outside = |at: f64, start: f64, length: f64| {
        // The far edge belongs to the next screen.
        let end = start + length - 0.5;
        (start - at).max(at - end).max(0.)
    };
    outside(x, corner.0, size.0).powi(2) + outside(y, corner.1, size.1).powi(2)
}

#[cfg(test)]
mod tests;
