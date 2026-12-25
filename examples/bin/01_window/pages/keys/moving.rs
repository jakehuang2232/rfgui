use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Border, Layout, Length, Padding, ScrollDirection, Transition, TransitionProperty, flex,
};
use crate::rfgui::ui::{GlobalKey, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

/// A card with a count, a scroll position and a slow transition to lose.
#[component]
fn MovableCard() -> RsxNode {
    let (theme, _) = use_theme();
    let count = use_state(|| 0_u32);
    let filled = use_state(|| false);
    let clicks = count.get();
    let is_filled = filled.get();
    let lines = (1..=12)
        .map(|line| rsx! { <Text key={line}>{format!("Line {line} of 12")}</Text> })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.sm,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.surface.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
            border_radius: theme.radius.md,
        }}>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: theme.spacing.sm }}>
                <Button size={Some(ButtonSize::Small)} on_click={move |_| count.update(|n| *n += 1)}>
                    {format!("Clicked {clicks}")}
                </Button>
                <Button
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    on_click={move |_| filled.update(|filled| *filled = !*filled)}
                >
                    {if is_filled { "Empty the bar" } else { "Fill the bar" }}
                </Button>
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                height: Length::px(72.0),
                layout: Layout::flow().column().no_wrap(),
                scroll_direction: ScrollDirection::Vertical,
                color: theme.color.text.secondary.clone(),
            }}>
                {lines}
            </Element>
            <Element style={{
                width: Length::percent(if is_filled { 100.0 } else { 10.0 }),
                height: Length::px(8.0),
                background: theme.color.primary.base.clone(),
                border_radius: Length::px(4.0),
                transition: [Transition::new(TransitionProperty::Width, 6000)],
            }} />
        </Element>
    }
}

/// Two columns with one card that goes from one to the other.
#[component]
pub fn Moving() -> RsxNode {
    let (theme, _) = use_theme();
    let key = use_state(|| 0_usize);
    let column = use_state(|| 0_usize);
    let is_global = key.get() == 0;
    let columns = ["Left", "Right"]
        .iter()
        .enumerate()
        .map(|(index, &title)| {
            let card = (column.get() == index).then(|| {
                if is_global {
                    rsx! { <MovableCard key={GlobalKey::from("movable-card")} /> }
                } else {
                    rsx! { <MovableCard key="movable-card" /> }
                }
            });
            rsx! {
                <Element key={title} style={{
                    flex: flex().grow(1.0).basis(Length::Zero),
                    min_height: Length::px(206.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.layer.raised.clone(),
                    border_radius: theme.radius.md,
                }}>
                    <Text style={{ color: theme.color.text.secondary.clone() }}>{title}</Text>
                    {card}
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="key of the card" options={vec!["GlobalKey", "a normal key"]} selected={key.get()} on_pick={pick(&key)} />
                <Choice property="column of the card" options={vec!["left", "right"]} selected={column.get()} on_pick={pick(&column)} />
            </Settings>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row(),
                gap: theme.spacing.md,
            }}>
                {columns}
            </Element>
        </Example>
    }
}
