use super::frame::Frame;
use crate::doc::{Choice, Example, Settings, pick};
use crate::rfgui::style::{Length, flex};
use crate::rfgui::ui::{FocusRing, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Text, TextArea};
use crate::rfgui_components::use_theme;

const LIMITS: [(&str, Option<i64>); 2] = [("none", None), ("40", Some(40))];

#[component]
pub fn Field() -> RsxNode {
    let (theme, _) = use_theme();
    let content = use_state(|| {
        String::from(
            "A field can hold one line or a thousand. This line is long enough to show what wrapping does.",
        )
    });
    let multiline = use_state(|| 1_usize);
    let wrap = use_state(|| 1_usize);
    let read_only = use_state(|| 0_usize);
    let limit = use_state(|| 0_usize);
    let height = (multiline.get() == 1).then_some(Length::px(120.0));
    let switch = || vec!["off", "on"];
    rsx! {
        <Example>
            <Settings>
                <Choice property="multiline" options={switch()} selected={multiline.get()} on_pick={pick(&multiline)} />
                <Choice property="auto_wrap" options={switch()} selected={wrap.get()} on_pick={pick(&wrap)} />
                <Choice property="read_only" options={switch()} selected={read_only.get()} on_pick={pick(&read_only)} />
                <Choice property="max_length" options={LIMITS.map(|it| it.0).to_vec()} selected={limit.get()} on_pick={pick(&limit)} />
            </Settings>
            <Frame height={height}>
                <TextArea
                    focus_ring={FocusRing::NONE}
                    style={{ flex: flex().grow(1.0) }}
                    binding={content.binding()}
                    multiline={multiline.get() == 1}
                    auto_wrap={wrap.get() == 1}
                    read_only={read_only.get() == 1}
                    max_length={LIMITS[limit.get()].1}
                    placeholder="Type something"
                />
            </Frame>
            <Text style={{ color: theme.color.text.secondary.clone() }}>
                {format!("{} characters", content.get().chars().count())}
            </Text>
        </Example>
    }
}
