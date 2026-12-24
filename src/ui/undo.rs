//! Undo and redo. An [`UndoManager`] keeps what was done, as commands that
//! know how to take it back and do it again.
//!
//! Commands of an element name their node by its generational key, so removing
//! nodes does not touch any history. The viewport sweeps the histories it knows
//! once after a commit that removed nodes, and a command whose node is gone is
//! skipped until then.
//!
//! Components get an `UndoManager`, which records and asks. The engine gets the
//! [`UndoHistory`] behind it, which carries out what was asked.

use super::state::push_undo_request;
use super::{NodeId, RsxComponent, RsxNode, provide_context_node, scope_node, use_undo_manager};
use crate::view::ViewportControl;
use crate::view::base_component::ElementTrait;
use crate::view::node_arena::NodeArena;
use ::rfgui_rsx::props;
use std::any::Any;
use std::fmt;

mod history;
mod keys;
pub(crate) use history::{UndoDirection, UndoHistory, UndoNode, WeakUndoHistory};
pub use keys::UndoKeys;

const DEFAULT_LIMIT: usize = 100;

/// What became of a command that was asked to undo or redo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoResult {
    /// It was carried out.
    Done,
    /// It cannot run now, for example because its editor is read-only. The
    /// step stays, and what it already took back is restored.
    Blocked,
    /// What it wants to change is no longer there. The command is dropped,
    /// with every other command of its node.
    Stale,
}

/// One change that was made, and can be taken back and made again.
///
/// Recording a command does not run it: make the change first. A command that
/// changes app state holds what it needs, such as a `State`. One recorded with
/// [`ViewportControl::push_undo`] reaches its element through the context.
pub trait UndoCommand: Any {
    fn undo(&mut self, cx: &mut UndoContext<'_, '_>) -> UndoResult;

    fn redo(&mut self, cx: &mut UndoContext<'_, '_>) -> UndoResult;

    /// Whether `next`, the change made right after this one, can become part
    /// of this one. Upcast it to `&dyn Any` to look at its type.
    fn can_merge(&self, _next: &dyn UndoCommand) -> bool {
        false
    }

    /// Takes in `next`, after [`Self::can_merge`] agreed to it.
    fn merge(&mut self, _next: Box<dyn UndoCommand>) {}

    /// What a menu calls the change, as in "Undo Move item".
    fn name(&self) -> Option<&str> {
        None
    }
}

/// What a running command can reach.
pub struct UndoContext<'a, 'v> {
    node: Option<NodeId>,
    arena: &'a NodeArena,
    control: &'a mut ViewportControl<'v>,
}

impl UndoContext<'_, '_> {
    /// The node the command was recorded for. `None` for a command of the app.
    pub fn node(&self) -> Option<NodeId> {
        self.node
    }

    /// Changes the element the command was recorded for. Returns `None`
    /// without calling `change` when there is none, or it is not a `T`.
    pub fn with_element<T: ElementTrait, R>(
        &mut self,
        change: impl FnOnce(&mut T, &mut ViewportControl<'_>, &NodeArena) -> R,
    ) -> Option<R> {
        let (arena, control) = (self.arena, &mut *self.control);
        let mut result = None;
        arena.dispatch_to_element(self.node?, |element| {
            if let Some(element) = element.as_any_mut().downcast_mut::<T>() {
                result = Some(change(element, control, arena));
            }
        });
        result
    }
}

/// Keeps steps that can be undone and redone.
///
/// As a tag it covers what is inside it, without adding a node. The
/// [`UndoKeys`] of the viewport, such as Cmd+Z, use the manager nearest to the
/// focus:
///
/// ```ignore
/// let undo = use_undo_manager();
/// rsx! { <UndoManager manager={undo.clone()}>...</UndoManager> }
/// ```
///
/// Without a `manager` the tag makes one and keeps it while mounted. Either
/// way a component inside gets it with `use_context::<UndoManager>()`. A
/// custom element records with
/// [`ViewportControl::push_undo`](crate::view::ViewportControl::push_undo).
///
/// What [`can_undo`](Self::can_undo), [`can_redo`](Self::can_redo) and the
/// names tell during a render is watched: the component renders again when it
/// changes.
///
/// An App can store [`UndoManager::new()`] in a field before its first build.
/// Clones share one history and compare equal.
///
/// Everything recorded during one event is one step. Outside an event each
/// command is its own step; wrap several in
/// [`batch_state_updates`](crate::ui::batch_state_updates) to undo them
/// together. While a step is undone or redone, commands recorded here are
/// ignored, so a change handler that records does not add what is replayed.
///
/// A manager belongs to one viewport at a time.
#[derive(Clone, PartialEq)]
pub struct UndoManager(UndoHistory);

impl Default for UndoManager {
    fn default() -> Self {
        Self::new()
    }
}

impl UndoManager {
    /// Keeps up to 100 steps.
    pub fn new() -> Self {
        Self::with_limit(DEFAULT_LIMIT)
    }

    /// Keeps up to `limit` steps, at least one. The oldest are dropped first.
    pub fn with_limit(limit: usize) -> Self {
        Self(UndoHistory::new(limit))
    }

    /// Records a change the app has made. What could be redone is dropped.
    pub fn push(&self, command: impl UndoCommand) {
        self.0.record(None, Box::new(command));
    }

    /// Records a change as two closures, one that takes it back and one that
    /// makes it again.
    pub fn register(
        &self,
        name: impl Into<String>,
        undo: impl FnMut() + 'static,
        redo: impl FnMut() + 'static,
    ) {
        self.push(Closures {
            name: name.into(),
            undo,
            redo,
        });
    }

    /// Takes back the newest step. Like the operations of a
    /// [`NodeRef`](crate::ui::NodeRef), it is carried out when the event ends.
    pub fn undo(&self) {
        push_undo_request(&self.0, UndoDirection::Undo);
    }

    /// Makes the step undone last again, when the event ends.
    pub fn redo(&self) {
        push_undo_request(&self.0, UndoDirection::Redo);
    }

    pub fn can_undo(&self) -> bool {
        self.0.watch_can(UndoDirection::Undo)
    }

    pub fn can_redo(&self) -> bool {
        self.0.watch_can(UndoDirection::Redo)
    }

    /// The name of the step [`Self::undo`] takes back.
    pub fn undo_name(&self) -> Option<String> {
        self.0.watch_name(UndoDirection::Undo)
    }

    /// The name of the step [`Self::redo`] makes again.
    pub fn redo_name(&self) -> Option<String> {
        self.0.watch_name(UndoDirection::Redo)
    }

    /// Drops every step, for example after a document was loaded.
    pub fn clear(&self) {
        self.0.clear();
    }
}

struct Closures<U, R> {
    name: String,
    undo: U,
    redo: R,
}

impl<U: FnMut() + 'static, R: FnMut() + 'static> UndoCommand for Closures<U, R> {
    fn undo(&mut self, _: &mut UndoContext<'_, '_>) -> UndoResult {
        (self.undo)();
        UndoResult::Done
    }

    fn redo(&mut self, _: &mut UndoContext<'_, '_>) -> UndoResult {
        (self.redo)();
        UndoResult::Done
    }

    fn name(&self) -> Option<&str> {
        Some(&self.name)
    }
}

impl Eq for UndoManager {}

impl fmt::Debug for UndoManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("UndoManager");
        if let Some((undo, redo)) = self.0.len() {
            debug.field("undo", &undo).field("redo", &redo);
        }
        debug.finish()
    }
}

#[derive(Clone)]
#[props]
pub struct UndoManagerProps {
    pub manager: Option<UndoManager>,
}

impl RsxComponent<UndoManagerProps> for UndoManager {
    fn render(props: &UndoManagerProps, children: Vec<RsxNode>) -> RsxNode {
        let own = use_undo_manager();
        let manager = props.manager.clone().unwrap_or(own);
        manager.0.bind();
        let engine_side = scope_node(manager.0.clone(), children);
        provide_context_node(manager, engine_side)
    }
}

#[::rfgui_rsx::component]
impl crate::ui::RsxTag for UndoManager {
    type Props = __UndoManagerPropsInit;
    type StrictProps = UndoManagerProps;
    const ACCEPTS_CHILDREN: bool = true;

    fn into_strict(p: Self::Props) -> Self::StrictProps {
        p.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<crate::ui::RsxKey>,
    ) -> RsxNode {
        <Self as RsxComponent<UndoManagerProps>>::render(&props, children)
    }
}
