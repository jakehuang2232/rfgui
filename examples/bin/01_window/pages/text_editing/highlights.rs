use super::frame::Frame;
use crate::doc::Example;
use crate::rfgui::style;
use crate::rfgui::style::{Cursor, Length, Padding, flex};
use crate::rfgui::ui::{
    FocusRing, RsxNode, component, on_click, on_text_area_render, rsx, use_state,
};
use crate::rfgui::view::base_component::TextAreaRenderString;
use crate::rfgui::view::{Text, TextArea};
use crate::rfgui_components::use_theme;
use std::ops::Range;

const TEXT: &str = "Water the plants before you leave. ==Text between two pairs of equals signs is highlighted, and a long highlight goes on to the next line like the text around it.== Click a tag: #garden or #weekend.";

enum Part {
    /// `==like this==`
    Highlight,
    /// `#this`
    Tag(String),
}

/// The parts of `text` with a look of their own, counted in characters.
fn parts(text: &str) -> Vec<(Range<usize>, Part)> {
    let chars: Vec<char> = text.chars().collect();
    let is_mark = |at: usize| chars[at..].starts_with(&['=', '=']);
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let (end, part) = if is_mark(at)
            && let Some(close) = (at + 3..chars.len()).find(|&close| is_mark(close))
        {
            (close + 2, Part::Highlight)
        } else if chars[at] == '#' {
            let letters = chars[at + 1..].iter().take_while(|ch| ch.is_alphanumeric());
            let name: String = letters.collect();
            (at + 1 + name.chars().count(), Part::Tag(name))
        } else {
            at += 1;
            continue;
        };
        if end > at + 1 {
            found.push((at..end, part));
        }
        at = end;
    }
    found
}

#[component]
pub fn Highlights() -> RsxNode {
    let (theme, _) = use_theme();
    let content = use_state(|| String::from(TEXT));
    let clicked = use_state(String::new);
    let highlight = theme.color.warning.clone();
    let tag = theme.color.primary.clone();
    let radius = theme.radius.sm;
    let click = clicked.clone();
    let show_parts = on_text_area_render(move |text: &mut TextAreaRenderString| {
        for (range, part) in parts(text.content()) {
            match part {
                Part::Highlight => {
                    text.range(range).style(style! {
                        background: highlight.base.clone(),
                        color: highlight.on.clone(),
                        border_radius: radius,
                    });
                }
                Part::Tag(name) => {
                    let click = click.clone();
                    text.range(range)
                        .style(style! {
                            padding: Padding::uniform(Length::Zero).x(Length::px(4.0)),
                            color: tag.base.clone(),
                            border_radius: radius,
                            cursor: Cursor::Pointer,
                            hover: {
                                background: tag.base.clone(),
                                color: tag.on.clone(),
                            },
                        })
                        .on_click(on_click(move |_| click.set(name.clone())));
                }
            }
        }
    });
    let clicked = match clicked.get() {
        name if name.is_empty() => String::from("No tag clicked yet"),
        name => format!("Clicked: {name}"),
    };
    rsx! {
        <Example>
            <Frame height={Some(Length::px(120.0))}>
                <TextArea
                    focus_ring={FocusRing::NONE}
                    style={{ flex: flex().grow(1.0), line_height: 1.6 }}
                    binding={content.binding()}
                    on_render={show_parts}
                />
            </Frame>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{clicked}</Text>
        </Example>
    }
}
