use super::MenuLook;
use super::control::{Opened, use_control};
use super::list::{MenuList, Side};
use crate::style::{ClipMode, Length, Position};
use crate::ui::{Menu, RsxNode, component, rsx, use_mount, use_platform, use_viewport};
use crate::view::Element;
use std::rc::Rc;

/// The place after the roots of the app where a context menu shows. It is
/// there all the time, so that opening one leaves the other roots alone.
#[component]
pub(crate) fn ContextMenuSlot() -> RsxNode {
    let Some(open) = use_viewport().context_menu() else {
        return RsxNode::fragment(vec![]);
    };
    let (x, y) = open.request.position;
    rsx! { <ContextMenu key={open.id} menu={open.request.menu} x={x} y={y}/> }
}

/// Open for as long as it is mounted.
#[component]
fn ContextMenu(menu: &Menu, x: f32, y: f32) -> RsxNode {
    let opened = Opened {
        path: vec![None],
        // The viewport has disabled the items that have nothing to do.
        idle: Rc::default(),
        focused: use_viewport().is_focused(),
    };
    let control = use_control(false, Some(opened));
    let look = MenuLook::of(use_platform().theme);
    use_mount({
        let keys = control.keys.clone();
        move || keys.capture_keyboard()
    });
    let list = control.opened.get().map(|opened| {
        rsx! {
            <MenuList
                menu={menu.clone()} first={0usize} level={0usize} side={Side::Below}
                control={control.clone()} opened={opened} look={look}
            />
        }
    });
    rsx! {
        <Element style={{
            position: Position::absolute()
                .left(Length::px(x))
                .top(Length::px(y))
                .clip(ClipMode::Viewport),
            width: Length::px(0.),
            height: Length::px(0.),
        }}>
            {list}
        </Element>
    }
}
