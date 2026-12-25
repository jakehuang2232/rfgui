use crate::{Button, TitleBar};
use rfgui::app::{App, AppContext};
use rfgui::platform::{
    PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind as Kind, PointerType,
    RecordingPlatform, WindowCommand,
};
use rfgui::style::{Layout, Length};
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::{Element, Text, Viewport};

/// A bar with a title of 100 pixels, followed by a button.
struct Page;

impl App for Page {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        rsx! {
            <TitleBar style={{
                width: Length::px(300.), height: Length::px(40.), layout: Layout::flow().row(),
            }}>
                <Element style={{ width: Length::px(100.), height: Length::px(40.) }}>
                    <Text>"Title"</Text>
                </Element>
                <Button>"Menu"</Button>
            </TitleBar>
        }
    }
}

#[test]
fn title_bar_moves_and_zooms_the_window_but_leaves_controls_alone() {
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    view.set_size(300, 200);
    view.set_app(Box::new(Page));
    view.render_frame();
    view.layout_for_test();
    let mut commands = |x: f32, kinds: &[Kind]| {
        for kind in [Kind::Move { x, y: 10. }].iter().chain(kinds) {
            view.dispatch_app_pointer(&PlatformPointerEvent {
                kind: *kind,
                pointer_id: 0,
                pointer_type: PointerType::Mouse,
                pressure: 0.,
            });
        }
        // Delivers the last move.
        view.render_frame();
        std::mem::take(&mut view.platform_mut::<RecordingPlatform>().unwrap().window)
    };
    let (down, up) = (
        Kind::Down(PlatformPointerButton::Left),
        Kind::Up(PlatformPointerButton::Left),
    );
    let double = [WindowCommand::TitleBarDoubleClick];
    assert_eq!(commands(10., &[down, up, down, up]), double);
    let drag = |x| Kind::Move { x, y: 10. };
    assert_eq!(commands(110., &[down, drag(12.)]), []);
    assert_eq!(commands(12., &[up]), []);
    assert_eq!(commands(10., &[down, drag(11.)]), []);
    assert_eq!(commands(11., &[drag(20.)]), [WindowCommand::StartMove]);
}
