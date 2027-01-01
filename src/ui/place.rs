//! Where a node is inside the component that renders it.
//!
//! The state of a component belongs to its place: what it is in, and where
//! `rsx!` has it there. So a condition that puts something before a component,
//! or takes it away again, leaves the state of that component alone.
use super::{RsxKey, RsxNode};
use rustc_hash::FxHasher;
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};

/// A hash of the way from the root of a component's output down to a node.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place(pub(crate) u64);

/// A step of the way. The first number of a child tells what it is and where
/// `rsx!` has it.
#[derive(Hash)]
enum Step {
    Nth(u64, u32),
    Key(u64, u64),
    GlobalKey(u64),
    Fallback,
    Call(usize),
}

impl Place {
    fn step(self, step: Step) -> Self {
        let mut hasher = FxHasher::default();
        hasher.write_u64(self.0);
        step.hash(&mut hasher);
        Self(hasher.finish())
    }

    /// The place of the `nth` tree that a component renders by hand.
    pub(crate) fn of_call(nth: usize) -> Self {
        Self(0).step(Step::Call(nth))
    }

    pub(crate) fn keyed(key: u64) -> Self {
        Self(0).step(Step::Key(0, key))
    }

    /// The place of a node that is alone in this one.
    pub(crate) fn only_child(self, child: &RsxNode) -> Self {
        Siblings::new(self).place(child)
    }

    /// Where an error boundary shows what it has instead of its child.
    pub(crate) fn fallback(self) -> Self {
        self.step(Step::Fallback)
    }
}

/// Gives the children of one node their places, from first to last.
pub(crate) struct Siblings {
    parent: Place,
    /// How many without a key there were so far, by where `rsx!` has them and
    /// what they are. As many entries as the source has places, not as there
    /// are children.
    seen: SmallVec<[(u64, u32); 4]>,
}

impl Siblings {
    pub(crate) fn new(parent: Place) -> Self {
        Self {
            parent,
            seen: SmallVec::new(),
        }
    }

    pub(crate) fn place(&mut self, child: &RsxNode) -> Place {
        let mut hasher = FxHasher::default();
        match child {
            // No component is in a text.
            RsxNode::Text(_) => return self.parent,
            RsxNode::Element(node) => match node.tag_descriptor {
                Some(descriptor) => descriptor.type_id.hash(&mut hasher),
                None => node.tag.hash(&mut hasher),
            },
            RsxNode::Component(node) => node.tag_type_id().hash(&mut hasher),
            RsxNode::Provider(node) => (1_u8, node.type_id).hash(&mut hasher),
            RsxNode::Fragment(_) => 2_u8.hash(&mut hasher),
            RsxNode::ErrorBoundary(_) => 3_u8.hash(&mut hasher),
        }
        let identity = child.identity();
        identity.source_place().hash(&mut hasher);
        let kind = hasher.finish();
        match identity.key {
            // Keeps its state wherever in the component it goes.
            Some(RsxKey::Global(key)) => Place(0).step(Step::GlobalKey(key.id())),
            Some(RsxKey::Local(key)) => self.parent.step(Step::Key(kind, key)),
            None => {
                let nth = match self.seen.iter_mut().rev().find(|(seen, _)| *seen == kind) {
                    Some((_, count)) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        self.seen.push((kind, 0));
                        0
                    }
                };
                self.parent.step(Step::Nth(kind, nth))
            }
        }
    }
}

/// The place in the source of what `rsx!` has as the child number `index`,
/// for a node that had the place `inner` where it came from. A component puts
/// its children somewhere of its own, and they keep apart there.
pub(crate) fn source_place(index: usize, inner: u64) -> u64 {
    let mut hasher = FxHasher::default();
    (index + 1, inner).hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests;
