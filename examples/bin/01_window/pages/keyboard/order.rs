use crate::doc::{Choice, Container, Example, Settings, pick};
use crate::rfgui::style::{Border, Cursor, Layout, Length, Opacity, Padding};
use crate::rfgui::ui::{FocusEvent, FocusReason, RsxNode, component, rsx, use_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

const NAMES: [&str; 4] = ["A", "B", "C", "D"];

/// Four stops, the second of which can be taken out.
#[component]
pub fn Order() -> RsxNode {
    let (theme, _) = use_theme();
    let second = use_state(|| 0_usize);
    let status = use_state(|| String::from("Nothing here has the focus"));
    let stops = NAMES.map(|name| {
        let is_second = name == "B";
        let disabled = is_second && second.get() == 2;
        let (gained, lost) = (status.clone(), status.clone());
        rsx! {
            <Element
                key={name}
                focusable
                tab_index={(is_second && second.get() == 1).then_some(-1)}
                disabled={disabled}
                style={{
                    padding: Padding::uniform(theme.spacing.md).x(theme.spacing.xl),
                    background: theme.color.layer.surface.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.md,
                    cursor: Cursor::Pointer,
                    opacity: Opacity::new(if disabled { 0.4 } else { 1.0 }),
                }}
                on_focus={move |event: &mut FocusEvent| {
                    let how = match event.reason {
                        FocusReason::Pointer => "after a click",
                        FocusReason::Keyboard => "from the keyboard",
                        _ => "for another reason",
                    };
                    gained.set(format!("{name} has the focus, {how}"));
                }}
                on_blur={move |_| lost.set(String::from("Nothing here has the focus"))}
            >
                <Text>{name}</Text>
            </Element>
        }
    });
    rsx! {
        <Example>
            <Settings>
                <Choice property="B" options={vec!["focusable", "tab_index -1", "disabled"]} selected={second.get()} on_pick={pick(&second)} />
            </Settings>
            <Container layout={Layout::flow().row().wrap()} gap={theme.spacing.md}>
                {stops.to_vec()}
            </Container>
            <Text>{status.get()}</Text>
        </Example>
    }
}
