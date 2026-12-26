use crate::rfgui::style::{Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::{Radio, RadioGroup, use_theme};
use crate::showcase::{Caption, Demo};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Delivery {
    Standard,
    Express,
    Pickup,
}

#[component]
pub fn Radios() -> RsxNode {
    let (theme, _) = use_theme();
    let delivery = use_state(|| Delivery::Standard);
    let stars = use_state(|| 3);
    rsx! {
        <Demo
            title="Radio"
            description="A group holds one value of any type, such as an enum. Tab stops at the group once, and the arrow keys choose."
        >
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.xl,
            }}>
                <RadioGroup::<Delivery> label="Delivery" binding={delivery.binding()}>
                    <Radio::<Delivery> value={Delivery::Standard} label="Standard" />
                    <Radio::<Delivery> value={Delivery::Express} label="Express" />
                    <Radio::<Delivery> value={Delivery::Pickup} label="Pick up, sold out" disabled />
                </RadioGroup>
                <RadioGroup::<i32> label="Stars" binding={stars.binding()} row>
                    {(1..=5).map(|star| rsx! {
                        <Radio::<i32> key={star} value={star} label={star.to_string()} />
                    }).collect::<Vec<_>>()}
                </RadioGroup>
            </Element>
            <Caption text={format!("delivery={:?} stars={}", delivery.get(), stars.get())} />
        </Demo>
    }
}
