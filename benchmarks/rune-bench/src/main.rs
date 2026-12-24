//! Rune implementation of the cross-framework benchmark scenarios.

mod scenes;

use bench_harness::{WINDOW_HEIGHT, WINDOW_WIDTH};
use rune::{App, AppSpec};
use scenes::State;

fn main() {
    let config = bench_harness::init("rune");
    #[cfg(target_os = "macos")]
    rune::prewarm_gpu();

    let idle = config.scenario == "idle";
    let mut spec = AppSpec::without_init("bench-rune", (WINDOW_WIDTH, WINDOW_HEIGHT), scenes::view);
    if !idle {
        spec.poll = Some(scenes::poll);
    }
    let state = State::new(config, || bench_harness::tick().frame);
    // Rune reads flags of its own, such as `--snap`: they follow a `--`.
    let rune_flags = std::env::args().skip_while(|arg| arg != "--").skip(1);
    let mut app = App::new(spec).with_state(state).args(rune_flags);
    if idle {
        // Count the frames Rune draws without asking for any.
        app = app.on_frame_drawn(|_| {
            bench_harness::tick();
        });
    }
    app.run();
}
