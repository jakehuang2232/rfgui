use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Align, JustifyContent, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Image, ImageFit, Text};
use crate::rfgui_components::{Theme, use_theme};
use crate::utils::output_image_source;

const FILES: [&str; 2] = ["rfgui-logo.png", "no-such-file.png"];

const SIZE: (f32, f32) = (240.0, 140.0);

/// What fills the image while there is no picture.
fn stand_in(theme: &Theme, text: &str) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::px(SIZE.0),
            height: Length::px(SIZE.1),
            layout: Layout::flex()
                .row()
                .justify_content(JustifyContent::Center)
                .align(Align::Center),
            background: theme.color.layer.surface.clone(),
            color: theme.color.text.secondary.clone(),
        }}>
            <Text>{text.to_string()}</Text>
        </Element>
    }
}

#[component]
pub fn Failing() -> RsxNode {
    let (theme, _) = use_theme();
    let file = use_state(|| 1_usize);
    rsx! {
        <Example>
            <Settings>
                <Choice property="source" options={FILES.to_vec()} selected={file.get()} on_pick={pick(&file)} />
            </Settings>
            <Container layout={Layout::flow().row()}>
                <Image
                    source={output_image_source(FILES[file.get()])}
                    fit={ImageFit::Contain}
                    style={{
                        width: Length::px(SIZE.0),
                        height: Length::px(SIZE.1),
                        border_radius: theme.radius.md,
                    }}
                    loading={stand_in(&theme, "Loading")}
                    error={stand_in(&theme, "This picture is missing")}
                />
            </Container>
        </Example>
    }
}
