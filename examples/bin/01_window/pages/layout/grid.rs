use crate::rfgui::style::{Align, Layout, Length, Padding};
use crate::rfgui::ui::{ClickEvent, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{
    ButtonSize, Grid, GridCell, GridColumn, GridRowAlign, ToggleButton, ToggleButtonGroup,
    ToggleGroupChangeHandler, use_theme,
};
use crate::showcase::{Caption, Demo};
use std::rc::Rc;

/// Table widths to pick from, in logical pixels.
const WIDTHS: [f32; 3] = [600.0, 420.0, 260.0];

/// Row alignments to pick from, with their labels.
const ALIGNS: [(GridRowAlign, &str); 5] = [
    (GridRowAlign::Fill, "Fill"),
    (GridRowAlign::Top, "Top"),
    (GridRowAlign::Middle, "Middle"),
    (GridRowAlign::Bottom, "Bottom"),
    (GridRowAlign::Baseline, "Baseline"),
];

/// Name, description, size, and whether the name is set large.
const FILES: [(&str, &str, &str, bool); 3] = [
    (
        "main.rs",
        "Opens the window and mounts the app.",
        "2 KB",
        true,
    ),
    (
        "layout.rs",
        "Measures and places every node in the tree, two passes per frame.",
        "18 KB",
        false,
    ),
    (
        "internationalization.rs",
        "Locales, plural rules and number formats.",
        "6 KB",
        false,
    ),
];

#[component]
pub fn GridLayout() -> RsxNode {
    let (theme, _) = use_theme();
    let width = use_state(|| WIDTHS[0]);
    let width_group = use_state(|| Some(WIDTHS[0].to_string()));
    let align = use_state(|| GridRowAlign::Fill);
    let align_group = use_state(|| Some(ALIGNS[0].1.to_string()));

    let width_change = {
        let width = width.binding();
        let width_group = width_group.binding();
        Rc::new(move |_: &mut ClickEvent, value: Option<String>| {
            let selected = value.unwrap_or_else(|| width.get().to_string());
            width.set(selected.parse().unwrap_or(WIDTHS[0]));
            width_group.set(Some(selected));
        }) as ToggleGroupChangeHandler
    };
    let width_buttons = WIDTHS
        .iter()
        .map(|width| {
            let value = width.to_string();
            rsx! {
                <ToggleButton key={value.clone()} value={value.clone()}>
                    {format!("{width} px")}
                </ToggleButton>
            }
        })
        .collect::<Vec<_>>();

    let align_change = {
        let align = align.binding();
        let align_group = align_group.binding();
        Rc::new(move |_: &mut ClickEvent, value: Option<String>| {
            // Pressing the selected button again keeps it selected.
            let current = align.get();
            let picked = value
                .and_then(|value| ALIGNS.iter().find(|(_, label)| *label == value))
                .or_else(|| ALIGNS.iter().find(|(align, _)| *align == current))
                .unwrap_or(&ALIGNS[0]);
            align.set(picked.0);
            align_group.set(Some(picked.1.to_string()));
        }) as ToggleGroupChangeHandler
    };
    let align_buttons = ALIGNS
        .iter()
        .map(|(_, label)| {
            rsx! {
                <ToggleButton key={*label} value={label.to_string()}>
                    {*label}
                </ToggleButton>
            }
        })
        .collect::<Vec<_>>();

    let header = ["Name", "Description", "Size"]
        .iter()
        .map(|label| {
            rsx! {
                <Text key={*label} style={{ color: theme.color.text.secondary.clone() }}>
                    {*label}
                </Text>
            }
        })
        .collect::<Vec<_>>();
    let rows = FILES
        .iter()
        .flat_map(|(name, description, size, large)| {
            let name_size = if *large {
                theme.typography.size.xl.clone()
            } else {
                theme.typography.size.md.clone()
            };
            [
                rsx! { <Text key={format!("{name}-name")} style={{ font_size: name_size }}>{*name}</Text> },
                rsx! { <Text key={format!("{name}-description")}>{*description}</Text> },
                // A badge shorter than the row shows where cells sit in it.
                rsx! {
                    <GridCell
                        key={format!("{name}-size")}
                        style={{
                            padding: Padding::uniform(theme.spacing.xs),
                            background: theme.color.primary.base.clone(),
                            color: theme.color.primary.on.clone(),
                            border_radius: theme.radius.sm,
                        }}
                    >
                        <Text style={{ font_size: theme.typography.size.xs.clone() }}>{*size}</Text>
                    </GridCell>
                },
            ]
        })
        .collect::<Vec<_>>();

    rsx! {
        <Demo
            title="Grid"
            description="A grid lines its children up in columns. Content-sized columns take their widest cell, flexible columns share the rest, and fixed columns keep their width. When the table is too narrow, flexible columns give way down to their minimum first, then content-sized ones shrink and their text wraps, but never below their longest word. Row alignment sets where cells sit in a row taller than they are."
        >
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.sm,
            }}>
                <Text>Table width</Text>
                <ToggleButtonGroup
                    value={width_group.binding()}
                    on_change={Some(width_change)}
                    size={Some(ButtonSize::Small)}
                >
                    {width_buttons}
                </ToggleButtonGroup>
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.sm,
            }}>
                <Text>Row alignment</Text>
                <ToggleButtonGroup
                    value={align_group.binding()}
                    on_change={Some(align_change)}
                    size={Some(ButtonSize::Small)}
                >
                    {align_buttons}
                </ToggleButtonGroup>
            </Element>
            <Caption text="Columns: fit, flex 1 (at least 80 px), 64 px; the last row spans all three" />
            <Element style={{
                width: Length::px(width.get()),
                padding: Padding::uniform(theme.spacing.md),
                background: theme.color.layer.raised.clone(),
                border_radius: theme.radius.md,
            }}>
                <Grid
                    columns={vec![
                        GridColumn::fit(),
                        GridColumn::flex(1.0).min(80.0),
                        GridColumn::px(64.0),
                    ]}
                    column_gap={16.0}
                    row_gap={8.0}
                    row_align={align.get()}
                >
                    {header}
                    {rows}
                    <GridCell
                        column_span={3}
                        style={{
                            padding: Padding::uniform(theme.spacing.sm),
                            background: theme.color.secondary.base.clone(),
                            color: theme.color.secondary.on.clone(),
                            border_radius: theme.radius.sm,
                        }}
                    >
                        <Text>A spanning cell takes the width of every column it covers.</Text>
                    </GridCell>
                </Grid>
            </Element>
        </Demo>
    }
}
