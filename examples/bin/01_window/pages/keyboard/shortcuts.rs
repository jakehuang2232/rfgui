use crate::doc::Example;
use crate::rfgui::platform::Key;
use crate::rfgui::style::{Border, Layout, Length, Padding};
use crate::rfgui::ui::{RsxNode, Shortcut, ShortcutMap, component, rsx, use_state, use_viewport};
use crate::rfgui::view::{Element, Text};
use crate::rfgui_components::use_theme;

/// A counter that is only changed with the keyboard.
#[component]
pub fn Shortcuts() -> RsxNode {
    let (theme, _) = use_theme();
    let count = use_state(|| 0_i32);
    let keys = use_viewport().default_shortcut();
    let more = Shortcut::primary(Key::ArrowUp).repeatable();
    let less = Shortcut::primary(Key::ArrowDown).repeatable();
    let reset = Shortcut::plain(Key::Escape);
    let (up, down, zero) = (count.clone(), count.clone(), count.clone());
    let map = ShortcutMap::new()
        .bind(more, move |_| up.update(|count| *count += 1))
        .bind(less, move |_| down.update(|count| *count -= 1))
        .bind(reset, move |_| zero.set(0));
    let lines = [(more, "one more"), (less, "one less"), (reset, "back to zero")].map(
        |(shortcut, does)| {
            rsx! {
                <Element key={does} style={{ layout: Layout::flow().row().no_wrap(), gap: theme.spacing.md }}>
                    <Element style={{ width: Length::px(80.0) }}>
                        <Text>{shortcut.label(&keys)}</Text>
                    </Element>
                    <Text style={{ color: theme.color.text.secondary.clone() }}>{does}</Text>
                </Element>
            }
        },
    );
    rsx! {
        <Example>
            <Element
                focusable
                shortcuts={map}
                style={{
                    width: Length::percent(100.0),
                    layout: Layout::flow().column().no_wrap(),
                    gap: theme.spacing.xs,
                    padding: Padding::uniform(theme.spacing.md),
                    background: theme.color.layer.raised.clone(),
                    border: Border::uniform(Length::px(1.0), theme.color.divider.as_ref()),
                    border_radius: theme.radius.md,
                }}
            >
                <Text style={{
                    font_size: theme.typography.size.lg,
                    font_weight: theme.typography.weight.bold,
                }}>{format!("Count: {}", count.get())}</Text>
                <Text style={{ color: theme.color.text.secondary.clone() }}>Click here first, then press:</Text>
                {lines.to_vec()}
            </Element>
        </Example>
    }
}
