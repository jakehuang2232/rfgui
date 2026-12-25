use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{FontSize, Layout};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;

const LINE_HEIGHTS: [(&str, f64); 4] = [("1", 1.0), ("1.25", 1.25), ("1.5", 1.5), ("2", 2.0)];
const WEIGHTS: [(&str, u16); 4] = [("300", 300), ("400", 400), ("500", 500), ("700", 700)];

#[component]
pub fn Reading() -> RsxNode {
    let size = use_state(|| 18.0_f64);
    let line_height = use_state(|| 2_usize);
    let weight = use_state(|| 1_usize);
    rsx! {
        <Example>
            <Settings>
                <Choice property="font_weight" options={WEIGHTS.map(|it| it.0).to_vec()} selected={weight.get()} on_pick={pick(&weight)} />
                <Amount property="font_size" unit=" px" min={10.0} max={40.0} binding={size.binding()} />
                <Choice property="line_height" options={LINE_HEIGHTS.map(|it| it.0).to_vec()} selected={line_height.get()} on_pick={pick(&line_height)} />
            </Settings>
            <Container layout={Layout::flow().column()}>
                <Text style={{
                    font_size: FontSize::px(size.get().round() as f32),
                    font_weight: WEIGHTS[weight.get()].1,
                    line_height: LINE_HEIGHTS[line_height.get()].1,
                }}>
                    {"The lighthouse keeper wrote down every ship that passed. In forty years he never missed one, and he never learned where any of them went."}
                </Text>
            </Container>
        </Example>
    }
}
