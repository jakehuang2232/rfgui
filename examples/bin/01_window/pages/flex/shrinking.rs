use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{Align, Layout, Length, Padding, flex};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

/// A message whose avatar can give way together with the text, or not.
#[component]
pub fn Shrinking() -> RsxNode {
    let (theme, _) = use_theme();
    let shrink = use_state(|| 0_usize);
    let width = use_state(|| 480.0_f64);
    rsx! {
        <Example>
            <Settings>
                <Choice
                    property="avatar: shrink"
                    options={vec!["0", "1"]}
                    selected={shrink.get()}
                    on_pick={pick(&shrink)}
                />
                <Amount property="container width" unit=" px" min={220.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Element style={{
                width: Length::px(width.get().round() as f32),
                max_width: Length::percent(100.0),
                layout: Layout::flex().row().align(Align::Center),
                gap: theme.spacing.md,
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border_radius: theme.radius.md,
            }}>
                <Element style={{
                    flex: flex().shrink(shrink.get() as f32),
                    width: Length::px(40.0),
                    height: Length::px(40.0),
                    background: theme.color.primary.base.clone(),
                    border_radius: Length::px(20.0),
                }} />
                <Text>
                    A message between an avatar and a button. Make the container narrower and this text wraps onto more lines.
                </Text>
                <Element style={{ flex: flex().shrink(0.0) }}>
                    <Button size={Some(ButtonSize::Small)}>Reply</Button>
                </Element>
            </Element>
        </Example>
    }
}
