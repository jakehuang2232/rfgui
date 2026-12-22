//! The order live passes have to keep.

use rustc_hash::FxHashMap;

use super::cut::LogicalPass;
use super::input::ResourceId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EdgeKind {
    /// `to` reads what `from` wrote.
    ReadAfterWrite,
    /// `to` replaces what `from` reads.
    WriteAfterRead,
    /// `to` replaces what `from` wrote without reading it.
    WriteAfterWrite,
}

/// `from` runs before `to` because of `resource`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub from: usize,
    pub to: usize,
    pub resource: ResourceId,
    pub kind: EdgeKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Constraints {
    /// At most two per resource use. Every edge points forward in pass order.
    pub edges: Vec<Edge>,
    /// The live passes that are barriers.
    pub barriers: Vec<usize>,
    /// The live passes in declaration order, split at the barriers. Each
    /// barrier is a segment of its own. Segments run one after another.
    pub segments: Vec<Vec<usize>>,
}

#[derive(Default)]
struct ResourceHistory {
    writer: Option<usize>,
    /// Live readers since `writer`.
    readers: Vec<usize>,
}

impl Constraints {
    pub(super) fn between_live(passes: &[LogicalPass], live: &[bool]) -> Self {
        let mut constraints = Self::default();
        let mut histories = FxHashMap::<ResourceId, ResourceHistory>::default();
        let mut segment = Vec::new();
        for (position, pass) in passes.iter().enumerate().filter(|(pass, _)| live[*pass]) {
            if pass.traits.barrier {
                constraints.barriers.push(position);
                if !segment.is_empty() {
                    constraints.segments.push(std::mem::take(&mut segment));
                }
                constraints.segments.push(vec![position]);
            } else {
                segment.push(position);
            }
            for resource_use in &pass.uses {
                let history = histories.entry(resource_use.resource).or_default();
                let mut connect = |from, kind| {
                    constraints.edges.push(Edge {
                        from,
                        to: position,
                        resource: resource_use.resource,
                        kind,
                    });
                };
                if let Some(writer) = history.writer {
                    if resource_use.reads {
                        connect(writer, EdgeKind::ReadAfterWrite);
                    } else if resource_use.writes {
                        connect(writer, EdgeKind::WriteAfterWrite);
                    }
                }
                if resource_use.writes {
                    for reader in history.readers.drain(..) {
                        connect(reader, EdgeKind::WriteAfterRead);
                    }
                    history.writer = Some(position);
                } else {
                    history.readers.push(position);
                }
            }
        }
        if !segment.is_empty() {
            constraints.segments.push(segment);
        }
        constraints
    }
}
