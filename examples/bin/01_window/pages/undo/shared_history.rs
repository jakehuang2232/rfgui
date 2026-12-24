use crate::rfgui::style::{Align, Border, Color, Layout, Length, Padding, flex};
use crate::rfgui::ui::{
    Binding, ClickEvent, RsxNode, UndoManager, component, rsx, use_context_expect, use_state,
    use_undo_manager,
};
use crate::rfgui::view::{Element, TextArea};
use crate::rfgui_components::material_symbol::{RedoIcon, UndoIcon};
use crate::rfgui_components::{Button, ButtonSize, ButtonVariant, use_theme};
use crate::showcase::Demo;

const COLORS: [(&str, Color); 3] = [
    ("Amber", Color::rgb(229, 192, 123)),
    ("Teal", Color::rgb(86, 182, 194)),
    ("Rose", Color::rgb(224, 108, 117)),
];

/// Writes `to`, and records how to go back.
fn change<T: Clone + PartialEq + 'static>(
    undo: &UndoManager,
    name: &str,
    value: &Binding<T>,
    to: T,
) {
    let from = value.get_committed();
    if from == to {
        return;
    }
    value.set(to.clone());
    let (undone, redone) = (value.clone(), value.clone());
    undo.register(
        name,
        move || undone.set(from.clone()),
        move || redone.set(to.clone()),
    );
}

/// Undo and redo as a menu would show them: named after the step, and off
/// when there is none.
#[component]
fn UndoButtons() -> RsxNode {
    let (theme, _) = use_theme();
    let manager = use_context_expect::<UndoManager>();
    let label = |action: &str, step: Option<String>| match step {
        Some(step) => format!("{action} {step}"),
        None => action.to_string(),
    };
    let (undo, redo) = (manager.clone(), manager.clone());
    rsx! {
        <Element style={{
            layout: Layout::flow().row().wrap(),
            gap: theme.spacing.sm,
        }}>
            <Button
                size={Some(ButtonSize::Small)}
                variant={Some(ButtonVariant::Outlined)}
                disabled={!manager.can_undo()}
                start_icon={rsx! { <UndoIcon style={{ font_size: theme.typography.size.sm }} /> }}
                on_click={move |_: &mut ClickEvent| undo.undo()}
            >{label("Undo", manager.undo_name())}</Button>
            <Button
                size={Some(ButtonSize::Small)}
                variant={Some(ButtonVariant::Outlined)}
                disabled={!manager.can_redo()}
                start_icon={rsx! { <RedoIcon style={{ font_size: theme.typography.size.sm }} /> }}
                on_click={move |_: &mut ClickEvent| redo.redo()}
            >{label("Redo", manager.redo_name())}</Button>
        </Element>
    }
}

#[component]
pub fn SharedHistory() -> RsxNode {
    let (theme, _) = use_theme();
    let undo = use_undo_manager();
    let color = use_state(|| 0_usize);
    let title = use_state(|| String::from("Trip to Kyoto"));
    let note = use_state(|| String::from("Book the train.\nPack an umbrella."));

    let swatches = COLORS.iter().enumerate().map(|(index, (name, _))| {
        let (undo, color) = (undo.clone(), color.binding());
        let variant = match index == color.get() {
            true => ButtonVariant::Contained,
            false => ButtonVariant::Outlined,
        };
        rsx! {
            <Button
                key={index}
                size={Some(ButtonSize::Small)}
                variant={Some(variant)}
                on_click={move |_: &mut ClickEvent| change(&undo, "Color", &color, index)}
            >{*name}</Button>
        }
    });
    let clear = {
        let (undo, title, note) = (undo.clone(), title.binding(), note.binding());
        move |_: &mut ClickEvent| {
            change(&undo, "Clear", &title, String::new());
            change(&undo, "Clear", &note, String::new());
        }
    };
    let accent = COLORS[color.get()].1;

    rsx! {
        <Demo
            title="One history for a card"
            description="Everything inside an UndoManager shares one history: typing in either field, and the commands of the buttons. Clear changes both fields and is still one step. Press Cmd+Z or Ctrl+Z with the focus in the card."
        >
            <UndoManager manager={undo.clone()}>
                <UndoButtons />
                <Element style={{
                    width: Length::px(360.0),
                    layout: Layout::flex().column(),
                    gap: theme.spacing.sm,
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.background.base.clone(),
                    border: Border::uniform(Length::px(2.0), &accent),
                    border_radius: theme.radius.md,
                }}>
                    <TextArea
                        style={{
                            color: theme.color.text.primary.clone(),
                            font_size: theme.typography.size.md,
                        }}
                        multiline={false}
                        placeholder="Title"
                        binding={title.binding()}
                    />
                    <Element style={{
                        layout: Layout::flex().column(),
                        height: Length::px(96.0),
                    }}>
                        <TextArea
                            style={{
                                color: theme.color.text.secondary.clone(),
                                font_size: theme.typography.size.sm,
                                flex: flex().grow(1.0),
                            }}
                            placeholder="Note"
                            binding={note.binding()}
                        />
                    </Element>
                    <Element style={{
                        layout: Layout::flow().row().wrap().align(Align::Center),
                        gap: theme.spacing.sm,
                    }}>
                        {swatches.collect::<Vec<RsxNode>>()}
                        <Button
                            size={Some(ButtonSize::Small)}
                            variant={Some(ButtonVariant::Text)}
                            on_click={clear}
                        >Clear</Button>
                    </Element>
                </Element>
            </UndoManager>
        </Demo>
    }
}
