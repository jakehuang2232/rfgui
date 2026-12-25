use super::*;
use std::rc::Rc;

struct Host {
    queue: Rc<EventQueue>,
    log: Rc<RefCell<Vec<String>>>,
}

impl WindowHost for Host {
    fn event(&mut self, event: HostEvent) {
        let nested = matches!(event, HostEvent::Focused(true));
        self.log.borrow_mut().push(format!("{event:?}"));
        if nested {
            // AppKit calls back while the host runs.
            self.queue.push(HostEvent::PointerLeft);
            self.log.borrow_mut().push("handled".into());
        }
    }

    fn flush(&mut self) {}
    fn render(&mut self) {
        self.log.borrow_mut().push("render".into());
    }

    fn menu_item_enabled(&self, _: MenuTarget) -> bool {
        true
    }

    fn should_close(&mut self) -> bool {
        true
    }

    fn shutdown(&mut self) {
        self.log.borrow_mut().push("shutdown".into());
    }
}

fn connected() -> (Rc<EventQueue>, Rc<RefCell<Vec<String>>>) {
    let queue = Rc::new(EventQueue::default());
    let log = Rc::new(RefCell::default());
    queue.connect(Box::new(Host {
        queue: queue.clone(),
        log: log.clone(),
    }));
    (queue, log)
}

#[test]
fn a_callback_during_an_event_waits_for_that_event() {
    let (queue, log) = connected();
    queue.push(HostEvent::Focused(true));
    assert_eq!(*log.borrow(), ["Focused(true)", "handled", "PointerLeft"]);
}

#[test]
fn held_events_arrive_together_after_the_outer_callback() {
    let (queue, log) = connected();
    let outer = queue.hold();
    drop(queue.hold());
    queue.push(HostEvent::ImeEnabled);
    queue.push(HostEvent::ImeDisabled);
    assert!(log.borrow().is_empty());
    drop(outer);
    assert_eq!(*log.borrow(), ["ImeEnabled", "ImeDisabled"]);
}

#[test]
fn a_hidden_window_keeps_its_redraw_request() {
    let (queue, log) = connected();
    queue.push(HostEvent::Occluded(true));
    queue.request_redraw();
    queue.render_if_needed();
    assert!(!log.borrow().contains(&"render".to_string()));
    queue.push(HostEvent::Occluded(false));
    queue.render_if_needed();
    queue.render_if_needed();
    assert_eq!(
        log.borrow().iter().filter(|line| *line == "render").count(),
        1
    );
}

#[test]
fn closing_shuts_the_host_down_once() {
    let (queue, log) = connected();
    queue.request_close();
    assert!(queue.shutdown());
    assert!(queue.shutdown());
    assert_eq!(*log.borrow(), ["shutdown"]);
}
