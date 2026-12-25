use crate::doc::Sections;
use crate::rfgui::style::{Border, ColorLike, Cursor, Layout, Length, Padding, flex};
use crate::rfgui::ui::{
    Binding, ClickEvent, KeyboardActivation, NodeRef, RsxNode, ScrollAlignment, ScrollEvent,
    ScrollIntoViewOptions, component, rsx,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use std::cell::Cell;
use std::rc::Rc;

/// The outline takes this much of the page's width.
pub const WIDTH: f32 = 200.0;

/// How far below the top edge a section may start and still count as the one
/// being read, in logical pixels.
const READING_LINE: f32 = 96.0;

/// The section being read in `scroller`: the last one that starts above the
/// reading line. The sections at the end cannot reach that line, so the end of
/// the page counts as the last one.
pub fn section_in_view(
    event: &ScrollEvent<'_>,
    scroller: &NodeRef,
    sections: &Sections,
) -> Option<usize> {
    if event.offset.1 > 0.0 && event.offset.1 >= event.max_offset.1 - 1.0 {
        return sections.0.len().checked_sub(1);
    }
    let line = event.meta.node(scroller)?.screen_bounds().y + READING_LINE;
    let started = sections.0.iter().take_while(|(_, section)| {
        let section = event.meta.node(section);
        section.is_some_and(|section| section.screen_bounds().y <= line)
    });
    Some(started.count().saturating_sub(1))
}

/// The sections of the page, with the one being read marked. A click scrolls
/// to a section and sets `jumped`, as the section may not reach the reading
/// line.
#[component]
pub fn Outline(sections: &Sections, current: &Binding<usize>, jumped: &Rc<Cell<bool>>) -> RsxNode {
    let (theme, _) = use_theme();
    let entries = sections
        .0
        .iter()
        .enumerate()
        .map(|(index, (title, section))| {
            let is_current = index == current.get();
            let color: Box<dyn ColorLike> = if is_current {
                theme.color.primary.base.clone()
            } else {
                theme.color.text.secondary.clone()
            };
            let mark: Box<dyn ColorLike> = if is_current {
                theme.color.primary.base.clone()
            } else {
                theme.color.divider.clone()
            };
            let section = section.clone();
            let current = current.clone();
            let jumped = jumped.clone();
            let open = move |_: &mut ClickEvent| {
                section.scroll_into_view(ScrollIntoViewOptions {
                    block: ScrollAlignment::Start,
                    ..Default::default()
                });
                jumped.set(true);
                current.set(index);
            };
            rsx! {
                <Element
                    key={index}
                    focusable
                    keyboard_activation={KeyboardActivation::Button}
                    style={{
                        width: Length::percent(100.0),
                        padding: Padding::uniform(Length::px(4.0)).left(theme.spacing.md),
                        border: Border::uniform(Length::Zero, mark.as_ref())
                            .left(Some(Length::px(2.0)), None),
                        color: color,
                        cursor: Cursor::Pointer,
                        hover: { color: theme.color.primary.base.clone() },
                    }}
                    on_click={open}
                >
                    <Text>{*title}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            width: Length::px(WIDTH),
            flex: flex().shrink(0.0),
            layout: Layout::flow().column().no_wrap(),
            padding: Padding::uniform(theme.spacing.xl).left(Length::Zero).right(theme.spacing.lg),
            font_size: theme.typography.size.xs,
        }}>
            <Element style={{
                padding: Padding::new().bottom(theme.spacing.sm),
                font_weight: theme.typography.weight.medium,
            }}>
                <Text>On this page</Text>
            </Element>
            {entries}
        </Element>
    }
}
