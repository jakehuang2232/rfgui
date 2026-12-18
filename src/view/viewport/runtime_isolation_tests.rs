use super::Viewport;
use crate::app::{App, AppContext, AppEvent};
use crate::platform::{HeadlessBackend, PlatformServices};
use crate::ui::{self, RsxNode, global_state, use_global_state};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn services(host: &mut HeadlessBackend) -> PlatformServices<'_> {
    PlatformServices {
        clipboard: &mut host.clipboard,
        cursor: &mut host.cursor,
        redraw: &host.redraw,
    }
}

struct Probe {
    initial: u32,
    builds: Rc<RefCell<Vec<u32>>>,
}

impl App for Probe {
    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        global_state(|| self.initial);
    }

    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        self.builds
            .borrow_mut()
            .push(use_global_state::<u32>().get());
        ui::rsx! { <crate::view::Element /> }
    }

    fn on_event(&mut self, _: &AppEvent, _: &mut AppContext<'_>) {
        use_global_state::<u32>().update(|n| *n += 1);
    }
}

fn probe(initial: u32) -> (Viewport, Rc<RefCell<Vec<u32>>>) {
    let mut viewport = Viewport::new();
    let builds = Rc::new(RefCell::new(Vec::new()));
    viewport.set_size(100, 100);
    viewport.set_app(Box::new(Probe {
        initial,
        builds: builds.clone(),
    }));
    viewport.app_on_ready(services(&mut HeadlessBackend::default()));
    (viewport, builds)
}

#[test]
fn interleaved_app_events_only_rebuild_their_own_viewport() {
    let mut host = HeadlessBackend::default();
    let (mut a, a_builds) = probe(10);
    let (mut b, b_builds) = probe(20);
    a.render_frame(services(&mut host));
    b.render_frame(services(&mut host));
    assert_eq!(*a_builds.borrow(), [10]);
    assert_eq!(*b_builds.borrow(), [20]);
    let event = AppEvent::Resized {
        width: 50,
        height: 50,
        scale: 1.,
    };
    a.dispatch_app_event(&event, services(&mut host));
    b.render_frame(services(&mut host));
    a.render_frame(services(&mut host));
    assert_eq!(*a_builds.borrow(), [10, 11]);
    assert_eq!(*b_builds.borrow(), [20]);
    drop(a);
    b.dispatch_app_event(&event, services(&mut host));
    b.render_frame(services(&mut host));
    assert_eq!(*b_builds.borrow(), [20, 21]);
}

fn counter(viewport: &Viewport, initial: u32) -> ui::State<u32> {
    viewport.with_ui_runtime(|| {
        ui::build_scope(|| {
            ui::with_component_key(Some(ui::RsxKey::Local(7)), || {
                ui::render_component::<Probe, _>(|| ui::use_state(|| initial))
            })
        })
    })
}

fn observe_wakes(viewport: &Viewport) -> Rc<Cell<usize>> {
    let count = Rc::new(Cell::new(0));
    let out = count.clone();
    viewport.with_ui_runtime(|| ui::set_redraw_callback(move || out.set(out.get() + 1)));
    count
}

#[test]
fn identical_keys_and_late_setters_keep_their_owner() {
    let a = Viewport::new();
    let b = Viewport::new();
    let wakes_a = observe_wakes(&a);
    let wakes_b = observe_wakes(&b);
    let state = counter(&a, 10);
    assert_eq!(counter(&b, 20).get(), 20);
    let handle = a.with_ui_runtime(ui::use_viewport);
    b.with_ui_runtime(|| {
        ui::batch_state_updates(|| {
            state.set(12);
            state.update(|n| *n += 1);
            handle.request_redraw();
        });
        assert!(ui::drain_viewport_actions().is_empty());
        assert!(!ui::peek_state_dirty().has_any());
    });
    assert_eq!(wakes_a.get(), 1);
    assert_eq!(wakes_b.get(), 0);
    assert_eq!(
        a.with_ui_runtime(ui::drain_viewport_actions),
        [ui::ViewportAction::RequestRedraw]
    );
    assert_eq!(counter(&a, 0).get(), 13);
    assert_eq!(counter(&b, 0).get(), 20);
    drop(a);
    b.with_ui_runtime(|| {
        state.set(55);
        handle.request_redraw();
        assert!(ui::drain_viewport_actions().is_empty());
        assert!(!ui::peek_state_dirty().has_any());
    });
    assert_eq!(wakes_b.get(), 0);
    assert_eq!(counter(&b, 0).get(), 20);
}

#[test]
fn nested_context_and_unwind_restore_the_previous_viewport() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let a = Viewport::new();
    let b = Viewport::new();
    a.with_ui_runtime(|| {
        global_state(|| 10_u32);
        ui::with_pushed_context_raw(std::any::TypeId::of::<u32>(), Rc::new(33_u32), || {
            let result = catch_unwind(AssertUnwindSafe(|| {
                b.with_ui_runtime(|| {
                    assert_eq!(ui::use_context::<u32>(), None);
                    global_state(|| 20_u32);
                    assert_eq!(a.with_ui_runtime(|| ui::use_context::<u32>()), Some(33));
                    panic!("unwind the inner host")
                })
            }));
            assert_eq!(
                result.unwrap_err().downcast_ref::<&str>(),
                Some(&"unwind the inner host")
            );
            assert_eq!(ui::use_context::<u32>(), Some(33));
            assert_eq!(use_global_state::<u32>().get(), 10);
        });
    });
    assert_eq!(b.with_ui_runtime(|| use_global_state::<u32>().get()), 20);
}

#[test]
fn timers_pointer_hooks_and_cleanup_run_in_the_registration_scope() {
    use crate::time::{Duration, Instant};
    let log = Rc::new(RefCell::new(Vec::new()));
    let install = |v: &Viewport, n: u32| {
        v.with_ui_runtime(|| {
            global_state(|| n);
            ui::build_scope(|| {
                ui::render_component::<Probe, _>(|| {
                    let cleanup = log.clone();
                    ui::use_mount(move || {
                        cleanup
                            .borrow_mut()
                            .push(("mount", use_global_state::<u32>().get()));
                        move || {
                            cleanup
                                .borrow_mut()
                                .push(("cleanup", use_global_state::<u32>().get()))
                        }
                    });
                    let timer = log.clone();
                    ui::use_interval(true, Duration::from_secs(1), move || {
                        timer
                            .borrow_mut()
                            .push(("timer", use_global_state::<u32>().get()));
                    });
                    let pointer = log.clone();
                    ui::use_viewport_pointer_move(move |_| {
                        pointer
                            .borrow_mut()
                            .push(("move", use_global_state::<u32>().get()));
                    });
                })
            });
        })
    };
    let mut a = Viewport::new();
    let mut b = Viewport::new();
    install(&a, 1);
    install(&b, 2);
    a.set_pointer_position_viewport(2., 3.);
    a.dispatch_pointer_move_event();
    let now = Instant::now() + Duration::from_secs(3);
    a.with_ui_runtime(|| ui::run_due_timers(now));
    b.with_ui_runtime(|| drop(a));
    ui::run_due_timers(now + Duration::from_secs(3));
    b.set_pointer_position_viewport(1., 2.);
    b.dispatch_pointer_move_event();
    drop(b);
    assert_eq!(
        *log.borrow(),
        [
            ("mount", 1),
            ("mount", 2),
            ("move", 1),
            ("timer", 1),
            ("cleanup", 1),
            ("timer", 2),
            ("move", 2),
            ("cleanup", 2)
        ]
    );
    assert_eq!(ui::next_timer_deadline(), None);
}

#[test]
fn pending_host_binding_moves_only_its_updates_to_first_consumer() {
    let a = Viewport::new();
    let b = Viewport::new();
    let pending = ui::Binding::new(0_u32);
    let unrelated = ui::Binding::new(70_u32);
    pending.set(5);
    unrelated.set(71);
    let read = || ui::build_scope(|| pending.snapshot().get());
    // Adoption during build must leave the current snapshot intact.
    assert_eq!(a.with_ui_runtime(read), 0);
    assert!(a.with_ui_runtime(ui::peek_state_dirty).needs_rebuild());
    assert!(!b.with_ui_runtime(ui::peek_state_dirty).has_any());
    ui::flush_state_updates();
    assert_eq!(unrelated.get_committed(), 71);
    assert_eq!(pending.get_committed(), 0);
    pending.update(|n| *n += 2);
    assert_eq!(a.with_ui_runtime(read), 7);
    assert!(!b.with_ui_runtime(ui::peek_state_dirty).has_any());
}

#[test]
fn same_memo_and_global_type_have_independent_caches() {
    let a = Viewport::new();
    let b = Viewport::new();
    let build = |v: &Viewport, initial: u32| {
        v.with_ui_runtime(|| {
            ui::build_scope(|| {
                ui::render_memoized_component::<Probe, _>((), |_| {
                    RsxNode::text(global_state(|| initial).get().to_string())
                })
            })
        })
    };
    let first_a = build(&a, 1);
    let first_b = build(&b, 2);
    assert_eq!(first_a, RsxNode::text("1"));
    assert_eq!(first_b, RsxNode::text("2"));
    let a_state = a.with_ui_runtime(ui::use_global_state::<u32>);
    b.with_ui_runtime(|| a_state.set(3));
    assert_eq!(build(&a, 0), RsxNode::text("3"));
    assert!(RsxNode::ptr_eq(&first_b, &build(&b, 0)));
    drop(a);
    a_state.set(99);
    assert!(RsxNode::ptr_eq(&first_b, &build(&b, 0)));
}

#[test]
fn explicit_redraw_in_a_batch_wakes_only_the_selected_window() {
    let a = Viewport::new();
    let b = Viewport::new();
    let wakes_a = observe_wakes(&a);
    let wakes_b = observe_wakes(&b);
    let handle = a.with_ui_runtime(ui::use_viewport);
    a.with_ui_runtime(|| {
        ui::batch_state_updates(|| {
            handle.request_redraw();
            handle.request_redraw();
            assert_eq!(wakes_a.get(), 0);
        })
    });
    assert_eq!((wakes_a.get(), wakes_b.get()), (1, 0));
    assert_eq!(a.with_ui_runtime(ui::drain_viewport_actions).len(), 2);
    assert!(b.with_ui_runtime(ui::drain_viewport_actions).is_empty());
}

#[test]
fn explicit_handle_redraw_rebuilds_only_the_owning_app_once_per_frame() {
    let (mut a, builds_a) = probe(1);
    let (mut b, builds_b) = probe(2);
    let mut host = HeadlessBackend::default();
    a.render_frame(services(&mut host));
    b.render_frame(services(&mut host));
    let handle = a.with_ui_runtime(ui::use_viewport);
    b.with_ui_runtime(|| {
        handle.request_redraw();
        handle.request_redraw();
    });
    b.render_frame(services(&mut host));
    a.render_frame(services(&mut host));
    a.render_frame(services(&mut host));
    assert_eq!(*builds_a.borrow(), [1, 1]);
    assert_eq!(*builds_b.borrow(), [2]);
}

#[test]
fn collecting_one_windows_transition_requests_keeps_the_other_pending() {
    use crate::view::base_component::{
        mark_transition_requests_pending, take_transition_requests_pending,
        transition_requests_pending,
    };
    let a = Viewport::new();
    let b = Viewport::new();
    a.with_ui_runtime(mark_transition_requests_pending);
    assert!(!b.with_ui_runtime(transition_requests_pending));
    b.with_ui_runtime(mark_transition_requests_pending);
    assert!(b.with_ui_runtime(take_transition_requests_pending));
    assert!(a.with_ui_runtime(take_transition_requests_pending));
    assert!(!a.with_ui_runtime(transition_requests_pending));
}

#[test]
fn thread_pump_settles_unmounted_host_bindings_without_entering_a_viewport() {
    let pending = ui::Binding::new(1);
    pending.set(7);
    ui::run_due_timers(crate::time::Instant::now());
    assert_eq!(pending.get_committed(), 7);
}

#[test]
fn explicit_shared_binding_invalidates_the_other_windows_cached_tree() {
    struct Reader(ui::Binding<u32>, Rc<RefCell<Vec<u32>>>);
    impl App for Reader {
        fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
            let value = self.0.snapshot().get();
            self.1.borrow_mut().push(value);
            RsxNode::text(value.to_string())
        }
    }
    let mut a = Viewport::new();
    let mut b = Viewport::new();
    let value = ui::Binding::new(4);
    let (log_a, log_b) = (
        Rc::new(RefCell::new(Vec::new())),
        Rc::new(RefCell::new(Vec::new())),
    );
    a.set_app(Box::new(Reader(value.clone(), log_a.clone())));
    b.set_app(Box::new(Reader(value.clone(), log_b.clone())));
    let mut host = HeadlessBackend::default();
    a.render_frame(services(&mut host));
    b.render_frame(services(&mut host));
    let wakes = observe_wakes(&b);
    a.with_ui_runtime(|| ui::batch_state_updates(|| value.set(9)));
    assert_eq!(wakes.get(), 1);
    b.render_frame(services(&mut host));
    assert_eq!(*log_b.borrow(), [4, 9]);
    assert_eq!(*log_a.borrow(), [4]);
    a.render_frame(services(&mut host));
    assert_eq!(*log_a.borrow(), [4, 9]);
    drop(b);
    a.with_ui_runtime(|| ui::batch_state_updates(|| value.set(10)));
    assert_eq!(value.get_committed(), 10);
}
