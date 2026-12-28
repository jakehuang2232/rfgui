use super::use_render_count;
use crate::doc::{Example, use_narrow_window};
use crate::rfgui::style::{Align, Border, JustifyContent, Layout, Length, Padding, flex};
use crate::rfgui::ui::{ClickHandlerProp, RsxNode, component, on_click, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, Theme, use_theme};

fn header(theme: &Theme, name: &str, renders: u32, change: ClickHandlerProp) -> RsxNode {
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flex()
                .row()
                .justify_content(JustifyContent::SpaceBetween)
                .align(Align::Center),
            gap: theme.spacing.sm,
        }}>
            <Text>{format!("{name}: rendered {renders}×")}</Text>
            <Button size={Some(ButtonSize::Small)} on_click={change}>Change</Button>
        </Element>
    }
}

#[component]
fn Inner(name: &str, is_narrow: bool) -> RsxNode {
    let (theme, _) = use_theme();
    let renders = use_render_count();
    let value = use_state(|| 0_u32);
    value.get();
    let change = on_click(move |_| value.update(|value| *value += 1));
    rsx! {
        <Element style={{
            width: is_narrow.then_some(Length::percent(100.0)),
            flex: (!is_narrow).then(|| flex().grow(1.0).basis(Length::Zero)),
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
            border_radius: theme.radius.md,
        }}>
            {header(&theme, name, renders, change)}
        </Element>
    }
}

/// A component around two others, each with a state to change.
#[component]
fn Outer() -> RsxNode {
    let (theme, _) = use_theme();
    let is_narrow = use_narrow_window();
    let renders = use_render_count();
    let value = use_state(|| 0_u32);
    value.get();
    let change = on_click(move |_| value.update(|value| *value += 1));
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.md,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
            border_radius: theme.radius.md,
        }}>
            {header(&theme, "Outer", renders, change)}
            <Element style={{
                width: Length::percent(100.0),
                layout: if is_narrow { Layout::flex().column() } else { Layout::flex().row() },
                gap: theme.spacing.md,
            }}>
                <Inner name="A" is_narrow={is_narrow} />
                <Inner name="B" is_narrow={is_narrow} />
            </Element>
        </Element>
    }
}

#[component]
pub fn Rendering() -> RsxNode {
    rsx! { <Example><Outer /></Example> }
}
