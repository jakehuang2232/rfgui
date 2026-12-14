use super::*;

#[test]
fn deadlines_rearm_cancel_and_drop_without_catchup_callbacks() {
    let timers = Rc::new(Timers::default());
    let now = Instant::now();
    let count = Rc::new(Cell::new(0));
    let fired = count.clone();
    let timer = timers.register(move || fired.set(fired.get() + 1));
    timer.schedule(now, None);
    timers.run_due(now);
    timers.run_due(now);
    assert_eq!(count.get(), 1);
    assert_eq!(timers.next_deadline(), None);
    let interval = Duration::from_millis(10);
    timer.schedule(now, Some(interval));
    let late = now + Duration::from_secs(1);
    timers.run_due(late);
    assert_eq!(count.get(), 2);
    assert_eq!(timers.next_deadline(), Some(late + interval));
    timer.cancel();
    timers.run_due(late + interval);
    assert_eq!(count.get(), 2);
    timer.schedule(now, None);
    drop(timer);
    assert_eq!(timers.next_deadline(), None);
    timers.run_due(late);
    assert_eq!(count.get(), 2);
}

#[test]
fn callbacks_can_drop_or_rearm_other_due_registrations() {
    let timers = Rc::new(Timers::default());
    let now = Instant::now();
    let other = Rc::new(RefCell::new(None::<Timer>));
    let slot = other.clone();
    let first = timers.register(move || {
        slot.borrow_mut().take();
    });
    let second = timers.register(|| panic!("dropped owner must not fire from the due snapshot"));
    first.schedule(now, None);
    second.schedule(now, None);
    other.replace(Some(second));
    timers.run_due(now);
    assert_eq!(timers.next_deadline(), None);

    let other = Rc::new(RefCell::new(None::<Timer>));
    let slot = other.clone();
    let future = now + Duration::from_secs(1);
    let first = timers.register(move || slot.borrow().as_ref().unwrap().schedule(future, None));
    let count = Rc::new(Cell::new(0));
    let fired = count.clone();
    let second = timers.register(move || fired.set(fired.get() + 1));
    first.schedule(now, None);
    second.schedule(now, None);
    other.replace(Some(second));
    timers.run_due(now);
    assert_eq!(count.get(), 0);
    timers.run_due(future);
    assert_eq!(count.get(), 1);
}

#[test]
fn recursive_dispatch_does_not_repeat_a_callback() {
    let timers = Rc::new(Timers::default());
    let now = Instant::now();
    let count = Rc::new(Cell::new(0));
    let fired = count.clone();
    let nested = timers.clone();
    let timer = timers.register(move || {
        fired.set(fired.get() + 1);
        nested.run_due(now);
    });
    timer.schedule(now, Some(Duration::ZERO));
    let other_count = Rc::new(Cell::new(0));
    let fired = other_count.clone();
    let other = timers.register(move || fired.set(fired.get() + 1));
    other.schedule(now, Some(Duration::ZERO));
    timers.run_due(now);
    assert_eq!(count.get(), 1);
    assert_eq!(other_count.get(), 1);
}
