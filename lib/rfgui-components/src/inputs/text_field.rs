use crate::{ContextMenu, use_theme};
use rfgui::platform::Key;
use rfgui::style::{Align, Border, Layout, Length, Padding, flex};
use rfgui::ui::{
    AriaRole, Binding, FocusRing, NodeRef, RsxComponent, RsxNode, Semantics, TextChangeEvent,
    on_click, on_key_down, props, rsx, use_node_ref, use_state,
};
use rfgui::view::{Element, Text, TextArea};
use std::rc::Rc;

/// A field for one line of text, as wide as its parent. It shows a label
/// above, and a hint or what is wrong below.
///
/// For more lines, put a [`TextArea`] in a box of your own.
pub struct TextField;

#[derive(Clone)]
#[props]
pub struct TextFieldProps {
    /// Shown above the field. Clicking it focuses the field.
    pub label: Option<String>,
    /// Names the field for assistive technology when it has no `label`.
    pub accessible_name: Option<String>,
    /// Holds the text: the field reads it and writes each edit to it.
    pub binding: Option<Binding<String>>,
    /// The initial text when there is no `binding`; later changes are
    /// ignored, so use `binding` to set the text from outside.
    pub value: Option<String>,
    /// Shown in the field while it is empty.
    pub placeholder: Option<String>,
    /// Shown below the field.
    pub hint: Option<String>,
    /// What is wrong with the text. Shown in place of the `hint`, and turns
    /// the outline to the error color.
    pub error: Option<String>,
    /// Shown at the left end of the field.
    pub start_icon: Option<RsxNode>,
    /// Shown at the right end of the field, such as a button that clears it.
    pub end_icon: Option<RsxNode>,
    /// Neither takes the focus nor changes, and uses the disabled colors.
    pub disabled: Option<bool>,
    /// The text can be selected and copied, but not changed.
    pub read_only: Option<bool>,
    /// Focuses the field when it appears.
    pub auto_focus: Option<bool>,
    /// Most characters the text may have.
    pub max_length: Option<i64>,
    /// Binds the part that takes the focus, for example to focus it from a
    /// button.
    pub node_ref: Option<NodeRef>,
    /// Called with the new text after each edit.
    pub on_change: Option<Rc<dyn Fn(&str)>>,
    /// Called with the text when the user presses Enter.
    pub on_submit: Option<Rc<dyn Fn(&str)>>,
}

impl RsxComponent<TextFieldProps> for TextField {
    fn render(props: &TextFieldProps, _children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let input = &theme.component.input;
        let own_text = use_state(|| props.value.clone().unwrap_or_default());
        let own_ref = use_node_ref();
        let binding = props.binding.clone().unwrap_or_else(|| own_text.binding());
        let node_ref = props.node_ref.clone().unwrap_or(own_ref);
        let disabled = props.disabled.unwrap_or(false);
        let error = props.error.is_some();

        let accent = if error {
            &theme.color.error.base
        } else {
            &theme.color.primary.base
        };
        let ring = FocusRing::new(accent.to_style_color().to_color(), 2);
        let border = if error {
            Border::uniform(Length::px(1.0), theme.color.error.base.as_ref())
        } else {
            input.border.clone()
        };
        let quiet = if disabled {
            &theme.color.text.disabled
        } else {
            &theme.color.text.secondary
        };

        let label = props.label.as_ref().map(|label| {
            let field = node_ref.clone();
            rsx! {
                <Element on_click={on_click(move |_| field.focus())}>
                    <Text semantics={Semantics::new(AriaRole::Presentation)} style={{
                        font_size: theme.typography.size.sm,
                        color: quiet.clone(),
                    }}>{label.clone()}</Text>
                </Element>
            }
        });
        let message = props.error.as_ref().or(props.hint.as_ref());
        let below = message.map(|message| {
            let color = if error {
                &theme.color.error.base
            } else {
                quiet
            };
            rsx! {
                <Text semantics={Semantics::new(AriaRole::Presentation)} style={{
                    font_size: theme.typography.size.xs,
                    color: color.clone(),
                }}>{message.clone()}</Text>
            }
        });
        let semantics = Semantics {
            label: props.label.clone().or(props.accessible_name.clone()),
            description: message.cloned(),
            ..Semantics::new(AriaRole::TextBox)
        };
        let change = props.on_change.clone().map(|on_change| {
            rfgui::ui::TextChangeHandlerProp::new(move |event: &mut TextChangeEvent| {
                on_change(&event.value);
            })
        });
        let key_down = props.on_submit.clone().map(|on_submit| {
            let binding = binding.clone();
            on_key_down(move |event| {
                let enter = matches!(event.key.key, Key::Enter | Key::NumberPadEnter);
                if enter && !event.key.is_composing && event.key.modifiers.keys_only().is_empty() {
                    on_submit(&binding.get_committed());
                    event.meta.mark_handled();
                    event.meta.stop_propagation();
                }
            })
        });
        rsx! {
            <Element disabled={disabled} style={{
                width: Length::percent(100.0),
                layout: Layout::flow().column().no_wrap(),
                gap: theme.spacing.xs,
            }}>
                {label}
                <Element focus_within_ring={ring} style={{
                    width: Length::percent(100.0),
                    layout: Layout::flex().row().align(Align::Center),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.xs).x(theme.spacing.sm),
                    border: border,
                    border_radius: input.radius,
                    font_size: theme.typography.size.sm,
                    color: if disabled { theme.color.text.disabled.clone() } else { theme.color.text.primary.clone() },
                    background: if disabled {
                        theme.color.state.disabled.clone()
                    } else {
                        theme.color.layer.surface.clone()
                    },
                    selection: {
                        background: theme.color.text.primary_selection_background.clone(),
                    },
                }}>
                    {props.start_icon.clone()}
                    <ContextMenu style={{ flex: flex().grow(1.0).shrink(1.0).basis(Length::Zero), min_width: Length::Zero }}>
                        <TextArea
                            node_ref={node_ref}
                            semantics={semantics}
                            focus_ring={FocusRing::NONE}
                            auto_focus={props.auto_focus.unwrap_or(false)}
                            style={{ width: Length::percent(100.0) }}
                            multiline={false}
                            read_only={disabled || props.read_only.unwrap_or(false)}
                            max_length={props.max_length}
                            placeholder={props.placeholder.clone()}
                            binding={binding}
                            on_change={change}
                            on_key_down={key_down}
                        />
                    </ContextMenu>
                    {props.end_icon.clone()}
                </Element>
                {below}
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for TextField {
    type Props = __TextFieldPropsInit;
    type StrictProps = TextFieldProps;
    const ACCEPTS_CHILDREN: bool = false;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<TextFieldProps>>::render(&props, children)
    }
}
