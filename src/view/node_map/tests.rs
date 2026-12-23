use slotmap::SlotMap;

use super::NodeMap;
use crate::view::compositor::property_tree::{ClipNodeId, ClipNodeRole};
use crate::view::node_arena::NodeKey;

fn sorted(map: &NodeMap<NodeKey, u32>) -> Vec<(NodeKey, u32)> {
    let mut entries: Vec<_> = map.iter().map(|(&key, &value)| (key, value)).collect();
    entries.sort();
    entries
}

#[test]
fn keeps_every_other_entry_when_some_are_removed() {
    let mut slots = SlotMap::<NodeKey, ()>::with_key();
    let keys: Vec<_> = (0..6).map(|_| slots.insert(())).collect();
    let mut map = NodeMap::default();
    for at in (0..6).rev() {
        assert_eq!(map.insert(keys[at], at as u32), None);
    }

    assert_eq!(map.remove(&keys[5]), Some(5));
    assert_eq!(map.remove(&keys[5]), None);
    assert_eq!(map.remove(&keys[0]), Some(0));
    map.retain(|_, value| *value != 2);

    let left = [1, 3, 4];
    assert_eq!(sorted(&map), left.map(|at| (keys[at], at as u32)));
    for at in 0..6 {
        let value = left.contains(&at).then_some(at as u32);
        assert_eq!(map.get(&keys[at]).copied(), value);
    }
}

#[test]
fn a_removed_node_and_the_one_that_took_its_slot_both_have_entries() {
    let mut slots = SlotMap::<NodeKey, ()>::with_key();
    let old = slots.insert(());
    let mut map = NodeMap::default();
    map.insert(old, 1);
    slots.remove(old);
    let new = slots.insert(());
    assert_eq!(map.get(&new), None);

    assert_eq!(*map.get_or_insert_with(new, || 2), 2);
    assert_eq!(*map.get_or_insert_with(old, || 9), 1);
    assert_eq!(map.insert(old, 3), Some(1));
    assert_eq!(map.get_mut(&old), Some(&mut 3));
    assert_eq!(map.len(), 2);
    assert_eq!(sorted(&map).len(), 2);

    let mut without_old = map.clone();
    without_old.retain(|&key, _| key != old);
    assert_eq!(sorted(&without_old), [(new, 2)]);

    // The one that is gone still has its entry when the new one goes first.
    assert_eq!(map.remove(&new), Some(2));
    assert_eq!(map.get(&old), Some(&3));
    assert_eq!(map.remove(&old), Some(3));
    assert!(map.is_empty());
}

#[test]
fn an_owner_has_an_entry_for_each_clip_role() {
    let mut slots = SlotMap::<NodeKey, ()>::with_key();
    let mut map = NodeMap::default();
    for owner in [slots.insert(()), slots.insert(())] {
        for role in [ClipNodeRole::SelfClip, ClipNodeRole::ContentsClip] {
            assert_eq!(map.insert(ClipNodeId { owner, role }, (owner, role)), None);
        }
    }
    assert_eq!(map.len(), 4);
    assert!(
        map.iter()
            .all(|(id, value)| (id.owner, id.role) == *value && map[id] == *value)
    );
}
