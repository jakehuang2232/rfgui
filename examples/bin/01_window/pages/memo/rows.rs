use super::use_render_count;
use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Color, ColorLike, Cursor, JustifyContent, Layout, Length, Padding};
use crate::rfgui::ui::{Callback, RsxNode, component, rsx, use_callback, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const FILES: [&str; 5] = [
    "Cargo.toml",
    "README.md",
    "build.rs",
    "src/app.rs",
    "src/main.rs",
];

#[component]
fn Row(index: usize, selected: bool, select: &Callback<usize>) -> RsxNode {
    let (theme, _) = use_theme();
    let renders = use_render_count();
    let select = select.clone();
    let background: Box<dyn ColorLike> = if selected {
        theme.color.state.active.clone()
    } else {
        Box::new(Color::transparent())
    };
    rsx! {
        <Element
            style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().justify_content(JustifyContent::SpaceBetween),
                padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
                background: background,
                border_radius: theme.radius.sm,
                cursor: Cursor::Pointer,
            }}
            on_click={move |_| select.call(index)}
        >
            <Text>{FILES[index]}</Text>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{format!("rendered {renders}×")}</Text>
        </Element>
    }
}

/// A list that hands one handler to all of its rows.
#[component]
pub fn Rows() -> RsxNode {
    let (theme, _) = use_theme();
    let handler = use_state(|| 0_usize);
    let selected = use_state(|| 0_usize);
    let current = selected.get();
    let kept = {
        let selected = selected.clone();
        use_callback((), move |index| selected.set(index))
    };
    let select = if handler.get() == 0 {
        kept
    } else {
        Callback::new(move |index| selected.set(index))
    };
    let rows = (0..FILES.len())
        .map(|index| {
            rsx! { <Row key={index} index={index} selected={index == current} select={select.clone()} /> }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Example>
            <Settings>
                <Choice property="handler given to the rows" options={vec!["kept with use_callback", "a new one each render"]} selected={handler.get()} on_pick={pick(&handler)} />
            </Settings>
            <Element style={{
                width: Length::px(360.0),
                max_width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                padding: Padding::uniform(theme.spacing.xs),
                background: theme.color.layer.raised.clone(),
                border_radius: theme.radius.md,
            }}>
                {rows}
            </Element>
        </Example>
    }
}
