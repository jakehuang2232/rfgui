use super::*;
use std::sync::atomic::AtomicUsize;

#[test]
fn worker_wakes_each_reader_once_and_draining_does_not_cancel_render() {
    let a = ResourceRedraw::default();
    let b = ResourceRedraw::default();
    let other = ResourceRedraw::default();
    let counts = Arc::new([AtomicUsize::new(0), AtomicUsize::new(0)]);
    let mut readers = Readers::default();
    for (index, view) in [&a, &b].into_iter().enumerate() {
        let counts = counts.clone();
        view.set_callback(move || {
            counts[index].fetch_add(1, Ordering::Relaxed);
        });
        let (_scope, _) = view.begin_frame();
        readers.subscribe();
        readers.subscribe();
    }
    std::thread::spawn(move || readers.notify()).join().unwrap();
    assert!(a.take_request());
    assert!(!a.take_request());
    assert!(a.begin_frame().1);
    assert!(!a.begin_frame().1);
    assert!(b.requested());
    assert!(b.begin_frame().1);
    assert!(!b.take_request());
    assert!(!other.begin_frame().1);
    assert!(counts.iter().all(|n| n.load(Ordering::Relaxed) == 1));
}

#[test]
fn replacing_a_scene_or_dropping_a_reader_does_not_wake_it() {
    let a = ResourceRedraw::default();
    let b = ResourceRedraw::default();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    b.set_callback(move || {
        observed.fetch_add(1, Ordering::Relaxed);
    });
    let mut readers = Readers::default();
    {
        let (_a, _) = a.begin_frame();
        let (_b, _) = b.begin_frame();
        readers.subscribe();
    }
    {
        let (_a, _) = a.begin_frame();
        readers.subscribe();
    }
    drop(b);
    drop(a.begin_frame());
    readers.notify();
    assert!(!a.requested());
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[cfg(panic = "unwind")]
#[test]
fn one_host_callback_panicking_does_not_starve_the_other_reader() {
    let a = ResourceRedraw::default();
    let b = ResourceRedraw::default();
    a.set_callback(|| panic!("host failed"));
    let mut readers = Readers::default();
    for view in [&a, &b] {
        let (_scope, _) = view.begin_frame();
        readers.subscribe();
    }
    readers.notify();
    assert!(a.requested() && b.requested());
}

#[test]
fn completion_during_nested_freeze_returns_to_the_right_reader() {
    let a = ResourceRedraw::default();
    let b = ResourceRedraw::default();
    let mut inner = Readers::default();
    let mut outer = Readers::default();
    let (_a, _) = a.begin_frame();
    {
        let (_b, _) = b.begin_frame();
        inner.subscribe();
    }
    outer.subscribe();
    outer.notify();
    assert!(a.requested());
    assert!(!b.requested());
    inner.notify();
    assert!(b.requested());
}
