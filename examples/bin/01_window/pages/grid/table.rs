use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;
use crate::rfgui_components::{Grid, GridCell, GridColumn, GridRowAlign, use_theme};

const ALIGNS: [(&str, GridRowAlign); 5] = [
    ("Fill", GridRowAlign::Fill),
    ("Top", GridRowAlign::Top),
    ("Middle", GridRowAlign::Middle),
    ("Bottom", GridRowAlign::Bottom),
    ("Baseline", GridRowAlign::Baseline),
];

const FILES: [(&str, &str, &str); 3] = [
    ("main.rs", "Opens the window and mounts the app.", "2 KB"),
    (
        "layout.rs",
        "Measures every element, then puts each one in its place.",
        "48 KB",
    ),
    ("theme.rs", "Colors, spacing and type sizes.", "6 KB"),
];

/// A table with one column of each kind.
#[component]
pub fn Table() -> RsxNode {
    let (theme, _) = use_theme();
    let width = use_state(|| 480.0_f64);
    let align = use_state(|| 0_usize);
    let header = ["fit", "flex, min 80", "px, 72"]
        .iter()
        .map(|&label| {
            rsx! { <Text key={label} style={{ color: theme.color.text.secondary.clone() }}>{label}</Text> }
        })
        .collect::<Vec<_>>();
    let rows = FILES
        .iter()
        .flat_map(|&(name, description, size)| {
            [
                rsx! { <Text key={name} style={{ font_size: theme.typography.size.lg }}>{name}</Text> },
                rsx! { <Text key={description}>{description}</Text> },
                // Its background shows where a cell sits in its row.
                rsx! {
                    <GridCell key={size} style={{
                        padding: Padding::uniform(theme.spacing.xs),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border_radius: theme.radius.sm,
                    }}>
                        <Text style={{ font_size: theme.typography.size.xs }}>{size}</Text>
                    </GridCell>
                },
            ]
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="row_align" options={ALIGNS.map(|it| it.0).to_vec()} selected={align.get()} on_pick={pick(&align)} />
                <Amount property="table width" unit=" px" min={220.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Container layout={Layout::from(Layout::flow().column())} width={Length::px(width.get().round() as f32)}>
                <Grid
                    columns={vec![
                        GridColumn::fit(),
                        GridColumn::flex(1.0).min(80.0),
                        GridColumn::px(72.0),
                    ]}
                    column_gap={16.0}
                    row_gap={8.0}
                    row_align={ALIGNS[align.get()].1}
                >
                    {header}
                    {rows}
                </Grid>
            </Container>
        </Example>
    }
}
