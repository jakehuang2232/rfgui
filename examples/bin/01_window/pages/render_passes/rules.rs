//! The game without any drawing: a ball, a paddle and a wall of bricks, on a
//! field of a fixed size with y pointing at the player. Only the pieces of
//! broken bricks leave the floor.

pub const FIELD: (f32, f32) = (660.0, 400.0);
pub const BALL: f32 = 6.0;
/// Half the size of the paddle and of a brick.
pub const PADDLE: (f32, f32) = (48.0, 5.0);
pub const PADDLE_Y: f32 = 372.0;
pub const BRICK: (f32, f32) = (28.0, 8.0);
/// Half of how tall a brick is.
pub const BRICK_HEIGHT: f32 = 9.0;
pub const ROWS: usize = 6;
const COLUMNS: usize = 10;
const LIVES: u32 = 3;
const TRAIL: usize = 14;
/// Short enough that the ball never skips over anything.
const STEP: f32 = 1.0 / 240.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// Nobody has pressed Play yet.
    Title,
    /// The ball sits on the paddle until a click sends it off.
    Serving,
    Playing,
    Over,
}

/// What is shown beside the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub is_paused: bool,
    pub score: u32,
    pub lives: u32,
    pub level: u32,
}

pub struct Brick {
    pub center: (f32, f32),
    pub row: usize,
}

/// A piece of a broken brick. It tumbles through the air and over the floor.
pub struct Chunk {
    /// Across the field, above the floor, and down the field.
    pub at: [f32; 3],
    velocity: [f32; 3],
    pub half: [f32; 3],
    /// How far it has turned about each axis, in radians, and how fast.
    pub turn: [f32; 3],
    spin: [f32; 3],
    pub row: usize,
    /// In seconds.
    pub life: f32,
}

pub struct Game {
    pub status: Status,
    pub paddle: f32,
    pub ball: (f32, f32),
    direction: (f32, f32),
    speed: f32,
    pub bricks: Vec<Brick>,
    /// Seconds since the wall was put up.
    pub wall_age: f32,
    pub chunks: Vec<Chunk>,
    /// Where the ball was, the latest place last.
    pub trail: Vec<(f32, f32)>,
    /// How much of a lost ball still shakes the picture, from 1 down to 0.
    pub shake: f32,
    random: u32,
}

impl Game {
    pub fn new() -> Self {
        let mut game = Self {
            status: Status {
                phase: Phase::Title,
                is_paused: false,
                score: 0,
                lives: LIVES,
                level: 1,
            },
            paddle: FIELD.0 / 2.0,
            ball: (0.0, 0.0),
            direction: (0.0, -1.0),
            speed: 0.0,
            bricks: wall(),
            wall_age: f32::MAX,
            chunks: Vec::new(),
            trail: Vec::new(),
            shake: 0.0,
            random: 0x9e37_79b9,
        };
        game.serve();
        game
    }

    /// Starts over.
    pub fn play(&mut self) {
        *self = Self::new();
        self.status.phase = Phase::Serving;
        self.wall_age = 0.0;
    }

    pub fn toggle_pause(&mut self) {
        self.status.is_paused = !self.status.is_paused;
    }

    /// Whether the next frame looks different without any input.
    pub fn is_moving(&self) -> bool {
        let is_running = matches!(self.status.phase, Phase::Serving | Phase::Playing);
        !self.status.is_paused && (is_running || !self.chunks.is_empty() || self.shake > 0.0)
    }

    pub fn move_paddle(&mut self, x: f32) {
        if self.is_moving() {
            self.paddle = x.clamp(PADDLE.0, FIELD.0 - PADDLE.0);
        }
    }

    /// Sends the ball off, to the side of the field with more room.
    pub fn launch(&mut self) {
        if self.status.phase == Phase::Serving && !self.status.is_paused {
            let side = if self.paddle < FIELD.0 / 2.0 {
                0.5
            } else {
                -0.5
            };
            self.head(side, -1.0);
            self.status.phase = Phase::Playing;
        }
    }

    pub fn advance(&mut self, seconds: f32) {
        if !self.is_moving() {
            return;
        }
        let mut left = seconds;
        while left > 0.0 {
            let step = left.min(STEP);
            left -= step;
            match self.status.phase {
                Phase::Serving => self.hold_ball(),
                Phase::Playing => self.move_ball(step),
                Phase::Title | Phase::Over => {}
            }
        }
        if self.status.phase == Phase::Playing {
            self.trail.push(self.ball);
            let extra = self.trail.len().saturating_sub(TRAIL);
            self.trail.drain(..extra);
        }
        self.shake = (self.shake - seconds * 2.5).max(0.0);
        self.wall_age += seconds;
        for chunk in &mut self.chunks {
            chunk.tumble(seconds);
        }
        self.chunks.retain(|chunk| chunk.life > 0.0);
    }

    fn serve(&mut self) {
        self.speed = 290.0 + 35.0 * (self.status.level - 1) as f32;
        self.trail.clear();
        self.hold_ball();
    }

    fn hold_ball(&mut self) {
        self.ball = (self.paddle, PADDLE_Y - PADDLE.1 - BALL);
    }

    /// Turns the ball, but never so flat that it takes forever to come back.
    fn head(&mut self, x: f32, y: f32) {
        let length = x.hypot(y).max(f32::EPSILON);
        let up = (y.abs() / length).clamp(0.35, 1.0);
        let across = (1.0 - up * up).sqrt();
        self.direction = (across.copysign(x), up.copysign(y));
    }

    fn move_ball(&mut self, seconds: f32) {
        let (mut x, mut y) = self.direction;
        self.ball.0 += x * self.speed * seconds;
        self.ball.1 += y * self.speed * seconds;
        if self.ball.0 < BALL {
            x = x.abs();
        } else if self.ball.0 > FIELD.0 - BALL {
            x = -x.abs();
        }
        if self.ball.1 < BALL {
            y = y.abs();
        }
        self.direction = (x, y);

        if y > 0.0 && self.ball.1 < PADDLE_Y {
            let hit = overlap(self.ball, (self.paddle, PADDLE_Y), PADDLE);
            if hit.is_some() {
                // The place it lands on decides where it goes.
                self.head((self.ball.0 - self.paddle) / PADDLE.0 * 1.2, -1.0);
                return;
            }
        }
        if self.ball.1 > FIELD.1 + BALL {
            return self.lose_ball();
        }
        let hit = (self.bricks.iter().enumerate())
            .find_map(|(index, brick)| Some((index, overlap(self.ball, brick.center, BRICK)?)));
        if let Some((index, away)) = hit {
            self.break_brick(index, away);
        }
    }

    fn break_brick(&mut self, index: usize, away: (f32, f32)) {
        let brick = self.bricks.swap_remove(index);
        let (x, y) = self.direction;
        // Back to the side it came from.
        if away.0.abs() > away.1.abs() {
            self.head(x.abs().copysign(away.0), y);
        } else {
            self.head(x, y.abs().copysign(away.1));
        }
        self.speed = (self.speed + 3.0).min(560.0);
        // The rows further up are worth more.
        self.status.score += 10 * (ROWS - brick.row) as u32;
        self.shatter(brick, (x, y));
        if self.bricks.is_empty() {
            self.status.level += 1;
            self.status.phase = Phase::Serving;
            self.bricks = wall();
            self.wall_age = 0.0;
            self.serve();
        }
    }

    /// Leaves the pieces of `brick`, which the ball hit while going `along`.
    fn shatter(&mut self, brick: Brick, along: (f32, f32)) {
        const PIECES: [usize; 3] = [4, 2, 2];
        let whole = [BRICK.0, BRICK_HEIGHT, BRICK.1];
        let half = [0, 1, 2].map(|axis| whole[axis] / PIECES[axis] as f32);
        for index in 0..PIECES.iter().product() {
            let place = [
                index % PIECES[0],
                index / PIECES[0] % PIECES[1],
                index / PIECES[0] / PIECES[1],
            ];
            // From the middle of the brick, where the outermost pieces are at
            // about 1.
            let from =
                [0, 1, 2].map(|axis| (place[axis] as f32 * 2.0 + 1.0) / PIECES[axis] as f32 - 1.0);
            let [a, b, c, d, e, f] = [(); 6].map(|()| self.random() * 2.0 - 1.0);
            self.chunks.push(Chunk {
                at: [
                    brick.center.0 + from[0] * whole[0],
                    BRICK_HEIGHT + from[1] * whole[1],
                    brick.center.1 + from[2] * whole[2],
                ],
                velocity: [
                    along.0 * 130.0 + from[0] * 90.0 + a * 50.0,
                    170.0 + from[1] * 70.0 + b * 80.0,
                    along.1 * 130.0 + from[2] * 60.0 + c * 50.0,
                ],
                half: half.map(|size| size * 0.9),
                turn: [0.0; 3],
                spin: [d * 9.0, e * 9.0, f * 9.0],
                row: brick.row,
                life: 1.5 + 0.4 * a,
            });
        }
    }

    fn lose_ball(&mut self) {
        self.shake = 1.0;
        self.status.lives -= 1;
        self.status.phase = if self.status.lives == 0 {
            Phase::Over
        } else {
            Phase::Serving
        };
        self.serve();
    }

    /// From 0 to 1.
    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) as f32 / (1 << 24) as f32
    }
}

impl Chunk {
    fn tumble(&mut self, seconds: f32) {
        self.life -= seconds;
        self.velocity[1] -= 700.0 * seconds;
        for axis in 0..3 {
            self.at[axis] += self.velocity[axis] * seconds;
            self.turn[axis] += self.spin[axis] * seconds;
        }
        let rest = self.half[1];
        if self.at[1] < rest {
            self.at[1] = rest;
            self.velocity[1] = self.velocity[1].abs() * 0.45;
            for axis in [0, 2] {
                self.velocity[axis] *= 0.7;
            }
            self.spin = self.spin.map(|speed| speed * 0.6);
        }
    }
}

fn wall() -> Vec<Brick> {
    let gap = (FIELD.0 - COLUMNS as f32 * BRICK.0 * 2.0) / (COLUMNS as f32 + 1.0);
    let place = |index: usize| {
        let (row, column) = (index / COLUMNS, index % COLUMNS);
        Brick {
            center: (
                gap + BRICK.0 + column as f32 * (BRICK.0 * 2.0 + gap),
                48.0 + row as f32 * (BRICK.1 * 2.0 + gap),
            ),
            row,
        }
    };
    (0..ROWS * COLUMNS).map(place).collect()
}

/// The way from the nearest point of a box to the ball, if they touch.
fn overlap(ball: (f32, f32), center: (f32, f32), half: (f32, f32)) -> Option<(f32, f32)> {
    let from_center = (ball.0 - center.0, ball.1 - center.1);
    let away = (
        from_center.0 - from_center.0.clamp(-half.0, half.0),
        from_center.1 - from_center.1.clamp(-half.1, half.1),
    );
    if away.0.hypot(away.1) > BALL {
        return None;
    }
    // Inside the box, the nearest side counts.
    if away == (0.0, 0.0) {
        let depth = (half.0 - from_center.0.abs(), half.1 - from_center.1.abs());
        return Some(if depth.0 < depth.1 {
            (from_center.0, 0.0)
        } else {
            (0.0, from_center.1)
        });
    }
    Some(away)
}

#[cfg(test)]
mod tests;
