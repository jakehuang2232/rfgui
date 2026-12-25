use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, Layout, Length, Padding, ScrollDirection};
use crate::rfgui::ui::{
    ClickEvent, RsxNode, ScrollAlignment, ScrollEvent, ScrollIntoViewOptions, component, rsx,
    use_node_ref, use_state,
};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

const ALIGNMENTS: [(&str, ScrollAlignment); 4] = [
    ("Nearest", ScrollAlignment::Nearest),
    ("Start", ScrollAlignment::Start),
    ("Center", ScrollAlignment::Center),
    ("End", ScrollAlignment::End),
];

/// The row that a button looks for.
const TARGET: usize = 20;

#[component]
pub fn ScrollingFromCode() -> RsxNode {
    let (theme, _) = use_theme();
    let list = use_node_ref();
    let target = use_node_ref();
    let block = use_state(|| 2_usize);
    let smooth = use_state(|| 1_usize);
    let progress = use_state(|| 0.0_f32);
    let done = progress.get();
    let follow = move |event: &mut ScrollEvent<'_>| {
        progress.set(event.offset.1 / event.max_offset.1.max(1.0));
    };
    let options = ScrollIntoViewOptions {
        block: ALIGNMENTS[block.get()].1,
        smooth: smooth.get() == 1,
        ..Default::default()
    };
    let find = {
        let target = target.clone();
        move |_: &mut ClickEvent| target.scroll_into_view(options)
    };
    let to_top = {
        let list = list.clone();
        move |_: &mut ClickEvent| list.scroll_to(0.0, 0.0)
    };
    let to_end = {
        let list = list.clone();
        move |_: &mut ClickEvent| list.scroll_to(0.0, f32::INFINITY)
    };
    let rows = (1..=40)
        .map(|row| {
            if row != TARGET {
                return rsx! { <Text key={row}>{format!("Row {row}")}</Text> };
            }
            rsx! {
                <Element key={row} node_ref={target.clone()} style={{
                    padding: Padding::uniform(Length::Zero).x(theme.spacing.sm),
                    background: theme.color.primary.base.clone(),
                    color: theme.color.primary.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>{format!("Row {row}")}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="block" options={ALIGNMENTS.map(|it| it.0).to_vec()} selected={block.get()} on_pick={pick(&block)} />
                <Choice property="smooth" options={vec!["false", "true"]} selected={smooth.get()} on_pick={pick(&smooth)} />
            </Settings>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: theme.spacing.sm }}>
                <Button size={Some(ButtonSize::Small)} on_click={find}>{format!("Bring row {TARGET} into view")}</Button>
                <Button size={Some(ButtonSize::Small)} on_click={to_top}>To the top</Button>
                <Button size={Some(ButtonSize::Small)} on_click={to_end}>To the end</Button>
            </Element>
            <Element style={{
                width: Length::px(360.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column(),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <Element style={{
                    width: Length::percent(done * 100.0),
                    height: Length::px(4.0),
                    background: theme.color.primary.base.clone(),
                }} />
                <Element
                    node_ref={list}
                    on_scroll={follow}
                    style={{
                        width: Length::percent(100.0),
                        height: Length::px(160.0),
                        layout: Layout::flow().column(),
                        gap: theme.spacing.xs,
                        padding: Padding::uniform(theme.spacing.md),
                        scroll_direction: ScrollDirection::Vertical,
                    }}
                >
                    {rows}
                </Element>
            </Element>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("on_scroll: {:.0}% of the way", done * 100.0)}
            </Text>
        </Example>
    }
}
