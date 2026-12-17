//! Row-local state follows data keys, independently of the current slot.
use super::*;
use rfgui::ui::{Binding, component, use_state};
use rfgui_components::{DynamicVirtualList, VirtualRowKey};

type Observed = Rc<RefCell<Vec<(u64, Binding<u64>)>>>;

#[component]
fn Record(id: u64, observed: &Observed) -> RsxNode {
    let state = use_state(|| id);
    observed.borrow_mut().push((id, state.binding()));
    rsx! { <Element focusable style={{width:Length::px(80.),height:Length::px(20.)}}/> }
}

#[derive(Clone)]
struct Records {
    ids: Rc<[u64]>,
    dynamic: bool,
    observed: Observed,
}

impl App for Records {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let keys = self.ids.clone();
        let key: VirtualRowKey = Rc::new(move |i| keys[i]);
        let ids = self.ids.clone();
        let log = self.observed.clone();
        let row: VirtualRowBuilder = Rc::new(move |i| {
            let id = ids[i];
            rsx! {<Record id={id} observed={log.clone()}/>}
        });
        let n = self.ids.len();
        if self.dynamic {
            rsx! {<DynamicVirtualList item_count={n} estimated_row_height={20.}
            height={100.} row_key={key} render_row={row}/>}
        } else {
            rsx! {<VirtualList item_count={n} row_height={20.}
            height={100.} row_key={key} render_row={row}/>}
        }
    }
}

fn leaf(view: &Viewport, dynamic: bool, slot: usize) -> rfgui::view::NodeKey {
    let arena = view.node_arena();
    let root = arena.roots()[0];
    let parent = if dynamic {
        root
    } else {
        arena.children_of(root)[0]
    };
    arena.children_of(arena.children_of(parent)[slot])[0]
}

#[test]
fn insertion_reordering_and_removal_keep_state_on_the_record() {
    for dynamic in [false, true] {
        let mut view = Viewport::new();
        view.set_size(160, 100);
        let log = Observed::default();
        let mount = |v: &mut Viewport, ids: &[u64]| {
            // Memoized records can move without running their render bodies.
            // Keep each record's latest binding and verify node moves separately.
            v.set_app(Box::new(Records {
                ids: ids.into(),
                dynamic,
                observed: log.clone(),
            }));
            frame(v);
            let seen = log.borrow();
            ids.iter()
                .map(|id| seen.iter().rev().find(|x| x.0 == *id).unwrap().1.clone())
                .collect::<Vec<_>>()
        };
        let initial = mount(&mut view, &[11, 22, 33]);
        let first = leaf(&view, dynamic, 0);
        let target = leaf(&view, dynamic, 1);
        let last = leaf(&view, dynamic, 2);
        view.set_focused_node_id(Some(target));
        initial[1].set(77);
        let moved = mount(&mut view, &[44, 33, 11, 22]);
        assert_eq!(leaf(&view, dynamic, 1), last);
        assert_eq!(leaf(&view, dynamic, 2), first);
        assert_eq!(leaf(&view, dynamic, 3), target);
        assert_eq!(view.focused_node_id(), Some(target));
        assert_eq!(
            moved.iter().map(Binding::get).collect::<Vec<_>>(),
            [44, 33, 11, 77]
        );
        let remaining = mount(&mut view, &[33, 44, 11]);
        assert_eq!(
            remaining.iter().map(Binding::get).collect::<Vec<_>>(),
            [33, 44, 11]
        );
        assert_eq!(view.focused_node_id(), None);
        assert!(view.node_arena().get(target).is_none());
        initial[1].set(999);
        let fresh = mount(&mut view, &[22, 11, 33, 44]);
        assert_eq!(fresh[0].get(), 22);
        assert_ne!(leaf(&view, dynamic, 0), target);
    }
}

#[test]
fn distant_rows_cannot_inherit_state_from_an_evicted_slot_or_another_viewport() {
    for dynamic in [false, true] {
        let records = Records {
            ids: (0..1000).collect(),
            dynamic,
            observed: Observed::default(),
        };
        let mut a = Viewport::new();
        let mut b = Viewport::new();
        for v in [&mut a, &mut b] {
            v.set_size(160, 100);
            v.set_app(Box::new(records.clone()));
            frame(v);
        }
        let initial = records.observed.take();
        initial[0].1.set(7000);
        frame(&mut a);
        assert_eq!(records.observed.take()[0].1.get(), 7000);
        assert_eq!(initial[7].1.get_committed(), 0);
        scroll(&a, 15000.);
        frame(&mut a);
        assert_eq!(records.observed.take()[0].1.get(), 748);
        scroll(&a, 0.);
        frame(&mut a);
        let first = records.observed.take()[0].1.clone();
        assert_eq!(first.get(), 0);
        initial[0].1.set(999);
        frame(&mut a);
        assert_eq!(first.get_committed(), 0);
        assert!(records.observed.take().is_empty());
    }
}
