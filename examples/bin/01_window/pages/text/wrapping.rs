use crate::doc::{Amount, Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{FontVariant, Layout, Length, TextWrap};
use crate::rfgui::ui::{RsxNode, component, rsx, use_state};
use crate::rfgui::view::Text;

const WRAPS: [(&str, TextWrap, FontVariant); 3] = [
    ("Wrap", TextWrap::Wrap, FontVariant::NORMAL),
    ("NoWrap", TextWrap::NoWrap, FontVariant::NORMAL),
    (
        "NoWrap with ellipsis",
        TextWrap::NoWrap,
        FontVariant::new().ellipsis(),
    ),
];

#[component]
pub fn Wrapping() -> RsxNode {
    let wrap = use_state(|| 0_usize);
    let width = use_state(|| 340.0_f64);
    let (_, text_wrap, font_variant) = WRAPS[wrap.get()];
    rsx! {
        <Example>
            <Settings>
                <Choice property="text_wrap" options={WRAPS.map(|it| it.0).to_vec()} selected={wrap.get()} on_pick={pick(&wrap)} />
                <Amount property="container width" unit=" px" min={120.0} max={640.0} binding={width.binding()} />
            </Settings>
            <Container layout={Layout::flow().column()} width={Length::px(width.get().round() as f32)}>
                <Text style={{ text_wrap: text_wrap, font_variant: font_variant }}>
                    {"English breaks between words. 中文在字與字之間換行，標點不會跑到行首。日本語も同じです。한국어도 됩니다. Emoji such as 🚀 and 👩‍🚀 share the line."}
                </Text>
            </Container>
        </Example>
    }
}
