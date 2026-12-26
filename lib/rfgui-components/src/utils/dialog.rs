use crate::use_theme;
use rfgui::platform::Key;
use rfgui::style::{
    Align, Anchor, Border, ClipMode, Color, FontWeight, JustifyContent, Layout, Length, Operator,
    Padding, Position, ScrollDirection,
};
use rfgui::ui::{
    AriaRole, Binding, FocusRing, RsxComponent, RsxNode, Semantics, Shortcut, ShortcutMap,
    on_pointer_down, props, rsx,
};
use rfgui::view::{Element, Text};
use std::rc::Rc;

/// Asks or tells something in the middle of the window, and keeps the user
/// from everything behind it while `open` holds true.
///
/// Tab stays within the dialog, and the focus returns to where it was once it
/// closes. Escape and a press beside the dialog close it, unless it is
/// `persistent`.
///
/// ```ignore
/// rsx! {
///     <Dialog open={open.binding()} title="Delete the draft?" actions={rsx! {
///         <Button on_click={move |_| delete()}>Delete</Button>
///     }}>
///         <Text>It cannot be brought back.</Text>
///     </Dialog>
/// }
/// ```
pub struct Dialog;

#[derive(Clone)]
#[props]
pub struct DialogProps {
    /// Whether the dialog shows. It sets this to false when the user closes
    /// it. The `actions` have to do so themselves.
    pub open: Binding<bool>,
    /// Shown at the top, and names the dialog for assistive technology.
    pub title: String,
    /// Shown at the bottom right, for example the buttons that answer.
    pub actions: Option<RsxNode>,
    /// How wide it is where the window has the room. Defaults to 400.
    pub width: Option<f64>,
    /// Escape and a press beside the dialog do nothing, so that the user has
    /// to pick one of the `actions`.
    pub persistent: Option<bool>,
    /// Called after the user closed it with Escape or a press beside it.
    pub on_dismiss: Option<Rc<dyn Fn()>>,
}

impl RsxComponent<DialogProps> for Dialog {
    fn render(props: &DialogProps, children: Vec<RsxNode>) -> RsxNode {
        let theme = use_theme().0;
        let open = props.open.snapshot();
        if !open.get() {
            return RsxNode::fragment(vec![]);
        }
        let persistent = props.persistent.unwrap_or(false);
        let on_dismiss = props.on_dismiss.clone();
        let dismiss = Rc::new(move || {
            if !persistent {
                open.set(false);
                if let Some(on_dismiss) = &on_dismiss {
                    on_dismiss();
                }
            }
        });
        let shortcuts = {
            let dismiss = dismiss.clone();
            ShortcutMap::new().bind(Shortcut::plain(Key::Escape), move |_| dismiss())
        };
        let press = on_pointer_down(move |event| {
            if event.meta.target_id() == event.meta.current_target_id() {
                event.meta.suppress_focus_change();
                dismiss();
            }
        });
        let without = |whole, part| Length::calc(whole, Operator::subtract, Length::px(part));
        let actions = props.actions.clone().map(|actions| {
            rsx! {
                <Element style={{
                    width: Length::percent(100.0),
                    layout: Layout::flow().row().wrap().justify_content(JustifyContent::End),
                    gap: theme.spacing.sm,
                }}>{actions}</Element>
            }
        });
        rsx! {
            // The whole window takes part in the dialog, so that presses beside
            // the panel arrive here.
            <Element
                modal
                focusable
                tab_index={-1}
                focus_ring={FocusRing::NONE}
                semantics={Semantics::new(AriaRole::Dialog).label(props.title.clone())}
                shortcuts={shortcuts}
                on_pointer_down={press}
                style={{
                    position: Position::absolute()
                        .anchor(Anchor::Viewport)
                        .left(Length::Zero)
                        .top(Length::Zero)
                        .clip(ClipMode::Viewport),
                    width: Length::vw(100.0),
                    height: Length::vh(100.0),
                    layout: Layout::flex().row().align(Align::Center).justify_content(JustifyContent::Center),
                    background: Color::rgba(0, 0, 0, 128),
                    color: theme.color.text.primary.clone(),
                    font_size: theme.typography.size.sm,
                }}
            >
                <Element style={{
                    width: Length::px(props.width.unwrap_or(400.0) as f32),
                    max_width: without(Length::vw(100.0), 48.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.md,
                    padding: Padding::uniform(theme.spacing.lg),
                    background: theme.color.layer.surface.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.border.as_ref()),
                    border_radius: theme.radius.lg,
                    box_shadow: vec![theme.shadow.level_3],
                }}>
                    <Text semantics={Semantics::new(AriaRole::Heading)} style={{
                        font_size: theme.typography.size.lg,
                        font_weight: FontWeight::medium(),
                    }}>{props.title.clone()}</Text>
                    <Element style={{
                        width: Length::percent(100.0),
                        // Leaves room for the title and the actions, which stay
                        // in place while this scrolls.
                        max_height: without(Length::vh(100.0), 200.0),
                        layout: Layout::flow().column().no_wrap(),
                        gap: theme.spacing.md,
                        scroll_direction: ScrollDirection::Vertical,
                    }}>
                        {children}
                    </Element>
                    {actions}
                </Element>
            </Element>
        }
    }
}

#[rfgui::ui::component]
impl rfgui::ui::RsxTag for Dialog {
    type Props = __DialogPropsInit;
    type StrictProps = DialogProps;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<rfgui::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<DialogProps>>::render(&props, children)
    }
}
