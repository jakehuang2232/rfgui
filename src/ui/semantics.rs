//! Accessibility metadata supplied by the author of a host or control.
use super::{AriaRole, IntoPropValue, PropValue};

/// Authored properties. The viewport supplies geometry, focus, disabled state
/// and supported actions from the committed node at observation time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Semantics {
    pub role: AriaRole,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub min_value: Option<String>,
    pub max_value: Option<String>,
    pub checked: Option<bool>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    /// One-based item position among logical siblings, including unmounted items.
    pub position_in_set: Option<usize>,
    /// Logical collection size. On an item this refers to its sibling set.
    pub set_size: Option<usize>,
    /// One-based depth for hierarchical items.
    pub level: Option<usize>,
}

impl Semantics {
    pub fn new(role: AriaRole) -> Self {
        Self {
            role,
            label: None,
            description: None,
            value: None,
            min_value: None,
            max_value: None,
            checked: None,
            selected: None,
            expanded: None,
            position_in_set: None,
            set_size: None,
            level: None,
        }
    }

    pub fn collection(mut self, size: usize) -> Self {
        self.set_size = Some(size);
        self
    }

    /// Supply a zero-based data index and the full logical sibling count.
    pub fn item(mut self, index: usize, count: usize) -> Self {
        assert!(index < count);
        self.position_in_set = Some(index + 1);
        self.set_size = Some(count);
        self
    }

    pub fn label(mut self, name: impl Into<String>) -> Self {
        self.label = Some(name.into());
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Whether what the element opens and closes is open. Assistive technology
    /// can then ask for either, which clicks the element unless it is in that
    /// state already. So a click has to change the state.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }
}

impl IntoPropValue for Semantics {
    fn into_prop_value(self) -> PropValue {
        super::focus::interaction_prop(self)
    }
}

/// Read-only content of a live host. Selection offsets count Unicode scalar
/// values in the committed text, preserving anchor and focus direction.
pub enum SemanticText<'a> {
    Static(&'a str),
    Editor {
        value: &'a str,
        placeholder: &'a str,
        read_only: bool,
        multiline: bool,
        anchor: usize,
        focus: usize,
    },
}

/// A semantic adjustment is independent of physical keyboard events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjustment {
    Increment,
    Decrement,
}

/// Scoped to the live host. No callbacks are retained by tree snapshots.
#[derive(Clone)]
pub struct AdjustHandler(std::rc::Rc<dyn Fn(Adjustment)>);

impl AdjustHandler {
    pub fn new(callback: impl Fn(Adjustment) + 'static) -> Self {
        Self(std::rc::Rc::new(callback))
    }

    pub(crate) fn call(&self, adjustment: Adjustment) -> bool {
        super::run_callback("a semantic adjustment", || (self.0)(adjustment))
    }
}

impl PartialEq for AdjustHandler {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AdjustHandler {}

impl std::fmt::Debug for AdjustHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AdjustHandler")
    }
}
