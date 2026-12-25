use super::frame::Frame;
use crate::doc::Example;
use crate::rfgui::style::{Layout, Length, flex};
use crate::rfgui::ui::{FocusRing, NodeRef, RsxNode, component, rsx, use_node_ref, use_state};
use crate::rfgui::view::{Element, TextArea};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};

const TEXT: &str = "The quick brown fox jumps over the lazy dog.
It looks back once.
Then it runs up the hill,
past the old mill,
through the wet grass,
under the fence,
over the stream,
and into the wood.
The dog did not even wake up.";

/// Where "fox" is in the first line.
const FOX: (usize, usize) = (16, 19);

const COMMANDS: [(&str, fn(&NodeRef)); 4] = [
    ("Focus", |_| {}),
    ("Select all", |field| field.select_all()),
    ("Select the fox", |field| field.select_range(FOX.0, FOX.1)),
    ("Scroll to the end", |field| {
        field.scroll_to(0.0, f32::INFINITY)
    }),
];

#[component]
pub fn Commands() -> RsxNode {
    let (theme, _) = use_theme();
    let field = use_node_ref();
    let content = use_state(|| String::from(TEXT));
    let buttons = COMMANDS.map(|(label, command)| {
        let field = field.clone();
        rsx! {
            <Button
                key={label}
                size={Some(ButtonSize::Small)}
                variant={Some(ButtonVariant::Outlined)}
                on_click={move |_| {
                    // The click gave the focus to the button.
                    field.focus();
                    command(&field);
                }}
            >
                {label}
            </Button>
        }
    });
    rsx! {
        <Example>
            <Element style={{ layout: Layout::flow().row().wrap(), gap: theme.spacing.sm }}>
                {buttons.to_vec()}
            </Element>
            <Frame height={Some(Length::px(110.0))}>
                <TextArea node_ref={field} focus_ring={FocusRing::NONE} style={{ flex: flex().grow(1.0) }} binding={content.binding()} />
            </Frame>
        </Example>
    }
}
