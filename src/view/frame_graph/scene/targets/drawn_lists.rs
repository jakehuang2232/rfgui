//! The command lists the last frame drew, for the next one to go on from.

use std::ops::Range;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::draw::Surface;
use super::{Entry, EntryList};
use crate::view::frame_graph::render_command::CommandList;
use crate::view::frame_graph::scene::isolate::SectionKey;
use crate::view::frame_graph::schedule::input::TargetId;

#[cfg(test)]
mod tests;

/// Drawing fewer commands than this anew takes less than keeping them.
const MIN_LENGTH: usize = 8;

/// By target; the root target has no key.
#[derive(Default)]
pub(crate) struct DrawnLists {
    kept: FxHashMap<Option<SectionKey>, (CommandList, Option<Source>)>,
    /// What this frame's lists are drawn from.
    open: Vec<(TargetId, Option<SectionKey>, Source)>,
}

/// What a list was drawn from.
pub(super) struct Source {
    pub(super) entries: Rc<Vec<Entry>>,
    surface: Surface,
    /// Where the commands of each entry end.
    pub(super) ends: Vec<usize>,
    /// The entries that have to be drawn into every graph, in order.
    pub(super) attached: Vec<usize>,
}

impl DrawnLists {
    /// The last list of a target. Without a source it only has arrays to use
    /// again.
    pub(super) fn take(
        &mut self,
        key: Option<SectionKey>,
    ) -> Option<(CommandList, Option<Source>)> {
        self.kept.remove(&key)
    }

    pub(super) fn note(&mut self, target: TargetId, key: Option<SectionKey>, source: Source) {
        self.open.push((target, key, source));
    }

    /// Keeps the lists of a frame that is over, by id, in place of those of
    /// earlier ones. A frame that drew nothing leaves them.
    pub(crate) fn keep(&mut self, lists: Vec<CommandList>) {
        if self.open.is_empty() {
            return;
        }
        let mut lists: Vec<_> = lists.into_iter().map(Some).collect();
        self.kept.clear();
        for (TargetId(id), key, source) in self.open.drain(..) {
            let list = lists.get_mut(id as usize);
            let long = list.filter(|list| list.as_ref().is_some_and(|it| it.len() >= MIN_LENGTH));
            let Some(mut list) = long.and_then(Option::take) else {
                continue;
            };
            let source = list.is_whole.then_some(source);
            list.trim();
            self.kept.insert(key, (list, source));
        }
    }
}

impl Source {
    pub(super) fn new(entries: &EntryList, surface: Surface) -> Self {
        Self {
            entries: Rc::clone(&entries.entries),
            surface,
            ends: Vec::with_capacity(entries.len()),
            attached: Vec::new(),
        }
    }

    /// The entries that have to be drawn again to get from this to `entries`,
    /// in order. `None` if that cannot be told, or if drawing all of them
    /// takes less than replacing so many.
    pub(super) fn outdated(&self, entries: &EntryList, surface: Surface) -> Option<Vec<usize>> {
        let places = match &entries.change {
            _ if surface != self.surface => return None,
            _ if Rc::ptr_eq(&entries.entries, &self.entries) => &[],
            Some(change) if Rc::ptr_eq(&change.before, &self.entries) => change.places.as_slice(),
            _ => return None,
        };
        let most = entries.len() / 2;
        if places.len().max(self.attached.len()) > most {
            return None;
        }
        let mut outdated = [places, &self.attached].concat();
        outdated.sort_unstable();
        outdated.dedup();
        (outdated.len() <= most).then_some(outdated)
    }

    pub(super) fn commands(&self, index: usize) -> Option<Range<usize>> {
        let start = match index.checked_sub(1) {
            Some(before) => *self.ends.get(before)?,
            None => 0,
        };
        Some(start..*self.ends.get(index)?)
    }
}
