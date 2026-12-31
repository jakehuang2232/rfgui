//! Optional accessibility projection for a host canvas. Keep the canvas as
//! the sole keyboard stop and expose a parallel DOM hierarchy to the browser.
use rfgui::platform::{Accessibility, AccessibilityRequest};
use rfgui::ui::AriaRole;
use rfgui::view::{SemanticAction, SemanticId, SemanticNode, SemanticTree};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Element, Event, HtmlCanvasElement};
use winit::window::Window;

type Listener = Closure<dyn FnMut(Event)>;

#[derive(Clone)]
struct Target {
    id: SemanticId,
    activates: bool,
}

pub(super) struct Mirror {
    canvas: HtmlCanvasElement,
    /// Has the focus of the page in place of the canvas while the app edits.
    field: Option<Element>,
    saved: [(&'static str, Option<String>); 3],
    root: Element,
    previous: SemanticTree,
    nodes: HashMap<SemanticId, Element>,
    targets: Rc<RefCell<HashMap<String, Target>>>,
    requests: Rc<RefCell<Vec<AccessibilityRequest>>>,
    next: u64,
    listeners: Vec<(&'static str, Listener)>,
}

impl Mirror {
    pub(super) fn new(canvas: &HtmlCanvasElement, window: Arc<Window>) -> Result<Self, JsValue> {
        let document = canvas.owner_document().ok_or("missing canvas document")?;
        let root = document.create_element("div")?;
        let base = format!("{}-semantics", canvas.id());
        let mut id = base.clone();
        let mut suffix = 0;
        while document.get_element_by_id(&id).is_some() {
            suffix += 1;
            id = format!("{base}-{suffix}");
        }
        root.set_id(&id);
        root.set_attribute(
            "style",
            "position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%);pointer-events:none",
        )?;
        let saved = ["role", "aria-owns", "aria-activedescendant"]
            .map(|name| (name, canvas.get_attribute(name)));
        let mut mirror = Self {
            canvas: canvas.clone(),
            field: None,
            saved,
            root,
            previous: SemanticTree::default(),
            nodes: HashMap::new(),
            targets: Rc::default(),
            requests: Rc::default(),
            next: 0,
            listeners: vec![],
        };
        canvas.insert_adjacent_element("afterend", &mirror.root)?;
        canvas.set_attribute("role", "application")?;
        canvas.set_attribute("aria-owns", &mirror.root.id())?;
        canvas.remove_attribute("aria-activedescendant")?;
        for kind in ["click", "focusin"] {
            let targets = mirror.targets.clone();
            let canvas = canvas.clone();
            let requests = mirror.requests.clone();
            let window = window.clone();
            let listener = Listener::new(move |event: Event| {
                let Some(element) = event.target().and_then(|t| t.dyn_into::<Element>().ok())
                else {
                    return;
                };
                let Some(target) = targets.borrow().get(&element.id()).cloned() else {
                    return;
                };
                if element.has_attribute("aria-disabled") {
                    return;
                }
                // The runner hears of the focus before the request is handled.
                if canvas.focus().is_err() {
                    return;
                }
                let action = if kind == "click" && target.activates {
                    SemanticAction::Activate
                } else {
                    SemanticAction::Focus
                };
                requests.borrow_mut().push(AccessibilityRequest::Action {
                    target: target.id,
                    action,
                });
                window.request_redraw();
            });
            mirror
                .root
                .add_event_listener_with_callback(kind, listener.as_ref().unchecked_ref())?;
            mirror.listeners.push((kind, listener));
        }
        Ok(mirror)
    }

    pub(super) fn follow(&mut self, field: &Element) {
        self.field = Some(field.clone());
    }

    fn apply(&mut self, tree: SemanticTree) -> Result<(), JsValue> {
        let changes = tree.changes_since(&self.previous);
        if changes.is_empty() {
            return Ok(());
        }
        let document = self
            .root
            .owner_document()
            .ok_or("missing mirror document")?;
        for id in changes.removed {
            if let Some(el) = self.nodes.remove(&id) {
                self.targets.borrow_mut().remove(&el.id());
                el.remove();
            }
        }
        // Allocate all new IDs before resolving active descendants and children.
        for node in &changes.updated {
            if !self.nodes.contains_key(&node.id) {
                let el = document.create_element("div")?;
                self.next += 1;
                el.set_id(&format!("{}-{}", self.root.id(), self.next));
                self.nodes.insert(node.id.clone(), el);
            }
        }
        for node in changes.updated {
            let el = &self.nodes[&node.id];
            let target = Target {
                id: node.id.clone(),
                activates: node.actions.contains(&SemanticAction::Activate),
            };
            self.targets.borrow_mut().insert(el.id(), target);
            self.attributes(el, node)?;
            if self
                .previous
                .get(&node.id)
                .is_none_or(|old| old.children != node.children)
            {
                if !node.children.is_empty()
                    && self
                        .previous
                        .get(&node.id)
                        .is_some_and(|old| old.children.is_empty())
                {
                    el.set_text_content(None);
                }
                for child in &node.children {
                    el.append_child(&self.nodes[child])?;
                }
            }
        }
        if let Some(roots) = changes.roots {
            for id in roots {
                self.root.append_child(&self.nodes[id])?;
            }
        }
        if let Some(focused) = changes.focused {
            let id = focused.map(|id| self.nodes[id].id());
            for element in [Some(self.canvas.as_ref()), self.field.as_ref()]
                .into_iter()
                .flatten()
            {
                attr(element, "aria-activedescendant", id.as_deref())?;
            }
        }
        self.previous = tree;
        Ok(())
    }

    fn attributes(&self, el: &Element, node: &SemanticNode) -> Result<(), JsValue> {
        let p = &node.properties;
        let text = matches!(p.role, AriaRole::StaticText);
        let range = matches!(
            p.role,
            AriaRole::Slider | AriaRole::SpinButton | AriaRole::ProgressBar
        );
        let toggle = p.role == AriaRole::Button;
        attr(el, "role", role(p.role))?;
        attr(el, "tabindex", node.focusable.then_some("-1"))?;
        attr(
            el,
            "aria-label",
            if text { None } else { p.label.as_deref() },
        )?;
        attr(el, "aria-description", p.description.as_deref())?;
        attr(el, "aria-disabled", node.disabled.then_some("true"))?;
        attr(el, "aria-modal", node.modal.then_some("true"))?;
        attr(el, "aria-checked", boolean(p.checked))?;
        attr(el, "aria-selected", boolean(p.selected.filter(|_| !toggle)))?;
        attr(el, "aria-pressed", boolean(p.selected.filter(|_| toggle)))?;
        attr(el, "aria-expanded", boolean(p.expanded))?;
        for (name, number) in [
            ("aria-posinset", p.position_in_set),
            ("aria-setsize", p.position_in_set.and(p.set_size)),
            ("aria-level", p.level),
        ] {
            attr(el, name, number.map(|v| v.to_string()).as_deref())?;
        }
        attr(
            el,
            "aria-readonly",
            boolean(node.editor.as_ref().map(|e| e.read_only)),
        )?;
        attr(
            el,
            "aria-multiline",
            boolean(
                node.editor
                    .as_ref()
                    .filter(|_| p.role == AriaRole::TextBox)
                    .map(|e| e.multiline),
            ),
        )?;
        attr(el, "aria-valuemin", p.min_value.as_deref())?;
        attr(el, "aria-valuemax", p.max_value.as_deref())?;
        attr(el, "aria-valuenow", p.value.as_deref().filter(|_| range))?;
        attr(
            el,
            "aria-activedescendant",
            node.active_descendant
                .as_ref()
                .map(|id| self.nodes[id].id())
                .as_deref(),
        )?;
        if node.children.is_empty() {
            let content = if text {
                p.label.as_deref()
            } else {
                p.value.as_deref()
            };
            if el.text_content().as_deref() != Some(content.unwrap_or_default()) {
                el.set_text_content(content);
            }
        }
        Ok(())
    }
}

impl Accessibility for Mirror {
    fn take_requests(&mut self) -> Vec<AccessibilityRequest> {
        self.requests.take()
    }

    // A page cannot tell whether a screen reader reads it.
    fn is_active(&self) -> bool {
        true
    }

    fn update(&mut self, tree: SemanticTree) {
        if let Err(error) = self.apply(tree) {
            web_sys::console::error_1(&error);
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        for (kind, listener) in &self.listeners {
            let _ = self
                .root
                .remove_event_listener_with_callback(kind, listener.as_ref().unchecked_ref());
        }
        self.root.remove();
        for (attribute, value) in &self.saved {
            let _ = attr(&self.canvas, attribute, value.as_deref());
        }
    }
}

fn attr(el: &Element, name: &str, value: Option<&str>) -> Result<(), JsValue> {
    match value {
        Some(value) => el.set_attribute(name, value),
        None => el.remove_attribute(name),
    }
}

fn boolean(value: Option<bool>) -> Option<&'static str> {
    value.map(|v| if v { "true" } else { "false" })
}

fn role(role: AriaRole) -> Option<&'static str> {
    use AriaRole::*;
    Some(match role {
        Button => "button",
        Link => "link",
        TextBox => "textbox",
        Checkbox => "checkbox",
        Radio => "radio",
        RadioGroup => "radiogroup",
        Slider => "slider",
        Switch => "switch",
        Menu => "menu",
        MenuBar => "menubar",
        MenuItem => "menuitem",
        Tab => "tab",
        TabList => "tablist",
        TabPanel => "tabpanel",
        Dialog => "dialog",
        Tooltip => "tooltip",
        Image => "img",
        Heading => "heading",
        List => "list",
        ListItem => "listitem",
        Group => "group",
        Region => "region",
        ProgressBar => "progressbar",
        Table => "table",
        Row => "row",
        Cell => "cell",
        ColumnHeader => "columnheader",
        ComboBox => "combobox",
        ListBox => "listbox",
        Option => "option",
        Tree => "tree",
        TreeItem => "treeitem",
        SpinButton => "spinbutton",
        // `StaticText` and `Presentation` have none.
        _ => return None,
    })
}
