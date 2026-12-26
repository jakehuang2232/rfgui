use crate::doc::{Amount, Choice, Example, Settings, pick};
use crate::rfgui::style::{
    Align, Border, Color, ColorLike, CrossSize, Cursor, JustifyContent, Layout, Length, Padding,
    flex,
};
use crate::rfgui::ui::{Callback, RsxNode, State, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const JUSTIFY: [(&str, JustifyContent); 6] = [
    ("Start", JustifyContent::Start),
    ("Center", JustifyContent::Center),
    ("End", JustifyContent::End),
    ("SpaceBetween", JustifyContent::SpaceBetween),
    ("SpaceAround", JustifyContent::SpaceAround),
    ("SpaceEvenly", JustifyContent::SpaceEvenly),
];
const ALIGN: [(&str, Align); 3] = [
    ("Start", Align::Start),
    ("Center", Align::Center),
    ("End", Align::End),
];
const FACTORS: [f32; 4] = [0.0, 1.0, 2.0, 3.0];
const BASIS: [(&str, Option<f32>); 3] = [("auto", None), ("0", Some(0.0)), ("160 px", Some(160.0))];

/// Boxes of different sizes, so that every option has something to show.
const BOXES: [(&str, f32); 3] = [("A", 20.0), ("B", 52.0), ("C", 36.0)];

#[component]
pub fn Playground() -> RsxNode {
    let (theme, _) = use_theme();
    let direction = use_state(|| 0_usize);
    let justify = use_state(|| 0_usize);
    let align = use_state(|| 1_usize);
    let cross_size = use_state(|| 0_usize);
    let gap = use_state(|| 8.0_f64);
    let width = use_state(|| 100.0_f64);
    let selected = use_state(|| 1_usize);
    // Per box, an index into the options above. None grows at first: that
    // would leave `justify_content` no room to place.
    let grow = use_state(|| [0_usize; 3]);
    let shrink = use_state(|| [1_usize; 3]);
    let basis = use_state(|| [0_usize; 3]);

    let mut line = Layout::flex()
        .justify_content(JUSTIFY[justify.get()].1)
        .align(ALIGN[align.get()].1);
    if cross_size.get() == 1 {
        line = line.cross_size(CrossSize::Stretch);
    }
    let layout = if direction.get() == 0 {
        line.row()
    } else {
        line.column()
    };

    let children = BOXES
        .iter()
        .enumerate()
        .map(|(index, &(name, thickness))| {
            let grow = FACTORS[grow.get()[index]];
            let shrink = FACTORS[shrink.get()[index]];
            let basis = BASIS[basis.get()[index]].1;
            let is_selected = selected.get() == index;
            let ring: Box<dyn ColorLike> = if is_selected {
                theme.color.text.primary.clone()
            } else {
                Box::new(Color::transparent())
            };
            let select = selected.clone();
            rsx! {
                <Element
                    key={name}
                    style={{
                        flex: flex()
                            .grow(grow)
                            .shrink(shrink)
                            .basis(basis.map(Length::px)),
                        padding: Padding::uniform(Length::px(10.0)).y(Length::px(thickness * 0.5)),
                        background: theme.color.primary.base.clone(),
                        color: theme.color.primary.on.clone(),
                        border: Border::uniform(Length::px(2.0), ring.as_ref()),
                        border_radius: theme.radius.md,
                        cursor: Cursor::Pointer,
                    }}
                    on_click={move |_| select.set(index)}
                >
                    <Text>{format!("{name}: grow {grow}, shrink {shrink}")}</Text>
                </Element>
            }
        })
        .collect::<Vec<_>>();

    let edited = selected.get();
    let name = BOXES[edited].0;
    let factors = ["0", "1", "2", "3"];
    let set = |property: &State<[usize; 3]>| {
        let property = property.clone();
        Callback::new(move |value| property.update(move |boxes| boxes[edited] = value))
    };

    rsx! {
        <Example>
            <Settings>
                <Choice property="layout" options={vec!["row", "column"]} selected={direction.get()} on_pick={pick(&direction)} />
                <Choice property="justify_content" options={JUSTIFY.map(|it| it.0).to_vec()} selected={justify.get()} on_pick={pick(&justify)} />
                <Choice property="align" options={ALIGN.map(|it| it.0).to_vec()} selected={align.get()} on_pick={pick(&align)} />
                <Choice property="cross_size" options={vec!["Fit", "Stretch"]} selected={cross_size.get()} on_pick={pick(&cross_size)} />
                <Amount property="gap" unit=" px" min={0.0} max={40.0} binding={gap.binding()} />
                <Amount property="container width" unit="%" min={30.0} max={100.0} binding={width.binding()} />
            </Settings>
            <Element style={{
                width: Length::percent(width.get() as f32),
                height: Length::px(236.0),
                layout: layout,
                gap: Length::px(gap.get().round() as f32),
                padding: Padding::uniform(theme.spacing.sm),
                background: theme.color.layer.raised.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                border_radius: theme.radius.md,
            }}>
                {children}
            </Element>
            <Settings>
                <Choice property={format!("{name}: grow")} options={factors.to_vec()} selected={grow.get()[edited]} on_pick={set(&grow)} />
                <Choice property={format!("{name}: shrink")} options={factors.to_vec()} selected={shrink.get()[edited]} on_pick={set(&shrink)} />
                <Choice property={format!("{name}: basis")} options={BASIS.map(|it| it.0).to_vec()} selected={basis.get()[edited]} on_pick={set(&basis)} />
            </Settings>
        </Example>
    }
}
