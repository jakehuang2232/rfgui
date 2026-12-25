use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Border, JustifyContent, Layout, Length, Padding, flex};
use crate::rfgui::ui::{Provider, RsxNode, component, rsx, use_context_expect, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// The unit to show temperatures in.
#[derive(Clone, Copy)]
enum Unit {
    Celsius,
    Fahrenheit,
}

/// One reading. It gets the unit from the closest provider.
#[component]
fn Temperature(city: &str, celsius: f32) -> RsxNode {
    let shown = match use_context_expect::<Unit>() {
        Unit::Celsius => format!("{celsius:.0} °C"),
        Unit::Fahrenheit => format!("{:.0} °F", celsius * 1.8 + 32.0),
    };
    rsx! {
        <Element style={{
            width: Length::percent(100.0),
            layout: Layout::flex().row().justify_content(JustifyContent::SpaceBetween),
        }}>
            <Text>{city}</Text>
            <Text>{shown}</Text>
        </Element>
    }
}

/// A list of readings that knows nothing about units.
#[component]
fn Region(name: &str, cities: &Vec<(&'static str, f32)>) -> RsxNode {
    let (theme, _) = use_theme();
    let readings = cities
        .iter()
        .map(|&(city, celsius)| rsx! { <Temperature key={city} city={city} celsius={celsius} /> })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{
            flex: flex().grow(1.0).basis(Length::Zero),
            layout: Layout::flow().column().no_wrap(),
            gap: theme.spacing.xs,
            padding: Padding::uniform(theme.spacing.md),
            background: theme.color.layer.raised.clone(),
            border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
            border_radius: theme.radius.md,
        }}>
            <Text style={{ color: theme.color.text.secondary.clone() }}>{name}</Text>
            {readings}
        </Element>
    }
}

/// A provider around everything, and one more around a part of it.
#[component]
pub fn Units() -> RsxNode {
    let (theme, _) = use_theme();
    let unit = use_state(|| 0_usize);
    let inner = use_state(|| 0_usize);
    let outer_unit = [Unit::Celsius, Unit::Fahrenheit][unit.get()];
    let america = rsx! {
        <Region name="America" cities={vec![("New York", 12.0), ("Lima", 21.0)]} />
    };
    let america = if inner.get() == 1 {
        rsx! { <Provider::<Unit> value={Unit::Fahrenheit}>{america}</Provider> }
    } else {
        america
    };
    rsx! {
        <Example>
            <Settings>
                <Choice property="provider around both lists" options={vec!["Celsius", "Fahrenheit"]} selected={unit.get()} on_pick={pick(&unit)} />
                <Choice property="provider around America" options={vec!["none", "Fahrenheit"]} selected={inner.get()} on_pick={pick(&inner)} />
            </Settings>
            <Provider::<Unit> value={outer_unit}>
                <Element style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex().row(),
                    gap: theme.spacing.md,
                }}>
                    <Region name="Asia" cities={vec![("Taipei", 24.0), ("Tokyo", 17.0)]} />
                    {america}
                </Element>
            </Provider>
        </Example>
    }
}
