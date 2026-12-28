//! Turns the game into a scene: solids with a material, a light and a camera.
//! The floor lies at height 0, with the middle of the field at the origin.

use super::math::{Mat4, Vec3, look_at, multiply, normalize, orthographic, perspective, transform};
use super::rules::{self, BALL, BRICK, BRICK_HEIGHT, FIELD, Game, PADDLE, PADDLE_Y, Phase};

/// A box with round edges, up to a ball, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Solid {
    pub center: Vec3,
    /// Of the edges.
    pub radius: f32,
    pub half: Vec3,
    /// How much light of its own it gives off, on top of what falls on it.
    pub glow: f32,
    /// How far it is turned about x, y and z, in radians.
    pub turn: Vec3,
    pub _unused: f32,
    /// A linear color.
    pub color: Vec3,
    pub _unused_too: f32,
}

/// What all solids of a pass have in common.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Surroundings {
    /// From the world to the clip space of the camera and of the light.
    pub camera: Mat4,
    pub light: Mat4,
    pub eye: Vec3,
    /// Draws the scene upside down below the floor if this is -1.
    pub height_sign: f32,
    pub to_light: Vec3,
    pub _unused: f32,
    /// Where the ball is, and how bright.
    pub ball: [f32; 4],
}

pub struct Scene {
    /// The floor comes first.
    pub solids: Vec<Solid>,
    pub surroundings: Surroundings,
}

/// One color per row of bricks.
const ROWS: [Vec3; rules::ROWS] = [
    [0.9, 0.03, 0.16],
    [0.95, 0.17, 0.02],
    [0.9, 0.5, 0.03],
    [0.05, 0.65, 0.16],
    [0.02, 0.36, 0.9],
    [0.3, 0.07, 0.9],
];
const BALL_COLOR: Vec3 = [0.55, 0.9, 1.0];
const TO_LIGHT: Vec3 = [-0.55, 1.0, 0.4];
/// How tall the walls are, and half of how thick.
const WALL: (f32, f32) = (22.0, 6.0);

/// The camera above the player's side of the field.
pub struct Camera {
    matrix: Mat4,
    eye: Vec3,
}

impl Camera {
    /// `lean` moves it to the side, and `aspect` is the width of the picture
    /// for a height of 1.
    pub fn new(lean: f32, aspect: f32) -> Self {
        let place = |lean: f32| ([lean, 640.0, 430.0], [lean * 0.4, 0.0, 14.0]);
        // Opens just far enough for the walls and the paddle, seen from the
        // middle.
        let (eye, target) = place(0.0);
        let view = look_at(eye, target);
        let (x, z) = (FIELD.0 / 2.0 + WALL.1 * 2.0, FIELD.1 / 2.0);
        let corners = [[x, 0.0, z], [x, WALL.0, z], [x, 0.0, -z], [x, WALL.0, -z]];
        let mut slope = 0.0_f32;
        for [x, y, z] in corners {
            let [right, up, back, _] = transform(view, [x, y, z, 1.0]);
            slope = slope.max(up.abs() / -back).max(right / -back / aspect);
        }
        let slope = slope * 1.06;
        let (eye, target) = place(lean);
        let lens = perspective([slope * aspect, slope], 50.0, 3000.0);
        Self {
            matrix: multiply(lens, look_at(eye, target)),
            eye,
        }
    }

    /// Where on the field the paddle is when it shows at `across`, which goes
    /// from -1 to 1 over the picture.
    pub fn paddle_at(&self, across: f32) -> f32 {
        let row = |index: usize| {
            let [x, y, z, w] = self.matrix.map(|column| column[index]);
            (x, y * BALL + z * (PADDLE_Y - FIELD.1 / 2.0) + w)
        };
        let ((x, rest), (depth, depth_rest)) = (row(0), row(3));
        (across * depth_rest - rest) / (x - across * depth) + FIELD.0 / 2.0
    }
}

pub fn scene_of(game: &Game, camera: &Camera) -> Scene {
    let shake = (game.shake * 40.0).sin() * game.shake * 9.0;
    let on_field =
        |x: f32, height: f32, y: f32| [x - FIELD.0 / 2.0 + shake, height, y - FIELD.1 / 2.0];
    let solid = |center: Vec3, half: Vec3, radius: f32, color: Vec3, glow: f32| Solid {
        center,
        radius: radius.min(half[0]).min(half[1]).min(half[2]),
        half,
        glow,
        turn: [0.0; 3],
        _unused: 0.0,
        color,
        _unused_too: 0.0,
    };

    let floor = [0.012, 0.014, 0.035];
    let mut solids = vec![solid(
        [0.0, -5.0, 0.0],
        [1500.0, 5.0, 1500.0],
        0.0,
        floor,
        0.0,
    )];

    // Three walls with a tube of light on top of each.
    let (tall, thick) = WALL;
    let (width, depth) = FIELD;
    let side = [thick, tall / 2.0, depth / 2.0 + thick];
    let back = [width / 2.0, tall / 2.0, thick];
    let walls = [
        (on_field(-thick, tall / 2.0, depth / 2.0 - thick), side),
        (
            on_field(width + thick, tall / 2.0, depth / 2.0 - thick),
            side,
        ),
        (on_field(width / 2.0, tall / 2.0, -thick), back),
    ];
    for (center, half) in walls {
        solids.push(solid(center, half, 3.0, [0.06, 0.065, 0.12], 0.0));
        let tube = [center[0], tall, center[2]];
        let thin = [half[0].max(3.0), 1.6, half[2].max(3.0)];
        let thin = if half[0] < half[2] {
            [1.6, 1.6, thin[2] - 4.0]
        } else {
            [thin[0], 1.6, 1.6]
        };
        solids.push(solid(tube, thin, 1.6, [0.25, 0.2, 1.0], 2.6));
    }

    solids.extend(game.bricks.iter().map(|brick| {
        // A new wall falls into place, one brick after the other.
        let (x, y) = brick.center;
        let wait = (x / width + (rules::ROWS - brick.row) as f32) * 0.09;
        let left = (1.0 - (game.wall_age - wait) * 2.2).clamp(0.0, 1.0);
        let at = on_field(x, BRICK_HEIGHT + left * left * 420.0, y);
        let half = [BRICK.0, BRICK_HEIGHT, BRICK.1];
        solid(at, half, 2.6, ROWS[brick.row], 0.12)
    }));
    solids.extend(game.chunks.iter().map(|chunk| {
        let [x, height, y] = chunk.at;
        // The last moments make it smaller, and it cools down all the time.
        let size = (chunk.life * 3.0).min(1.0);
        let half = chunk.half.map(|half| half * size);
        Solid {
            turn: chunk.turn,
            ..solid(
                on_field(x, height, y),
                half,
                1.2,
                ROWS[chunk.row],
                chunk.life * 0.9,
            )
        }
    }));

    let paddle = [PADDLE.0, 7.0, PADDLE.1 + 1.0];
    let paddle_at = on_field(game.paddle, 8.0, PADDLE_Y);
    solids.push(solid(paddle_at, paddle, 6.0, [0.55, 0.6, 0.7], 0.0));
    let band = [PADDLE.0 * 0.72, 7.3, PADDLE.1 + 1.3];
    solids.push(solid(paddle_at, band, 6.0, [0.03, 0.75, 1.0], 1.0));

    let is_over = game.status.phase == Phase::Over;
    let ball = on_field(game.ball.0, BALL + 2.0, game.ball.1);
    if !is_over {
        let places = game.trail.len() as f32;
        solids.extend(game.trail.iter().enumerate().map(|(index, &(x, y))| {
            let age = (index as f32 + 1.0) / places;
            let half = [BALL * (0.15 + 0.65 * age); 3];
            let at = on_field(x, BALL + 2.0, y);
            solid(at, half, BALL, [0.04, 0.3, 0.9], 1.6 * age * age)
        }));
        solids.push(solid(ball, [BALL; 3], BALL, BALL_COLOR, 7.0));
    }

    let to_light = normalize(TO_LIGHT);
    let light = multiply(
        orthographic([450.0, 338.0], 100.0, 1500.0),
        look_at(to_light.map(|n| n * 800.0), [0.0; 3]),
    );
    Scene {
        solids,
        surroundings: Surroundings {
            camera: camera.matrix,
            light,
            eye: camera.eye,
            height_sign: 1.0,
            to_light,
            _unused: 0.0,
            ball: [
                ball[0],
                ball[1] + 6.0,
                ball[2],
                if is_over { 0.0 } else { 1.0 },
            ],
        },
    }
}
