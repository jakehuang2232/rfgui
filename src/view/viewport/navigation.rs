//! Lazy, viewport-local keyboard traversal. The order is structural, while
//! visibility (including animated back faces) is verified at use time.
use super::*;
use crate::ui::FocusReason;
use crate::view::NodeArena;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusDirection {
    Next,
    Previous,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum FocusBoundary {
    /// Keep traversal inside this viewport, including a single stop.
    #[default]
    Wrap,
    /// Return an unhandled Tab at the boundary so the host may take over.
    Release,
}

/// A strategy proposes a target. The viewport validates membership and
/// eligibility before committing it through the normal focus transaction.
pub trait FocusNavigator {
    fn next(
        &self,
        context: &FocusNavigationContext<'_>,
        direction: FocusDirection,
    ) -> Option<NodeId>;
}

#[derive(Default)]
pub struct TreeOrderNavigator;

pub struct FocusNavigationContext<'a> {
    arena: &'a NodeArena,
    order: &'a Order,
    pub current: Option<NodeId>,
    pub boundary: FocusBoundary,
}

impl FocusNavigationContext<'_> {
    /// Live stops in forward order. Direct-only hosts remain internal anchors.
    pub fn stops(&self) -> impl DoubleEndedIterator<Item = NodeId> + '_ {
        self.order
            .keys
            .iter()
            .copied()
            .filter(|&key| self.arena.interaction_state(key).tab_stop())
    }
}

impl FocusNavigator for TreeOrderNavigator {
    fn next(
        &self,
        context: &FocusNavigationContext<'_>,
        direction: FocusDirection,
    ) -> Option<NodeId> {
        let order = context.order;
        let pos = context
            .current
            .and_then(|k| order.positions.get(&k).copied());
        let wrap = context.boundary == FocusBoundary::Wrap;
        let eligible = |&key: &NodeId| context.arena.interaction_state(key).tab_stop();
        match direction {
            FocusDirection::Next => {
                let (before, after) = order.keys.split_at(pos.map_or(0, |p| p + 1));
                after
                    .iter()
                    .chain(if wrap { before } else { &[] })
                    .copied()
                    .find(eligible)
            }
            FocusDirection::Previous => {
                let (before, after) = order.keys.split_at(pos.unwrap_or(order.keys.len()));
                (if wrap { after } else { &[] })
                    .iter()
                    .chain(before)
                    .rev()
                    .copied()
                    .find(eligible)
            }
        }
    }
}

#[derive(Default)]
struct Order {
    version: Option<(u64, u64)>,
    keys: Vec<NodeId>,
    positions: FxHashMap<NodeId, usize>,
    #[cfg(test)]
    builds: usize,
}

impl Order {
    fn refresh(&mut self, arena: &NodeArena) {
        let version = (arena.topology_clock(), arena.navigation_revision());
        if self.version == Some(version) {
            return;
        }
        self.keys.clear();
        self.positions.clear();
        let mut stack: Vec<_> = arena.roots().iter().rev().copied().collect();
        let mut priority = Vec::new();
        while let Some(key) = stack.pop() {
            let Some(node) = arena.get(key) else { continue };
            if node.interaction.inert || node.interaction.disabled {
                continue;
            }
            if let Some(index) = node.local_tab_index() {
                if index > 0 {
                    priority.push((index, key));
                } else {
                    // A negative index anchors traversal after a mouse click
                    // without being a sequential destination itself.
                    self.keys.push(key);
                }
            }
            stack.extend(node.children().iter().rev().copied());
        }
        if !priority.is_empty() {
            priority.sort_by_key(|&(index, _)| index);
            self.keys
                .splice(..0, priority.into_iter().map(|(_, key)| key));
        }
        self.positions
            .extend(self.keys.iter().enumerate().map(|(i, &key)| (key, i)));
        self.version = Some(version);
        #[cfg(test)]
        {
            self.builds += 1;
        }
    }
}

#[derive(Default)]
pub(super) struct Navigation {
    order: Order,
    boundary: FocusBoundary,
    navigator: Option<Box<dyn FocusNavigator>>,
}

impl Navigation {
    pub(super) fn first_stop(&mut self, arena: &NodeArena) -> Option<NodeId> {
        self.order.refresh(arena);
        self.order
            .keys
            .iter()
            .copied()
            .find(|&key| arena.interaction_state(key).tab_stop())
    }
}

impl Viewport {
    pub fn set_focus_boundary(&mut self, boundary: FocusBoundary) {
        self.focus.navigation.boundary = boundary;
    }

    pub fn set_focus_navigator(&mut self, navigator: impl FocusNavigator + 'static) {
        self.focus.navigation.navigator = Some(Box::new(navigator));
    }

    pub fn focus_next(&mut self) -> bool {
        self.navigate(FocusDirection::Next)
    }

    pub fn focus_previous(&mut self) -> bool {
        self.navigate(FocusDirection::Previous)
    }

    pub(super) fn navigate(&mut self, direction: FocusDirection) -> bool {
        if !self.has_host_focus() {
            return false;
        }
        let current = self.focused_node_id();
        let navigation = &mut self.focus.navigation;
        let arena = &self.scene.node_arena;
        navigation.order.refresh(arena);
        let context = FocusNavigationContext {
            arena,
            order: &navigation.order,
            current,
            boundary: if arena.active_modal().is_some() {
                FocusBoundary::Wrap
            } else {
                navigation.boundary
            },
        };
        let strategy = navigation
            .navigator
            .as_deref()
            .unwrap_or(&TreeOrderNavigator);
        let Some(key) = strategy.next(&context, direction) else {
            return false;
        };
        if !navigation.order.positions.contains_key(&key)
            || !arena.interaction_state(key).tab_stop()
        {
            return false;
        }
        self.change_focus(Some(key), FocusReason::Keyboard);
        true
    }

    #[cfg(test)]
    pub(super) fn navigation_builds(&self) -> usize {
        self.focus.navigation.order.builds
    }
}

#[cfg(test)]
mod tests;
