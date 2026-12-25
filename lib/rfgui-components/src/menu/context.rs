use super::control::use_control;
use super::list::{MenuList, Side};
use rfgui::style::{Anchor, Length, Position};
use rfgui::ui::{ContextMenuEvent, Menu, RsxNode, component, rsx, use_state};
use rfgui::view::{Element, ElementStylePropSchema};

/// Shows `menu` when the user asks for a context menu on the children: with
/// the right button, a long touch, the menu key or Shift+F10.
///
/// Without `menu`, text fields inside offer to cut, copy, paste and select
/// all, and nothing shows elsewhere. An empty `menu` never shows.
///
/// A handler of `on_context_menu` further inside runs first. It can change
/// what `menu` is made from, such as the row it belongs to, and
/// `event.meta.stop_propagation()` keeps the menu closed.
///
/// `style` styles the box around the children.
#[component]
pub fn ContextMenu(
    menu: &Option<Menu>,
    style: &Option<ElementStylePropSchema>,
    children: Vec<RsxNode>,
) -> RsxNode {
    let control = use_control(false);
    // Where it opened inside this box, and the menu of a text field.
    let place = use_state(|| (0f32, 0f32, None::<Menu>)).binding();
    let opened = control.opened.get();
    let (x, y, text_menu) = place.get();
    let shown = menu.clone().or(text_menu);
    let open = {
        let (control, own) = (control.clone(), menu.clone());
        move |event: &mut ContextMenuEvent| {
            let menu = own.is_none().then(|| event.text_menu()).flatten();
            let any = own.as_ref().or(menu.as_ref());
            if event.meta.handled() || any.is_none_or(Menu::is_empty) {
                return;
            }
            let bounds = event.meta.current_target().bounds;
            let (x, y) = (event.pointer.viewport_x, event.pointer.viewport_y);
            place.set((x - bounds.x, y - bounds.y, menu));
            control.open(&event.meta, vec![None]);
            event.meta.mark_handled();
            event.meta.stop_propagation();
        }
    };
    let popup = opened.zip(shown).map(|(opened, menu)| {
        rsx! {
            <Element
                key="context-menu"
                style={{
                    position: Position::absolute()
                        .left(Length::px(x))
                        .top(Length::px(y))
                        .anchor(Anchor::Parent),
                    width: Length::px(0.),
                    height: Length::px(0.),
                }}
            >
                <MenuList
                    menu={menu} first={0usize} level={0usize} side={Side::Below}
                    control={control.clone()} opened={opened}
                />
            </Element>
        }
    });
    rsx! {
        <Element style={style.clone()} on_context_menu={open}>
            {children}
            {popup}
        </Element>
    }
}
