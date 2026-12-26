//! Drives a page the way a host does, and reads it the way assistive
//! technology does.
use rfgui::app::{App, AppContext, WindowTheme};
use rfgui::platform::{
    Key, Modifiers, PlatformKeyEvent, PlatformPointerButton, PlatformPointerEvent,
    PlatformPointerEventKind as Kind, PointerType, RecordingPlatform,
};
use rfgui::ui::{AriaRole, Binding, RsxNode};
use rfgui::view::{SemanticNode, SemanticTree, Viewport};

struct Page<F>(F);

impl<F: Fn() -> RsxNode + 'static> App for Page<F> {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        (self.0)()
    }
}

pub(super) struct Driver {
    pub view: Viewport,
}

impl Driver {
    /// A window of 400 by 300 pixels. `page` gets the runtime of the window to
    /// make its state in, and returns what builds it.
    pub fn new<F: Fn() -> RsxNode + 'static>(page: impl FnOnce(&State<'_>) -> F) -> Self {
        let mut view = Viewport::with_platform(RecordingPlatform::default());
        view.set_size(400, 300);
        let build = page(&State(&view));
        view.set_app(Box::new(Page(build)));
        let mut driver = Self { view };
        driver.frame();
        driver
    }

    pub fn frame(&mut self) {
        for _ in 0..2 {
            self.view.render_frame();
            self.view.layout_for_test();
        }
    }

    pub fn tree(&self) -> SemanticTree {
        self.view.semantic_tree()
    }

    /// The labels of all nodes with this role, in reading order.
    pub fn labels(&self, role: AriaRole) -> Vec<String> {
        let tree = self.tree();
        let nodes = tree.nodes().iter().filter(|n| n.properties.role == role);
        nodes
            .map(|n| n.properties.label.clone().unwrap_or_default())
            .collect()
    }

    pub fn find(&self, role: AriaRole, label: &str) -> SemanticNode {
        let tree = self.tree();
        let found = (tree.nodes().iter())
            .find(|n| n.properties.role == role && n.properties.label.as_deref() == Some(label));
        found
            .unwrap_or_else(|| panic!("no {role:?} {label:?}"))
            .clone()
    }

    pub fn focused(&self) -> Option<String> {
        let tree = self.tree();
        tree.nodes()
            .iter()
            .find(|n| n.focused)?
            .properties
            .label
            .clone()
    }

    pub fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.view
                .dispatch_platform_key_event_outcome(&PlatformKeyEvent {
                    key,
                    pressed,
                    repeat: false,
                    characters: None,
                    is_composing: false,
                    modifiers: Modifiers::empty(),
                    timestamp: rfgui::time::Instant::now(),
                });
            self.frame();
        }
    }

    pub fn pointer(&mut self, kind: Kind) {
        self.view.dispatch_app_pointer(&PlatformPointerEvent {
            kind,
            pointer_id: 0,
            pointer_type: PointerType::Mouse,
            pressure: 0.,
        });
        self.frame();
    }

    pub fn press(&mut self, x: f32, y: f32) {
        self.pointer(Kind::Move { x, y });
        self.pointer(Kind::Down(PlatformPointerButton::Left));
    }

    pub fn release(&mut self) {
        self.pointer(Kind::Up(PlatformPointerButton::Left));
    }

    pub fn click(&mut self, x: f32, y: f32) {
        self.press(x, y);
        self.release();
    }

    pub fn click_on(&mut self, node: &SemanticNode) {
        let b = node.bounds;
        self.click(b.x + b.width / 2., b.y + b.height / 2.);
    }

    pub fn set_system_theme(&mut self, theme: WindowTheme) {
        self.view
            .platform_mut::<RecordingPlatform>()
            .unwrap()
            .info
            .theme = theme;
        self.frame();
    }
}

/// Makes state that the page and the test share.
pub(super) struct State<'a>(&'a Viewport);

impl State<'_> {
    pub fn of<T: 'static>(&self, value: T) -> Binding<T> {
        self.0.with_ui_runtime(|| Binding::new(value))
    }
}
