use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{BorderRadius, Color, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;
use std::cell::Cell;
use std::rc::Rc;

const TILES: usize = 120;
const PARTS: [&str; 2] = ["one component", "two components"];

/// The tiles, and how many of them have been described so far.
fn use_tiles() -> RsxNode {
    let (theme, _) = use_theme();
    let described = use_state(|| Rc::new(Cell::new(0_usize))).get();
    described.set(described.get() + TILES);
    let tiles = (0..TILES)
        .map(|index| {
            // From blue to green, and lighter with each row.
            let (step, row) = ((index % 30) as u8, (index / 30) as u8);
            let background = Color::rgb(40 + row * 20, 100 + step * 4, 210 - step * 4);
            rsx! {
                <Element key={index} style={{
                    width: Length::px(18.0),
                    height: Length::px(18.0),
                    background: background,
                    border_radius: BorderRadius::uniform(Length::px(4.0)),
                }} />
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.sm,
        }}>
            <Text>{format!("Tiles described: {}", described.get())}</Text>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: Length::px(6.0),
            }}>
                {tiles}
            </Element>
        </Element>
    }
}

/// The slider and the tiles in one component.
#[component]
fn Together() -> RsxNode {
    let volume = use_state(|| 40.0_f64);
    let tiles = use_tiles();
    rsx! {
        <Amount property="Volume" unit="" min={0.0} max={100.0} binding={volume.binding()} />
        {tiles}
    }
}

#[component]
fn Volume() -> RsxNode {
    let volume = use_state(|| 40.0_f64);
    rsx! { <Amount property="Volume" unit="" min={0.0} max={100.0} binding={volume.binding()} /> }
}

#[component]
fn TileWall() -> RsxNode {
    use_tiles()
}

/// The slider and the tiles side by side. Rendering again for the slider,
/// this finds that nothing about the tiles has changed.
#[component]
fn Apart() -> RsxNode {
    rsx! {
        <Volume />
        <TileWall />
    }
}

#[component]
pub fn Tiles() -> RsxNode {
    let parts = use_state(|| 0_usize);
    let shown = if parts.get() == 0 {
        rsx! { <Together /> }
    } else {
        rsx! { <Apart /> }
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="The slider and the tiles are" options={PARTS.to_vec()} selected={parts.get()} on_pick={pick(&parts)} />
            </Settings>
            {shown}
        </Example>
    }
}
