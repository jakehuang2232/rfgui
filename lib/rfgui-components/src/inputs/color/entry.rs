//! A small field that shows a part of a color as text. The picker fades it when
//! it is disabled.
use super::edit::Edit;
use crate::keyboard::focused_key;
use crate::use_theme;
use rfgui::platform::Key;
use rfgui::style::{Border, JustifyContent, Layout, Length, Padding, flex};
use rfgui::ui::{
    AriaRole, BlurHandlerProp, FocusRing, RsxNode, Semantics, TextChangeEvent,
    TextChangeHandlerProp, component, on_key_down, rsx, use_state,
};
use rfgui::view::{Element, Text, TextArea};
use std::rc::Rc;

type Write = Rc<dyn Fn(&str, bool)>;

/// What an [`Entry`] is for.
#[derive(Clone)]
pub(super) struct EntryUse {
    /// Shown below it.
    pub caption: &'static str,
    /// Its name for assistive technology.
    pub name: &'static str,
    /// What it shows while nobody edits it.
    pub text: String,
    /// Takes over what was typed if it makes sense. `true` once the user is
    /// done with it, and `false` after each key.
    pub write: Write,
    /// Up and down, for a number.
    pub step: Option<Rc<dyn Fn(f32)>>,
}

#[component]
pub(super) fn Entry(edit: &Edit, of: &EntryUse, grow: f32) -> RsxNode {
    let theme = use_theme().0;
    let draft = use_state(|| None::<String>).binding();
    let finish = {
        let (draft, write, edit) = (draft.clone(), of.write.clone(), edit.clone());
        Rc::new(move || {
            if let Some(typed) = draft.get_committed() {
                draft.set(None);
                write(&typed, true);
                edit.end();
            }
        })
    };
    let change = {
        let (draft, write) = (draft.clone(), of.write.clone());
        TextChangeHandlerProp::new(move |event: &mut TextChangeEvent| {
            draft.set(Some(event.value.clone()));
            write(&event.value, false);
        })
    };
    let blur = {
        let finish = finish.clone();
        BlurHandlerProp::new(move |_| finish())
    };
    let keys = {
        let step = of.step.clone();
        on_key_down(move |event| {
            let by = match focused_key(event) {
                Some(Key::Enter | Key::NumberPadEnter) => 0.0,
                Some(Key::ArrowUp) => 1.0,
                Some(Key::ArrowDown) => -1.0,
                Some(Key::PageUp) => 10.0,
                Some(Key::PageDown) => -10.0,
                _ => return,
            };
            finish();
            if let Some(step) = step.as_ref().filter(|_| by != 0.0) {
                step(by);
            }
            event.meta.mark_handled();
            event.meta.stop_propagation();
        })
    };
    let ring = FocusRing::new(theme.color.primary.base.to_color(), 2);
    rsx! {
        <Element style={{
            flex: flex().grow(grow).shrink(1.0).basis(Length::Zero),
            min_width: Length::Zero,
            layout: Layout::flow().column().no_wrap(),
            gap: Length::px(2.0),
        }}>
            <Element focus_within_ring={ring} style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row(),
                padding: Padding::new().x(Length::px(4.0)),
                border: theme.component.input.border.clone(),
                border_radius: theme.component.input.radius,
                background: theme.color.layer.surface.clone(),
                selection: {
                    background: theme.color.text.primary_selection_background.clone(),
                },
            }}>
                <TextArea
                    semantics={Semantics::new(AriaRole::TextBox).label(of.name)}
                    focus_ring={FocusRing::NONE}
                    style={{ flex: flex().grow(1.0).shrink(1.0).basis(Length::Zero) }}
                    multiline={false}
                    read_only={edit.disabled}
                    content={draft.get().unwrap_or_else(|| of.text.clone())}
                    on_focus={|event| event.meta.target().select_all()}
                    on_change={change}
                    on_blur={blur}
                    on_key_down={keys}
                />
            </Element>
            <Element style={{
                width: Length::percent(100.0),
                layout: Layout::flex().row().justify_content(JustifyContent::Center),
            }}>
                <Text semantics={Semantics::new(AriaRole::Presentation)} style={{
                    font_size: theme.typography.size.xs,
                    color: theme.color.text.secondary.clone(),
                }}>{of.caption}</Text>
            </Element>
        </Element>
    }
}

/// The outline of what shows a color.
pub(super) fn outline() -> Border {
    let theme = use_theme().0;
    Border::uniform(Length::px(1.0), theme.color.border.as_ref())
}
