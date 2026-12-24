use super::*;
use crate::ui::RsxNode;
use crate::view::viewport::{Viewport, ViewportControl};

struct DummyApp {
    frames: u32,
}

impl App for DummyApp {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        self.frames += 1;
        RsxNode::text("")
    }

    fn on_event(&mut self, _event: &AppEvent, _ctx: &mut AppContext<'_>) {}
}

#[test]
fn dummy_app_builds_against_live_context() {
    let mut viewport = Viewport::new();
    let mut app = DummyApp { frames: 0 };

    let mut ctx = AppContext {
        viewport: ViewportControl::new(&mut viewport),
    };
    let _ = app.build(&mut ctx);
    assert_eq!(app.frames, 1);
}
