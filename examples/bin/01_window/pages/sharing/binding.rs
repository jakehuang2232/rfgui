use crate::doc::Example;
use crate::rfgui::style::{Align, Layout, Length};
use crate::rfgui::ui::{Binding, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, NumberField, Slider, use_theme};

/// Reads the shared value and changes it, without knowing who else does.
#[component]
fn Presets(volume: &Binding<f64>) -> RsxNode {
    let buttons = [("Mute", 0.0), ("Half", 50.0), ("Full", 100.0)]
        .iter()
        .map(|&(name, value)| {
            let current = volume.get();
            let volume = volume.clone();
            rsx! {
                <Button
                    key={name}
                    size={Some(ButtonSize::Small)}
                    variant={Some(ButtonVariant::Outlined)}
                    disabled={Some(current == value)}
                    on_click={move |_| volume.set(value)}
                >
                    {name}
                </Button>
            }
        })
        .collect::<Vec<_>>();
    rsx! {
        <Element style={{ layout: Layout::flow().row(), gap: Length::px(4.0) }}>{buttons}</Element>
    }
}

/// Three controls and a text for one number.
#[component]
pub fn SharedBinding() -> RsxNode {
    let (theme, _) = use_theme();
    let volume = use_state(|| 40.0_f64);
    rsx! {
        <Example>
            <Text>{format!("The state is kept here: volume {:.0}", volume.get())}</Text>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <Element style={{ width: Length::px(240.0) }}>
                    <Slider binding={volume.binding()} min={0.0} max={100.0} />
                </Element>
                <Element style={{ width: Length::px(210.0) }}>
                    <NumberField::<f64> binding={volume.binding()} min=0.0 max=100.0 step=1.0 label="percent" />
                </Element>
                <Presets volume={volume.binding()} />
            </Element>
        </Example>
    }
}
