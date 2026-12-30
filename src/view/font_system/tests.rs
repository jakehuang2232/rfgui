use super::*;
use std::sync::mpsc::channel;

/// Icon fonts are registered once, by the thread that shows the icon first.
#[test]
fn a_font_reaches_the_threads_that_already_used_text() {
    let (started, wait_for_start) = channel();
    let (registered, wait_for_font) = channel::<()>();
    let other = std::thread::spawn(move || {
        with_shared_parley_context(|_| ());
        started.send(()).unwrap();
        wait_for_font.recv().unwrap();
        with_shared_parley_context(|ctx| ctx.font.collection.family_id("Material Symbols Outlined"))
    });
    wait_for_start.recv().unwrap();
    register_font_bytes(include_bytes!(
        "../../../lib/rfgui-components/assets/MaterialSymbolsOutlined.ttf"
    ));
    registered.send(()).unwrap();
    assert!(other.join().unwrap().is_some());
}
