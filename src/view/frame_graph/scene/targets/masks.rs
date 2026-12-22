//! Which mask commands of a target belong together.

use rustc_hash::FxHashSet;

use super::surfaces::Item;
use crate::view::frame_graph::scene::groups::SnapNodeId;
use crate::view::frame_graph::scene::isolate::Run;
use crate::view::frame_graph::scene::{CommandId, MaskEdge, Scene};

#[derive(Default)]
pub(super) struct Masks {
    /// Both ends of every mask that has two in this target. These nest.
    pub paired: FxHashSet<CommandId>,
    pub unpaired: Vec<CommandId>,
}

/// Pairs the masks of one target by their owner. A mask that is not closed
/// before the one around it, or in another target, has no partner.
pub(super) fn pair<C>(scene: &Scene<C>, runs: &[Run], items: &[Item]) -> Masks {
    let mut masks = Masks::default();
    let mut open = Vec::<(Option<SnapNodeId>, CommandId)>::new();
    for item in items {
        let &Item::Run { run, .. } = item else {
            continue;
        };
        let run = &runs[run];
        let owner = scene.groups(run.segment).and_then(|groups| groups.snap);
        for &command in run.commands.iter() {
            let mask = scene.command(command).and_then(|found| found.traits.mask);
            match mask {
                None => {}
                Some(MaskEdge::Push) => open.push((owner, command)),
                Some(MaskEdge::Pop) => {
                    let push = open.iter().rposition(|&(other, _)| other == owner);
                    let Some(push) = push else {
                        masks.unpaired.push(command);
                        continue;
                    };
                    masks.paired.extend([open[push].1, command]);
                    let left_open = open.drain(push..).skip(1);
                    masks.unpaired.extend(left_open.map(|(_, command)| command));
                }
            }
        }
    }
    masks
        .unpaired
        .extend(open.into_iter().map(|(_, command)| command));
    masks
}
