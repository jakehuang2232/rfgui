use super::driver::Driver;
use crate::Window;
use rfgui::platform::{PlatformPointerButton, PlatformPointerEventKind as Kind, RecordingPlatform};
use rfgui::style::{Cursor, Length};
use rfgui::ui::rsx;
use rfgui::view::Element;

#[test]
fn the_cursor_follows_the_edge_of_a_window() {
    let mut page = Driver::new(|_| {
        || {
            rsx! {
                <Element style={{ width: Length::px(400.0), height: Length::px(300.0) }}>
                    <Window title="Notes" width=260.0 height=180.0 position={(20.0, 20.0)} />
                </Element>
            }
        }
    });
    let mut cursors_after = |kind| {
        page.pointer(kind);
        std::mem::take(
            &mut page
                .view
                .platform_mut::<RecordingPlatform>()
                .unwrap()
                .cursors,
        )
    };
    let (edge, inside) = (
        Kind::Move { x: 279., y: 100. },
        Kind::Move { x: 90., y: 100. },
    );
    cursors_after(inside);
    assert_eq!(cursors_after(edge), [Cursor::EwResize]);
    assert_eq!(cursors_after(inside), [Cursor::Default]);

    // While the edge is dragged the cursor stays, wherever the pointer is.
    cursors_after(edge);
    assert_eq!(cursors_after(Kind::Down(PlatformPointerButton::Left)), []);
    assert_eq!(cursors_after(Kind::Move { x: 319., y: 100. }), []);
    assert_eq!(cursors_after(Kind::Up(PlatformPointerButton::Left)), []);
    assert_eq!(cursors_after(inside), [Cursor::Default]);
}
