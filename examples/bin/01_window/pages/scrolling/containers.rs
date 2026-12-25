use crate::doc::Example;
use crate::rfgui::style::{Border, Layout, Length, Padding, ScrollDirection};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// The same tiles in a container for each direction.
#[component]
pub fn Containers() -> RsxNode {
    let (theme, _) = use_theme();
    let container = |name: &'static str,
                     direction: ScrollDirection,
                     columns: usize,
                     rows: usize| {
        let lines = (0..rows)
            .map(|row| {
                let tiles = (1..=columns)
                    .map(|column| {
                        rsx! {
                            <Element key={column} style={{
                                width: Length::px(52.0),
                                height: Length::px(52.0),
                                padding: Padding::uniform(theme.spacing.sm),
                                background: theme.color.secondary.base.clone(),
                                color: theme.color.secondary.on.clone(),
                                border_radius: theme.radius.sm,
                            }}>
                                <Text>{(row * columns + column).to_string()}</Text>
                            </Element>
                        }
                    })
                    .collect::<Vec<_>>();
                rsx! {
                    <Element key={row} style={{ layout: Layout::flow().row(), gap: theme.spacing.sm }}>
                        {tiles}
                    </Element>
                }
            })
            .collect::<Vec<_>>();
        rsx! {
            <Element key={name} style={{ layout: Layout::flow().column(), gap: theme.spacing.xs }}>
                <Text style={{ color: theme.color.text.secondary.clone() }}>{name}</Text>
                <Element style={{
                    width: Length::px(196.0),
                    height: Length::px(140.0),
                    layout: Layout::flow().column(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.sm),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                    scroll_direction: direction,
                }}>
                    {lines}
                </Element>
            </Element>
        }
    };
    let containers = vec![
        container("Vertical", ScrollDirection::Vertical, 3, 8),
        container("Horizontal", ScrollDirection::Horizontal, 12, 2),
        container("Both", ScrollDirection::Both, 8, 8),
    ];
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.md,
            }}>
                {containers}
            </Element>
        </Example>
    }
}
