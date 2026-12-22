//! A transform or an opacity changes how something is drawn, and neither what
//! it is painted over nor what clips it.
use rfgui::style::{
    BorderRadius, ClipMode, Color, Length, Opacity, Position, ScrollDirection, Transform, Translate,
};
use rfgui::time::Instant;
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Viewport};

#[path = "../../lib/rfgui-components/tests/retained_controls/gpu.rs"]
mod gpu;

const SIZE: [u32; 2] = [200, 200];

/// Xorshift.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % limit
    }

    fn pixels(&mut self, from: u64, count: u64) -> f32 {
        (from + self.below(count)) as f32
    }
}

/// What the marked elements have that must not show.
#[derive(Clone, Copy, Debug)]
struct Group {
    fades: bool,
    moves: bool,
}

struct Item {
    at: [f32; 2],
    size: [f32; 2],
    /// Not of most, so that what is clipped does not hide below something.
    color: Option<Color>,
    clip: ClipMode,
    /// One of a few, so that several have the same.
    name: u64,
    /// The name of what it hangs from.
    anchor: Option<u64>,
    is_round: bool,
    scrolls: bool,
    /// Moves in every version of the tree.
    shift: Option<f32>,
    is_marked: bool,
    children: Vec<Item>,
}

impl Item {
    fn random(random: &mut Random, depth: usize) -> Self {
        let channel = |random: &mut Random| 60 + random.below(4) as u8 * 60;
        Self {
            at: [random.pixels(0, 60), random.pixels(0, 60)],
            size: [random.pixels(30, 60), random.pixels(30, 60)],
            color: (depth == 0 || random.below(3) == 0)
                .then(|| Color::rgb(channel(random), channel(random), channel(random))),
            clip: match random.below(5) {
                0 => ClipMode::Viewport,
                1 | 2 => ClipMode::AnchorParent,
                _ => ClipMode::Parent,
            },
            name: random.below(6),
            anchor: (random.below(3) == 0).then(|| random.below(6)),
            is_round: random.below(3) == 0,
            scrolls: random.below(6) == 0,
            shift: (random.below(4) == 0).then(|| random.pixels(0, 100) - 50.0),
            is_marked: random.below(2) == 0,
            children: match depth {
                0 => Vec::new(),
                _ => (0..1 + random.below(4) / 3)
                    .map(|_| Self::random(random, depth - 1))
                    .collect(),
            },
        }
    }

    fn element(&self, group: Group) -> RsxNode {
        let [fades, moves] = [group.fades, group.moves].map(|on| on && self.is_marked);
        let shift = self.shift.or(moves.then_some(0.0));
        let shift = shift.map(|shift| Translate::x(Length::px(shift)));
        let children: Vec<_> = self.children.iter().map(|it| it.element(group)).collect();
        let mut position = Position::absolute()
            .left(Length::px(self.at[0]))
            .top(Length::px(self.at[1]))
            .clip(self.clip);
        if let Some(anchor) = self.anchor {
            position = position.anchor(anchor.to_string());
        }
        rsx! {
            <Element anchor={self.name.to_string()} style={{
                position: position,
                border_radius: BorderRadius::uniform(Length::px(if self.is_round { 15.0 } else { 0.0 })),
                width: Length::px(self.size[0]),
                height: Length::px(self.size[1]),
                background: self.color.unwrap_or(Color::rgba(0, 0, 0, 0)),
                transform: shift.map_or_else(Transform::default, |shift| Transform::new([shift])),
                // Next to nothing, but enough for a target of its own.
                opacity: Opacity::new(if fades { 0.998 } else { 1.0 }),
                scroll_direction: if self.scrolls {
                    ScrollDirection::Vertical
                } else {
                    ScrollDirection::None
                },
            }}>
                {children}
            </Element>
        }
    }
}

#[test]
#[ignore = "requires native hardware graphics adapter"]
fn groups_change_neither_order_nor_clips() -> Result<(), String> {
    let gpu = gpu::Gpu::new()?;
    let render = |items: &[Item], fades: bool, moves: bool| {
        let group = Group { fades, moves };
        let children: Vec<_> = items.iter().map(|item| item.element(group)).collect();
        let tree = rsx! {
            <Element style={{
                width: Length::px(SIZE[0] as f32),
                height: Length::px(SIZE[1] as f32),
                background: Color::rgb(20, 20, 20),
            }}>
                {children}
            </Element>
        };
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let now = Instant::now();
        let mut viewport = Viewport::new();
        let frame = viewport.render_rsx_offscreen_for_test(&tree, device, queue, SIZE, 1.0, now)?;
        gpu.read(&frame.texture, SIZE)
    };
    let mut failures = Vec::new();
    for seed in 1..=300_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let items = [3, 0].map(|depth| Item::random(&mut random, depth));
        let expected = render(&items, false, false)?;
        for (fades, moves) in [(true, false), (false, true), (true, true)] {
            let pixels = render(&items, fades, moves)?;
            // A little is blending, and a few are edges.
            let pairs = std::iter::zip(pixels.chunks_exact(4), expected.chunks_exact(4));
            let differs =
                |(a, b): &(&[u8], &[u8])| std::iter::zip(*a, *b).any(|(a, b)| a.abs_diff(*b) > 8);
            let differing = pairs.filter(differs).count();
            if differing >= 12 {
                failures.push(format!(
                    "seed {seed} fades {fades} moves {moves}: {differing} pixels"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
