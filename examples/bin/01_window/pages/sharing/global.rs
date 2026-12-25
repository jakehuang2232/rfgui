use crate::doc::Example;
use crate::rfgui::style::{Align, Layout, Length};
use crate::rfgui::ui::{RsxNode, component, global_state, rsx, use_global_state};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::{Button, ButtonSize, use_theme};

#[derive(Clone, PartialEq)]
struct Starred(bool);

#[component]
fn StarButton() -> RsxNode {
    let starred = use_global_state::<Starred>();
    let is_starred = starred.get().0;
    rsx! {
        <Button size={Some(ButtonSize::Small)} on_click={move |_| starred.update(|it| it.0 = !it.0)}>
            {if is_starred { "Remove the star" } else { "Star this page" }}
        </Button>
    }
}

#[component]
fn StarStatus() -> RsxNode {
    let is_starred = use_global_state::<Starred>().get().0;
    rsx! {
        <Text>{if is_starred { "★ This page has a star" } else { "☆ No star yet" }}</Text>
    }
}

/// Two components that pass nothing to each other.
#[component]
pub fn Starring() -> RsxNode {
    let (theme, _) = use_theme();
    global_state(|| Starred(false));
    rsx! {
        <Example>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flow().row().wrap().align(Align::Center),
                gap: theme.spacing.md,
            }}>
                <StarButton />
                <StarStatus />
            </Element>
        </Example>
    }
}
