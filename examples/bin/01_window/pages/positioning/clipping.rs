use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Border, ClipMode, Layout, Length, Operator, Origin, Padding, Position, ScrollDirection,
};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const CLIPS: [(&str, ClipMode); 3] = [
    ("Parent", ClipMode::Parent),
    ("Viewport", ClipMode::Viewport),
    ("AnchorParent", ClipMode::AnchorParent),
];

/// The row that the label is anchored to.
const ANCHOR_ROW: usize = 3;

/// A label outside of a list, anchored to one of its rows.
#[component]
pub fn Clipping() -> RsxNode {
    let (theme, _) = use_theme();
    let clip = use_state(|| 0_usize);
    let rows = (1..=12)
        .map(|row| {
            if row != ANCHOR_ROW {
                return rsx! { <Text key={row}>{format!("Row {row}")}</Text> };
            }
            rsx! {
                <Element key={row} anchor="row-anchor" style={{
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
                <Choice property="clip" options={CLIPS.map(|it| it.0).to_vec()} selected={clip.get()} on_pick={pick(&clip)} />
            </Settings>
            // The parent of both the list and the label.
            <Element style={{
                width: Length::px(300.0),
                height: Length::px(176.0),
                layout: Layout::flow().column(),
                gap: theme.spacing.sm,
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <Text style={{ color: theme.color.text.secondary.clone() }}>The parent</Text>
                <Element style={{
                    width: Length::px(180.0),
                    height: Length::px(112.0),
                    layout: Layout::flow().column(),
                    gap: theme.spacing.xs,
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.layer.surface.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.sm,
                    scroll_direction: ScrollDirection::Vertical,
                }}>
                    {rows}
                </Element>
                <Element style={{
                    position: Position::absolute()
                        .anchor("row-anchor")
                        .top(Length::percent(50.0))
                        .left(Length::calc(Length::percent(100.0), Operator::plus, Length::px(8.0)))
                        .origin(Origin::center_left())
                        .clip(CLIPS[clip.get()].1),
                    width: Length::px(300.0),
                    padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
                    background: theme.color.warning.base.clone(),
                    color: theme.color.warning.on.clone(),
                    border_radius: theme.radius.sm,
                }}>
                    <Text>A label that is wider than the parent</Text>
                </Element>
            </Element>
        </Example>
    }
}
