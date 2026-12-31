use crate::rfgui::style::{Color, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Element;
use crate::rfgui_components::{
    ColorField, ColorPicker, ColorPickerArea, ColorWheel, ColorWheelShape, use_theme,
};
use crate::showcase::{Caption, Demo};
use std::rc::Rc;

#[component]
pub fn Colors() -> RsxNode {
    let (theme, _) = use_theme();
    let color = use_state(|| Color::rgb(64, 156, 217));
    let swatches = use_state(|| {
        vec![
            Color::rgb(239, 68, 68),
            Color::rgb(249, 115, 22),
            Color::rgb(234, 179, 8),
            Color::rgb(34, 197, 94),
            Color::rgb(59, 130, 246),
            Color::rgba(139, 92, 246, 128),
        ]
    });
    let add: Rc<dyn Fn(Color)> = {
        let swatches = swatches.binding();
        Rc::new(move |color| {
            swatches.update(move |swatches| {
                if !swatches.contains(&color) {
                    swatches.push(color);
                }
            });
        })
    };
    rsx! {
        <Demo
            title="ColorPicker, ColorWheel and ColorField"
            description="All of them hold the same color. Drag in a wheel or a rectangle, type HEX, RGB, HSL or HSV, or choose a swatch; the plus button adds one. A ColorField opens the picker in a popup. Everything works with the keyboard as well."
        >
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap(),
                gap: theme.spacing.xl,
            }}>
                <ColorPicker label="Color" binding={color.binding()}
                    swatches={swatches.get()} on_add_swatch={add} />
                <ColorPicker label="Color" binding={color.binding()} area={ColorPickerArea::Rectangle} />
                <Element style={{ layout: Layout::flow().column().no_wrap(), gap: theme.spacing.md }}>
                    <ColorField label="Accent color" binding={color.binding()}
                        area={ColorPickerArea::Rectangle} swatches={swatches.get()} />
                    <Caption text="A smaller wheel with a square" />
                    <ColorWheel label="Color" size=140.0 shape={ColorWheelShape::Square}
                        binding={color.binding()} />
                </Element>
            </Element>
        </Demo>
    }
}
