use crate::doc::{Container, Example};
use crate::rfgui::style::{Border, Layout, Length, Padding, Transition, TransitionProperty};
use crate::rfgui::ui::{RsxNode, State, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

const PLANETS: [&str; 8] = [
    "Mercury", "Venus", "Earth", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune",
];

/// The planets by their size.
const LARGEST_FIRST: [&str; 8] = [
    "Jupiter", "Saturn", "Uranus", "Neptune", "Earth", "Venus", "Mars", "Mercury",
];

#[component]
pub fn Moving() -> RsxNode {
    let (theme, _) = use_theme();
    let order = use_state(|| PLANETS);
    let sorts = [
        ("From the sun", PLANETS),
        ("By size", LARGEST_FIRST),
        ("By name", {
            let mut names = PLANETS;
            names.sort_unstable();
            names
        }),
    ];
    let button = |label: &'static str, sorted: [&'static str; 8], order: State<_>| {
        rsx! {
            <Button
                key={label}
                size={Some(ButtonSize::Small)}
                variant={Some(ButtonVariant::Outlined)}
                on_click={move |_| order.set(sorted)}
            >
                {label}
            </Button>
        }
    };
    let buttons = sorts.map(|(label, sorted)| button(label, sorted, order.clone()));
    let planets = order.get().map(|name| {
        rsx! {
            <Element key={name} style={{
                padding: Padding::uniform(theme.spacing.sm).x(theme.spacing.lg),
                background: theme.color.layer.surface.clone(),
                border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                border_radius: theme.radius.md,
                transition: [
                    Transition::new(TransitionProperty::Position, 500).ease_in_out(),
                ],
            }}>
                <Text>{name}</Text>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: theme.spacing.sm }}>
                {buttons.to_vec()}
            </Element>
            <Container layout={Layout::flow().row().wrap()} width={Length::px(440.0)}>
                {planets.to_vec()}
            </Container>
        </Example>
    }
}
