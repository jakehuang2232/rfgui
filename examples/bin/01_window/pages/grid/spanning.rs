use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Grid, GridCell, GridColumn, use_theme};

/// Tiles in four equal columns, the first of which can be wider.
#[component]
pub fn Spanning() -> RsxNode {
    let (theme, _) = use_theme();
    let picked = use_state(|| 1_usize);
    let span = picked.get() + 1;
    let tiles = ["A", "B", "C", "D", "E", "F"]
        .iter()
        .map(|&name| {
            let is_first = name == "A";
            let (background, color) = if is_first {
                (&theme.color.primary.base, &theme.color.primary.on)
            } else {
                (&theme.color.secondary.base, &theme.color.secondary.on)
            };
            rsx! {
                <GridCell
                    key={name}
                    column_span={if is_first { span } else { 1 }}
                    style={{
                        height: Length::px(48.0),
                        padding: Padding::uniform(theme.spacing.sm),
                        background: background.clone(),
                        color: color.clone(),
                        border_radius: theme.radius.sm,
                    }}
                >
                    <Text>{name}</Text>
                </GridCell>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="column_span of A" options={vec!["1", "2", "3", "4"]} selected={picked.get()} on_pick={pick(&picked)} />
            </Settings>
            <Element style={{ width: Length::percent(100.0) }}>
                <Grid columns={vec![GridColumn::flex(1.0); 4]} column_gap={8.0} row_gap={8.0}>
                    {tiles}
                </Grid>
            </Element>
        </Example>
    }
}
