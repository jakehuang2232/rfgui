//! The side of an undo manager that only the engine sees: the steps, which
//! node each command belongs to, and carrying them out.
use super::{UndoCommand, UndoContext, UndoResult};
use crate::ui::state::{RuntimeId, Watched, current_event};
use crate::ui::{NodeId, run_callback};
use crate::view::ViewportControl;
use crate::view::node_arena::NodeArena;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UndoDirection {
    Undo,
    Redo,
}

impl UndoDirection {
    fn reversed(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }
}

/// A node of one arena, without keeping it alive.
#[derive(Clone)]
pub(crate) struct UndoNode {
    arena: Arc<()>,
    key: NodeId,
}

impl UndoNode {
    pub(crate) fn new(arena: &NodeArena, key: NodeId) -> Self {
        Self {
            arena: arena.mutation_identity(),
            key,
        }
    }

    fn is_alive(&self, arena: &NodeArena) -> bool {
        Arc::ptr_eq(&self.arena, &arena.mutation_identity()) && arena.contains_key(self.key)
    }

    fn same(&self, other: &Self) -> bool {
        self.key == other.key && Arc::ptr_eq(&self.arena, &other.arena)
    }
}

struct Entry {
    node: Option<UndoNode>,
    command: Box<dyn UndoCommand>,
}

impl Entry {
    fn is_alive(&self, arena: &NodeArena) -> bool {
        self.node.as_ref().is_none_or(|node| node.is_alive(arena))
    }

    fn is_of(&self, node: &UndoNode) -> bool {
        self.node.as_ref().is_some_and(|own| own.same(node))
    }

    fn can_merge(&self, next: &Self) -> bool {
        let same_node = match (&self.node, &next.node) {
            (Some(node), Some(next)) => node.same(next),
            (None, None) => true,
            _ => false,
        };
        same_node && self.command.can_merge(next.command.as_ref())
    }

    fn run(
        &mut self,
        direction: UndoDirection,
        arena: &NodeArena,
        control: &mut ViewportControl<'_>,
    ) -> UndoResult {
        if !self.is_alive(arena) {
            return UndoResult::Stale;
        }
        let mut cx = UndoContext {
            node: self.node.as_ref().map(|node| node.key),
            arena,
            control,
        };
        // A command that panics may have changed anything, so nothing that
        // builds on it can be trusted.
        let mut result = UndoResult::Stale;
        run_callback("an undo command", || {
            result = match direction {
                UndoDirection::Undo => self.command.undo(&mut cx),
                UndoDirection::Redo => self.command.redo(&mut cx),
            }
        });
        result
    }
}

/// What one event did, in the order it was done.
#[derive(Default)]
struct Step(Vec<Entry>);

impl Step {
    fn can_merge(&self, next: &Self) -> bool {
        self.0.len() == next.0.len() && self.0.iter().zip(&next.0).all(|(a, b)| a.can_merge(b))
    }

    fn merge(&mut self, next: Self) {
        for (entry, next) in self.0.iter_mut().zip(next.0) {
            entry.command.merge(next.command);
        }
    }

    /// An app command says more about an event than the edit it followed.
    fn name(&self) -> Option<String> {
        let mut names = self.0.iter().rev().filter_map(|entry| entry.command.name());
        names.next().map(str::to_owned)
    }
}

struct Steps {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    limit: usize,
    /// The event that made the newest step. More of the same event joins it.
    event: Option<u64>,
    /// The newest step has not been compared with the one before it.
    unmerged: bool,
    /// Something was undone or redone. The next step starts afresh.
    sealed: bool,
}

impl Steps {
    /// Moves every entry `gone` picks into `trash`, and drops empty steps.
    fn remove(&mut self, trash: &mut Vec<Entry>, gone: impl Fn(&Entry) -> bool) {
        let mut keep = |step: &mut Step| {
            trash.extend(step.0.extract_if(.., |entry| gone(entry)));
            !step.0.is_empty()
        };
        let newest = self.undo.len();
        self.undo.retain_mut(&mut keep);
        self.redo.retain_mut(&mut keep);
        if self.undo.len() != newest {
            self.event = None;
            self.unmerged = false;
        }
    }
}

struct Inner {
    /// The viewport whose tree carries this history. It carries out requests.
    owner: Cell<RuntimeId>,
    replaying: Cell<bool>,
    steps: RefCell<Steps>,
    can_undo: Watched<bool>,
    can_redo: Watched<bool>,
    undo_name: Watched<Option<String>>,
    redo_name: Watched<Option<String>>,
}

/// What an [`UndoManager`](super::UndoManager) stands for. Clones share it.
#[derive(Clone)]
pub(crate) struct UndoHistory(Rc<Inner>);

impl Default for UndoHistory {
    fn default() -> Self {
        Self::new(super::DEFAULT_LIMIT)
    }
}

impl PartialEq for UndoHistory {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl UndoHistory {
    pub(super) fn new(limit: usize) -> Self {
        Self(Rc::new(Inner {
            owner: Cell::default(),
            replaying: Cell::new(false),
            steps: RefCell::new(Steps {
                undo: VecDeque::new(),
                redo: Vec::new(),
                limit: limit.max(1),
                event: None,
                unmerged: false,
                sealed: false,
            }),
            can_undo: Watched::new(false),
            can_redo: Watched::new(false),
            undo_name: Watched::new(None),
            redo_name: Watched::new(None),
        }))
    }

    pub(crate) fn can(&self, direction: UndoDirection) -> bool {
        let steps = self.0.steps.borrow();
        match direction {
            UndoDirection::Undo => !steps.undo.is_empty(),
            UndoDirection::Redo => !steps.redo.is_empty(),
        }
    }

    pub(crate) fn owner(&self) -> RuntimeId {
        self.0.owner.get()
    }

    /// Called while a viewport renders the manager's tag, or records in it.
    pub(crate) fn bind(&self) {
        self.0.owner.set(RuntimeId::current());
    }

    pub(crate) fn record(&self, node: Option<UndoNode>, command: Box<dyn UndoCommand>) {
        if self.0.replaying.get() {
            return;
        }
        let entry = Entry { node, command };
        let event = current_event();
        let joins = {
            let steps = self.0.steps.borrow();
            event.is_some() && steps.event == event && !steps.undo.is_empty()
        };
        if !joins {
            self.settle();
        }
        // Commands are dropped once the steps are free again, because what
        // they hold may use the manager.
        let _dropped = {
            let mut steps = self.0.steps.borrow_mut();
            let steps = &mut *steps;
            let mut oldest = None;
            match steps.undo.back_mut().filter(|_| joins) {
                Some(step) => step.0.push(entry),
                None => {
                    steps.undo.push_back(Step(vec![entry]));
                    if steps.undo.len() > steps.limit {
                        oldest = steps.undo.pop_front();
                    }
                    steps.event = event;
                    steps.unmerged = !std::mem::take(&mut steps.sealed);
                }
            }
            (std::mem::take(&mut steps.redo), oldest)
        };
        self.publish();
    }

    /// Ends the newest step, which becomes part of the one before it when all
    /// of its commands agree to that.
    fn settle(&self) {
        let (mut previous, step) = {
            let mut steps = self.0.steps.borrow_mut();
            steps.event = None;
            if !std::mem::take(&mut steps.unmerged) || steps.undo.len() < 2 {
                return;
            }
            let step = steps.undo.pop_back().unwrap_or_default();
            (steps.undo.pop_back().unwrap_or_default(), step)
        };
        let rest = if previous.can_merge(&step) {
            previous.merge(step);
            None
        } else {
            Some(step)
        };
        let mut steps = self.0.steps.borrow_mut();
        steps.undo.push_back(previous);
        steps.undo.extend(rest);
    }

    /// Runs the newest step that still has something to change.
    pub(crate) fn run(
        &self,
        direction: UndoDirection,
        arena: &NodeArena,
        control: &mut ViewportControl<'_>,
    ) {
        if self.0.replaying.replace(true) {
            return;
        }
        self.settle();
        self.0.steps.borrow_mut().sealed = true;
        while let Some(step) = self.pop(direction) {
            let (step, outcome) = self.run_step(step, direction, arena, control);
            if step.0.is_empty() {
                continue;
            }
            let mut steps = self.0.steps.borrow_mut();
            let to_undo = (direction == UndoDirection::Undo) != (outcome == UndoResult::Done);
            if to_undo {
                steps.undo.push_back(step);
            } else {
                steps.redo.push(step);
            }
            break;
        }
        self.0.replaying.set(false);
        self.publish();
    }

    fn pop(&self, direction: UndoDirection) -> Option<Step> {
        let mut steps = self.0.steps.borrow_mut();
        match direction {
            UndoDirection::Undo => steps.undo.pop_back(),
            UndoDirection::Redo => steps.redo.pop(),
        }
    }

    /// Returns what is left of the step, and whether it was done or blocked.
    fn run_step(
        &self,
        step: Step,
        direction: UndoDirection,
        arena: &NodeArena,
        control: &mut ViewportControl<'_>,
    ) -> (Step, UndoResult) {
        let backwards = direction == UndoDirection::Undo;
        let mut waiting = VecDeque::from(step.0);
        let mut done = VecDeque::new();
        let mut outcome = UndoResult::Done;
        while let Some(mut entry) = take_next(&mut waiting, backwards) {
            match entry.run(direction, arena, control) {
                UndoResult::Done => put_back(&mut done, entry, backwards),
                UndoResult::Stale => {
                    if let Some(node) = &entry.node {
                        self.remove(|other| other.is_of(node));
                        waiting.retain(|other| !other.is_of(node));
                        done.retain(|other| !other.is_of(node));
                    }
                }
                UndoResult::Blocked => {
                    put_back(&mut waiting, entry, !backwards);
                    outcome = UndoResult::Blocked;
                    break;
                }
            }
        }
        if outcome == UndoResult::Blocked {
            while let Some(mut entry) = take_next(&mut done, !backwards) {
                if entry.run(direction.reversed(), arena, control) != UndoResult::Stale {
                    put_back(&mut waiting, entry, !backwards);
                }
            }
            done = waiting;
        }
        (Step(done.into()), outcome)
    }

    /// Drops the commands of nodes that left `arena`.
    pub(crate) fn sweep(&self, arena: &NodeArena) {
        self.remove(|entry| !entry.is_alive(arena));
        self.publish();
    }

    fn remove(&self, gone: impl Fn(&Entry) -> bool) {
        // Dropped after the steps are free again.
        let mut trash = Vec::new();
        self.0.steps.borrow_mut().remove(&mut trash, gone);
    }

    pub(crate) fn downgrade(&self) -> WeakUndoHistory {
        WeakUndoHistory(Rc::downgrade(&self.0))
    }

    fn name(&self, direction: UndoDirection) -> Option<String> {
        let steps = self.0.steps.borrow();
        match direction {
            UndoDirection::Undo => steps.undo.back(),
            UndoDirection::Redo => steps.redo.last(),
        }?
        .name()
    }

    /// [`Self::can`], which the running render then depends on.
    pub(super) fn watch_can(&self, direction: UndoDirection) -> bool {
        match direction {
            UndoDirection::Undo => &self.0.can_undo,
            UndoDirection::Redo => &self.0.can_redo,
        }
        .watch();
        self.can(direction)
    }

    /// The name of the next step, which the running render then depends on.
    pub(super) fn watch_name(&self, direction: UndoDirection) -> Option<String> {
        match direction {
            UndoDirection::Undo => &self.0.undo_name,
            UndoDirection::Redo => &self.0.redo_name,
        }
        .watch();
        self.name(direction)
    }

    /// Tells the components that read any of this and would now see something
    /// else.
    fn publish(&self) {
        let (undo, redo) = (UndoDirection::Undo, UndoDirection::Redo);
        self.0.can_undo.set(self.can(undo));
        self.0.can_redo.set(self.can(redo));
        self.0.undo_name.set(self.name(undo));
        self.0.redo_name.set(self.name(redo));
    }

    pub(super) fn clear(&self) {
        self.remove(|_| true);
        self.publish();
    }

    /// How many steps can be undone and redone.
    pub(super) fn len(&self) -> Option<(usize, usize)> {
        let steps = self.0.steps.try_borrow().ok()?;
        Some((steps.undo.len(), steps.redo.len()))
    }
}

/// Takes the last entry when going backwards through a step, else the first.
fn take_next(entries: &mut VecDeque<Entry>, backwards: bool) -> Option<Entry> {
    if backwards {
        entries.pop_back()
    } else {
        entries.pop_front()
    }
}

/// Adds an entry on the side that keeps the order things were done in.
fn put_back(entries: &mut VecDeque<Entry>, entry: Entry, in_front: bool) {
    if in_front {
        entries.push_front(entry);
    } else {
        entries.push_back(entry);
    }
}

pub(crate) struct WeakUndoHistory(Weak<Inner>);

impl WeakUndoHistory {
    pub(crate) fn upgrade(&self) -> Option<UndoHistory> {
        self.0.upgrade().map(UndoHistory)
    }

    pub(crate) fn is(&self, history: &UndoHistory) -> bool {
        std::ptr::eq(self.0.as_ptr(), Rc::as_ptr(&history.0))
    }
}
