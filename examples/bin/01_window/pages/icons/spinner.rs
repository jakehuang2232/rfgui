use crate::doc::{Container, Example};
use crate::rfgui::style::{
    Align, Angle, Animation, Animator, Keyframe, Layout, Repeat, Rotate, Transform,
};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::Text;
use crate::rfgui_components::material_symbol::ProgressActivityIcon;
use crate::rfgui_components::use_theme;
use crate::showcase::demo_animator;
use rfgui::style;

#[component]
pub fn Spinner(animation_on: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let turned = |degrees| {
        style! { transform: Transform::new([Rotate::z(Angle::deg(degrees))]) }
    };
    let turning = Animator::new([Animation::new([
        Keyframe::new(0.0, turned(0.0)),
        Keyframe::new(1.0, turned(360.0)),
    ])])
    .duration(1000)
    .repeat(Repeat::Infinite);
    rsx! {
        <Example>
            <Container layout={Layout::flow().row().align(Align::Center)}>
                <ProgressActivityIcon style={{
                    font_size: 28,
                    color: theme.color.primary.base.clone(),
                    animator: demo_animator(animation_on, turning),
                }} />
                <Text>Looking for updates</Text>
            </Container>
        </Example>
    }
}
