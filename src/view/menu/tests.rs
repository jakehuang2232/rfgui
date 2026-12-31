use super::MenuBar;
use crate::app::{App, AppContext, AppEvent};
use crate::platform::{
    Key, Modifiers, PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind as Kind, PointerType, RecordingPlatform, WindowCommand,
};
use crate::style::{Layout, Length, Padding};
use crate::time::Instant;
use crate::ui::{
    AriaRole, Binding, ContextMenuEvent, Menu, MenuItem, RsxNode, Shortcut, StandardItem, rsx,
};
use crate::view::{Element, SemanticAction, TextArea, Viewport};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Log = Rc<RefCell<Vec<&'static str>>>;

/// A menu bar, a text field and a box with a menu of its own, one below the
/// other.
struct Page {
    log: Log,
    text: Binding<String>,
}

impl Page {
    fn item(&self, label: &'static str) -> MenuItem {
        let log = self.log.clone();
        MenuItem::new(label).on_select(move |_| log.borrow_mut().push(label))
    }
}

impl App for Page {
    fn menu_bar(&mut self, _: &mut AppContext<'_>) -> Option<Menu> {
        let recent = Menu::new().item(self.item("One")).item(self.item("Two"));
        let file = Menu::new()
            .item(self.item("Open").shortcut(Shortcut::primary(Key::KeyO)))
            .item(self.item("Save").enabled(false))
            .separator()
            .submenu("Recent", recent)
            .item(MenuItem::standard(StandardItem::Close));
        let edit = Menu::new()
            .item(MenuItem::standard(StandardItem::Undo))
            .item(MenuItem::standard(StandardItem::Copy))
            .item(MenuItem::standard(StandardItem::SelectAll));
        Some(Menu::new().submenu("File", file).submenu("Edit", edit))
    }

    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let menu = Menu::new()
            .item(self.item("Rename"))
            .submenu("More", Menu::new().item(self.item("Hide")));
        rsx! {
            <Element style={{ layout: Layout::flow().column().no_wrap() }}>
                <MenuBar style={{ height: Length::px(30.) }}/>
                <TextArea
                    binding={self.text.clone()}
                    multiline={false}
                    style={{ width: Length::percent(100.) }}
                />
                <Element
                    on_context_menu={move |event: &mut ContextMenuEvent| event.show_menu(menu.clone())}
                    style={{ padding: Padding::uniform(Length::px(20.)) }}
                >
                    <Element style={{ width: Length::px(360.), height: Length::px(200.) }}/>
                </Element>
            </Element>
        }
    }
}

struct Fixture {
    view: Viewport,
    log: Log,
    text: Binding<String>,
}

fn page() -> Fixture {
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    view.set_size(400, 300);
    let text = view.with_ui_runtime(|| Binding::new("hello".to_string()));
    let log = Log::default();
    view.set_app(Box::new(Page {
        log: log.clone(),
        text: text.clone(),
    }));
    let mut page = Fixture { view, log, text };
    page.frame();
    page
}

impl Fixture {
    fn frame(&mut self) {
        for _ in 0..2 {
            self.view.render_frame();
        }
    }

    /// The labels of what shows of menus, in order. A star marks the innermost
    /// highlighted one and parentheses what is disabled.
    fn menus(&mut self) -> String {
        self.frame();
        let tree = self.view.semantic_tree();
        let mut shown = Vec::new();
        for node in tree.nodes() {
            let label = node.properties.label.clone().unwrap_or_default();
            match node.properties.role {
                AriaRole::Menu => shown.push("|".to_string()),
                AriaRole::MenuItem => {
                    let active = tree
                        .nodes()
                        .iter()
                        .any(|owner| owner.active_descendant.as_ref() == Some(&node.id));
                    let star = if active { "*" } else { "" };
                    shown.push(if node.disabled {
                        format!("({label})")
                    } else {
                        format!("{star}{label}")
                    });
                }
                _ => {}
            }
        }
        shown.join(" ")
    }

    fn center(&mut self, label: &str) -> (f32, f32) {
        self.frame();
        let tree = self.view.semantic_tree();
        let mut nodes = tree.nodes().iter();
        let node = nodes
            .find(|node| node.properties.label.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no {label}"));
        let b = node.bounds;
        (b.x + b.width / 2., b.y + b.height / 2.)
    }

    fn pointer(&mut self, kinds: &[Kind]) {
        for kind in kinds {
            self.view.dispatch_app_pointer(&PlatformPointerEvent {
                kind: *kind,
                pointer_id: 0,
                pointer_type: PointerType::Mouse,
                pressure: 0.,
            });
            // Delivers a move.
            self.view.render_frame();
        }
    }

    fn click(&mut self, button: PlatformPointerButton, (x, y): (f32, f32)) {
        self.pointer(&[Kind::Move { x, y }, Kind::Down(button), Kind::Up(button)]);
    }

    fn over(&mut self, label: &str) {
        let (x, y) = self.center(label);
        self.pointer(&[Kind::Move { x, y }]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let event = PlatformKeyEvent {
                key,
                characters: None,
                modifiers,
                repeat: false,
                is_composing: false,
                timestamp: Instant::now(),
                pressed,
            };
            self.view.dispatch_app_key(&event, None);
        }
        self.frame();
    }

    fn keys(&mut self, keys: &[Key]) {
        for key in keys {
            self.key(*key, Modifiers::empty());
        }
    }
}

const LEFT: PlatformPointerButton = PlatformPointerButton::Left;
const RIGHT: PlatformPointerButton = PlatformPointerButton::Right;
const FILE: &str = "File | Open (Save) Recent Close Window Edit";

#[test]
fn the_menu_bar_opens_with_a_press_and_picks_with_a_click() {
    let mut page = page();
    assert_eq!(page.menus(), "File Edit");
    let file = page.center("File");
    page.click(LEFT, file);
    assert_eq!(page.menus(), FILE.replace("File", "*File"));
    // Another title takes over without a press.
    page.over("Edit");
    assert_eq!(page.menus(), "File *Edit | (Undo) (Copy) (Select All)");
    page.over("File");
    let disabled = page.center("Save");
    page.click(LEFT, disabled);
    assert!(page.log.borrow().is_empty());
    let open = page.center("Open");
    page.click(LEFT, open);
    assert_eq!(page.log.take(), ["Open"]);
    assert_eq!(page.menus(), "File Edit");

    page.click(LEFT, file);
    page.click(LEFT, file);
    assert_eq!(page.menus(), "File Edit");
    // A press elsewhere closes it and still counts there.
    page.click(LEFT, (350., 45.));
    assert_eq!(page.menus(), "File Edit");
    assert!(page.view.focused_node_id().is_some());
}

#[test]
fn keys_walk_the_menu_bar_while_the_field_keeps_the_focus() {
    use Key::*;
    let mut page = page();
    page.click(LEFT, (20., 45.));
    let field = page.view.focused_node_id();
    page.key(AltLeft, Modifiers::ALT);
    assert_eq!(page.menus(), "*File Edit");
    page.keys(&[ArrowDown]);
    assert_eq!(page.menus(), FILE.replace("Open", "*Open"));
    page.keys(&[ArrowDown, ArrowRight, ArrowDown]);
    let deep = "File | Open (Save) Recent | One *Two Close Window Edit";
    assert_eq!(page.menus(), deep);
    page.keys(&[Escape, End, ArrowRight]);
    assert_eq!(page.menus(), "File Edit | (Undo) (Copy) *Select All");
    assert_eq!(page.view.focused_node_id(), field);
    page.keys(&[Enter]);
    assert!(page.view.standard_item_enabled(StandardItem::Copy));
    assert_eq!(page.menus(), "File Edit");

    page.keys(&[F10, ArrowDown, ArrowUp, Enter]);
    let platform = page.view.platform_mut::<RecordingPlatform>().unwrap();
    assert_eq!(platform.window, [WindowCommand::RequestClose]);
    page.keys(&[F10, Escape]);
    assert_eq!(page.menus(), "File Edit");
    // Keys reach the field again.
    page.keys(&[Backspace]);
    assert_eq!(page.text.get_committed(), "");
    // Now there is something to undo.
    page.keys(&[F10, ArrowRight, ArrowDown]);
    assert_eq!(page.menus(), "File Edit | *Undo (Copy) (Select All)");
}

#[test]
fn the_context_menu_acts_on_the_field_it_opened_in() {
    let mut page = page();
    page.click(RIGHT, (20., 45.));
    let menu = "File Edit | (Cut) (Copy) Paste Select All";
    assert_eq!(page.menus(), menu);
    let all = page.center("Select All");
    page.click(LEFT, all);
    page.click(RIGHT, (20., 45.));
    assert_eq!(page.menus(), "File Edit | Cut Copy Paste Select All");
    page.keys(&[Key::ArrowDown, Key::Enter]);
    assert_eq!(page.text.get_committed(), "");
    assert_eq!(page.menus(), "File Edit");
}

#[test]
fn a_context_menu_stays_in_the_window_and_waits_before_it_leaves_a_submenu() {
    let mut page = page();
    page.click(RIGHT, (395., 285.));
    assert_eq!(page.menus(), "File Edit | Rename More");
    for label in ["Rename", "More"] {
        let (x, y) = page.center(label);
        assert!(x < 395. && y < 285., "{label} is at {x},{y}");
    }
    page.over("More");
    assert_eq!(page.menus(), "File Edit | Rename *More | Hide");
    page.over("Rename");
    assert_eq!(page.menus(), "File Edit | Rename *More | Hide");
    page.over("Hide");
    std::thread::sleep(Duration::from_millis(160));
    crate::ui::run_due_timers(Instant::now());
    assert_eq!(page.menus(), "File Edit | Rename More | *Hide");
    page.over("Rename");
    std::thread::sleep(Duration::from_millis(160));
    crate::ui::run_due_timers(Instant::now());
    assert_eq!(page.menus(), "File Edit | *Rename More");
    // Assistive technology can pick as well.
    let tree = page.view.semantic_tree();
    let mut nodes = tree.nodes().iter();
    let id = nodes.find(|node| node.properties.label.as_deref() == Some("Rename"));
    let id = id.unwrap().id.clone();
    assert!(
        page.view
            .dispatch_semantic_action(&id, SemanticAction::Activate)
    );
    assert_eq!(page.log.take(), ["Rename"]);
}

#[test]
fn assistive_technology_opens_and_closes_submenus() {
    use SemanticAction::{Collapse, Expand};
    let mut page = page();
    let mut ask = |label: &str, action| {
        let tree = page.view.semantic_tree();
        let mut nodes = tree.nodes().iter();
        let node = nodes.find(|node| node.properties.label.as_deref() == Some(label));
        let done = page
            .view
            .dispatch_semantic_action(&node.unwrap().id, action);
        (done, page.menus())
    };
    assert_eq!(ask("File", Expand), (true, format!("*{FILE}")));
    let open = "File | Open (Save) *Recent | One Two Close Window Edit";
    assert_eq!(ask("Recent", Expand), (true, open.into()));
    assert_eq!(ask("Recent", Expand), (false, open.into()));
    assert_eq!(
        ask("Recent", Collapse),
        (true, FILE.replace("Recent", "*Recent"))
    );
    assert_eq!(ask("File", Collapse), (true, "File Edit".into()));
}

#[test]
fn menus_close_when_the_window_loses_the_focus() {
    let mut page = page();
    page.click(RIGHT, (100., 200.));
    assert_eq!(page.menus(), "File Edit | Rename More");
    let tree = page.view.semantic_tree();
    let mut nodes = tree.nodes().iter();
    let menu = nodes.find(|node| node.properties.role == AriaRole::Menu);
    let bounds = menu.unwrap().bounds;
    assert_eq!((bounds.x, bounds.y), (100., 200.), "at the pointer");
    page.view.dispatch_app_event(&AppEvent::HostFocus(false));
    assert_eq!(page.menus(), "File Edit");
    page.view.dispatch_app_event(&AppEvent::HostFocus(true));
    assert_eq!(page.menus(), "File Edit");
}

/// Two boxes in each other, the inner one modal and with a menu that may be
/// empty.
struct Nested(Log, bool);

impl App for Nested {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let menu = |label: &'static str| {
            let log = self.0.clone();
            let item = MenuItem::new(label).on_select(move |_| log.borrow_mut().push(label));
            let menu = Menu::new().item(item);
            move |event: &mut ContextMenuEvent| event.show_menu(menu.clone())
        };
        let (outer, inner, empty) = (menu("Outer"), menu("Inner"), self.1);
        let inner = move |event: &mut ContextMenuEvent| {
            if empty {
                event.show_menu(Menu::new());
            } else {
                inner(event);
            }
        };
        rsx! {
            <Element on_context_menu={outer}>
                <Element modal={!empty} on_context_menu={inner}>
                    <Element style={{ width: Length::px(200.), height: Length::px(100.) }}/>
                </Element>
            </Element>
        }
    }
}

#[test]
fn the_innermost_menu_shows_even_above_a_modal() {
    for (empty, label) in [(true, "Outer"), (false, "Inner")] {
        let mut view = Viewport::with_platform(RecordingPlatform::default());
        view.set_size(400, 300);
        let log = Log::default();
        view.set_app(Box::new(Nested(log.clone(), empty)));
        let text = Binding::new(String::new());
        let mut page = Fixture { view, log, text };
        page.frame();
        page.click(RIGHT, (20., 20.));
        assert_eq!(page.menus(), format!("| {label}"));
        let item = page.center(label);
        page.click(LEFT, item);
        assert_eq!(page.log.take(), [label]);
        assert_eq!(page.menus(), "");
        page.click(RIGHT, (20., 20.));
        page.keys(&[Key::ArrowDown, Key::Enter]);
        assert_eq!(page.log.take(), [label]);
    }
}
