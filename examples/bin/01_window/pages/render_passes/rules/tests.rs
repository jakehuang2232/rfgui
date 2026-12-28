use super::*;

/// Keeps the paddle under the ball while `follows`, and stops at a new phase.
fn play_on(game: &mut Game, follows: bool) {
    game.launch();
    for frame in 0..60 * 600 {
        let x = if follows { game.ball.0 } else { PADDLE.0 };
        // A new place on the paddle each time, so that the ball gets around.
        game.move_paddle(x + (frame as f32 * 0.37).sin() * 36.0);
        game.advance(1.0 / 60.0);
        let (x, y) = game.ball;
        assert!((-1.0..=FIELD.0 + 1.0).contains(&x) && y > -1.0, "{x}, {y}");
        if game.status.phase != Phase::Playing {
            return;
        }
    }
    panic!("the ball never ended: {:?}", game.status);
}

#[test]
fn a_cleared_wall_leads_to_the_next_level() {
    let mut game = Game::new();
    game.play();
    while game.status.level == 1 {
        assert_eq!(game.status.phase, Phase::Serving);
        play_on(&mut game, true);
    }
    // Ten bricks in each of the six rows, worth 60 down to 10.
    assert_eq!(game.status.score, 2100);
    assert_eq!(game.bricks.len(), 60);
}

#[test]
fn a_game_ends_with_the_last_ball_and_comes_to_rest() {
    let mut game = Game::new();
    game.play();
    for lives in [2, 1, 0] {
        game.move_paddle(FIELD.0);
        game.launch();
        play_on(&mut game, false);
        assert_eq!(game.status.lives, lives);
    }
    assert_eq!(game.status.phase, Phase::Over);
    game.advance(2.0);
    assert!(!game.is_moving(), "nothing is left to draw");
}
