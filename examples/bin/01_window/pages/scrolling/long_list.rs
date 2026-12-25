use crate::doc::Example;
use crate::rfgui::style::{Border, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, component, rsx};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Theme, VirtualList, VirtualRowBuilder, use_theme};
use std::rc::Rc;

const ROWS: usize = 100_000;
const ROW_HEIGHT: f32 = 28.0;

fn row(theme: &Theme, index: usize) -> RsxNode {
    let number = index + 1;
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flex().row().justify_content(JustifyContent::SpaceBetween),
            padding: Padding::uniform(Length::px(4.0)).x(theme.spacing.md),
        }}>
            <Text>{format!("Row {number}")}</Text>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("{number}² = {}", number * number)}
            </Text>
        </Element>
    }
}

#[component]
pub fn LongList() -> RsxNode {
    let (theme, _) = use_theme();
    let build = {
        let theme = theme.clone();
        Rc::new(move |index: usize| row(&theme, index)) as VirtualRowBuilder
    };
    rsx! {
        <Example>
            <Text style={{ color: theme.color.text.secondary.clone() }}>100,000 rows</Text>
            <Element style={{
                width: Length::px(360.0),
                max_width: Length::percent(100.0),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                <VirtualList item_count={ROWS} row_height={ROW_HEIGHT} height={224.0} render_row={build} />
            </Element>
        </Example>
    }
}
