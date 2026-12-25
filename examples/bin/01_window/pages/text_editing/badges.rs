use super::frame::Frame;
use crate::doc::Example;
use crate::rfgui::style::{Length, Padding, flex};
use crate::rfgui::ui::{FocusRing, RsxNode, component, on_text_area_render, rsx, use_state};
use crate::rfgui::view::base_component::TextAreaRenderString;
use crate::rfgui::view::{Element, Text, TextArea};
use crate::rfgui_components::use_theme;
use std::ops::Range;

/// The `{{NAME}}` parts of `text`, counted in characters.
fn names(text: &str) -> Vec<(Range<usize>, String)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(start) = text[from..].find("{{").map(|at| from + at)
        && let Some(end) = text[start..].find("}}").map(|at| start + at)
    {
        let first = text[..start].chars().count();
        let last = first + text[start..end + 2].chars().count();
        found.push((first..last, text[start + 2..end].to_string()));
        from = end + 2;
    }
    found
}

#[component]
pub fn Badges() -> RsxNode {
    let (theme, _) = use_theme();
    let content = use_state(|| {
        String::from("Dear {{NAME}},\nyour order {{NUMBER}} is on its way to {{CITY}}.")
    });
    let colors = theme.color.primary.clone();
    let radius = theme.radius.sm;
    let show_badges = on_text_area_render(move |text: &mut TextAreaRenderString| {
        for (range, name) in names(text.content()) {
            let colors = colors.clone();
            text.range(range, move |_| {
                rsx! {
                    <Element style={{
                        padding: Padding::uniform(Length::Zero).x(Length::px(8.0)),
                        background: colors.base.clone(),
                        color: colors.on.clone(),
                        border_radius: radius,
                    }}>
                        <Text>{name}</Text>
                    </Element>
                }
            });
        }
    });
    rsx! {
        <Example>
            <Frame height={Some(Length::px(96.0))}>
                <TextArea
                    focus_ring={FocusRing::NONE}
                    style={{ flex: flex().grow(1.0), line_height: 1.6 }}
                    binding={content.binding()}
                    on_render={show_badges}
                />
            </Frame>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("What the state holds: {}", content.get().replace('\n', " "))}
            </Text>
        </Example>
    }
}
