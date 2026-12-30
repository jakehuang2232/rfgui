//! Tooltips on a button that is narrower than they are.
use rfgui::app::{App, AppContext};
use rfgui::platform::{PlatformPointerEvent, PlatformPointerEventKind};
use rfgui::ui::{RsxNode, rsx};
use rfgui::view::base_component::{BoxModelSnapshot, Text as TextElement};
use rfgui::view::{NodeArena, NodeKey, Text, Viewport};
use rfgui_components::{IconButton, Tooltip, TooltipPlacement};

struct Tool(&'static str);

impl App for Tool {
    fn build(&mut self, _ctx: &mut AppContext<'_>) -> RsxNode {
        let name = self.0;
        rsx! {
            <IconButton accessible_name="Tool" tooltip={rsx! {
                <Tooltip placement={TooltipPlacement::BottomStart}><Text>{name}</Text></Tooltip>
            }}>
                <Text>"x"</Text>
            </IconButton>
        }
    }
}

/// A button hides what is in it from the semantic tree.
fn bounds(view: &Viewport, content: &str) -> Option<BoxModelSnapshot> {
    fn find(arena: &NodeArena, key: NodeKey, content: &str) -> Option<BoxModelSnapshot> {
        let node = arena.get(key)?;
        let text = node.element.as_any().downcast_ref::<TextElement>();
        if text.is_some_and(|text| text.content() == content) {
            return Some(node.element.box_model_snapshot());
        }
        let mut children = arena.children_of(key).into_iter();
        children.find_map(|key| find(arena, key, content))
    }
    let arena = view.node_arena();
    arena
        .roots()
        .iter()
        .find_map(|&key| find(arena, key, content))
}

/// The text of the tooltip while the pointer is over the button.
fn hovered(name: &'static str) -> BoxModelSnapshot {
    let mut view = Viewport::new();
    view.set_size(600, 300);
    view.set_app(Box::new(Tool(name)));
    view.render_frame();
    assert!(bounds(&view, name).is_none());
    let button = bounds(&view, "x").unwrap();
    let mut move_to = |x, y| {
        let event = PlatformPointerEvent::mouse(PlatformPointerEventKind::Move { x, y });
        view.dispatch_platform_pointer_event(&event);
        view.render_frame();
        bounds(&view, name)
    };
    let shown = move_to(button.x + 2.0, button.y + 2.0).unwrap();
    assert!(shown.width > button.width);
    assert!(move_to(500.0, 280.0).is_none());
    shown
}

#[test]
fn an_icon_button_shows_a_tooltip_as_wide_as_its_text() {
    let line = hovered("Edit and preview");
    let long = hovered("What this button does to all of the selected notes, in a whole sentence");
    assert!(line.height < 20.0, "{line:?}");
    assert!(long.width <= 300.0 && long.height > line.height, "{long:?}");
}
