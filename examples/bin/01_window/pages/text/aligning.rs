use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Layout, Length, TextAlign};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;

const ALIGNS: [(&str, TextAlign); 3] = [
    ("Left", TextAlign::Left),
    ("Center", TextAlign::Center),
    ("Right", TextAlign::Right),
];

#[component]
pub fn Aligning() -> RsxNode {
    let align = use_state(|| 1_usize);
    rsx! {
        <Example>
            <Settings>
                <Choice property="text_align" options={ALIGNS.map(|it| it.0).to_vec()} selected={align.get()} on_pick={pick(&align)} />
            </Settings>
            <Container layout={Layout::flow().column()} width={Length::px(320.0)}>
                <Text style={{ text_align: ALIGNS[align.get()].1 }}>
                    {"Your changes have been saved. You can close this window now, or go on with the next chapter."}
                </Text>
            </Container>
        </Example>
    }
}
