//! What reaches the app from other threads, other apps and the user's wish to
//! close, and what it opens elsewhere.
use super::*;
use crate::platform::{FileHandle, RecordingPlatform};
use crate::style::{Layout, Length};
use crate::ui::{
    Binding, DataTransfer, DragLeaveEvent, DragOverEvent, DragPayload, DropEvent, PayloadKind,
    PayloadOffer, PointerDownEvent, UiSender, rsx, run_due_timers, ui_channel,
};
use crate::view::Element as Host;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{cell::RefCell, rc::Rc, sync::Arc};

type Log = Rc<RefCell<Vec<String>>>;

/// Two boxes of 50 by 50 side by side. The left one takes files as a copy.
struct Page {
    log: Log,
    count: Binding<u32>,
    unsaved: bool,
    sender: Rc<RefCell<Option<UiSender<u32>>>>,
}

impl App for Page {
    fn on_ready(&mut self, _: &mut AppContext<'_>) {
        let (log, count) = (self.log.clone(), self.count.clone());
        let sender = ui_channel(move |value: u32| {
            assert_ne!(value, 13, "the receiver fails");
            log.borrow_mut().push(format!("got {value}"));
            count.update(move |count| *count += value);
        });
        *self.sender.borrow_mut() = Some(sender);
    }
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let count = self.count.snapshot().get();
        self.log.borrow_mut().push(format!("build {count}"));
        let size = || (Length::px(50.), Length::px(50.));
        let (over, leave, dropped) = (self.log.clone(), self.log.clone(), self.log.clone());
        let ((w, h), (w2, h2)) = (size(), size());
        rsx! {
            <Host style={{ layout: Layout::flow().row() }}>
                <Host
                    style={{ width: w, height: h }}
                    on_drag_over={move |event: &mut DragOverEvent| {
                        let files = event.data.files().unwrap();
                        let names: Vec<_> = files.iter().map(FileHandle::name).collect();
                        over.borrow_mut().push(format!("over {}", names.join(" ")));
                        event.accept(crate::ui::DragEffect::Copy);
                    }}
                    on_drag_leave={move |_: &mut DragLeaveEvent| leave.borrow_mut().push("leave".into())}
                    on_drop={move |event: &mut DropEvent| {
                        let log = dropped.clone();
                        event.data.files().unwrap()[0].read(move |bytes| {
                            let text = bytes.map(|bytes| String::from_utf8(bytes).unwrap());
                            log.borrow_mut().push(format!("read {:?}", text.ok()));
                        });
                    }}
                />
                <Host style={{ width: w2, height: h2 }}/>
            </Host>
        }
    }
    fn should_close(&mut self, _: &mut AppContext<'_>) -> bool {
        self.count.set(100);
        !std::mem::take(&mut self.unsaved)
    }
}

struct Fixture {
    view: Viewport,
    log: Log,
    sender: UiSender<u32>,
    wakes: Arc<AtomicUsize>,
}

fn page() -> Fixture {
    let (log, sender) = (Log::default(), Rc::default());
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let mut view = Viewport::with_platform(RecordingPlatform {
        on_wake: Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })),
        ..Default::default()
    });
    view.set_size(200, 100);
    view.set_app(Box::new(Page {
        log: log.clone(),
        count: Binding::new(0),
        unsaved: true,
        sender: Rc::clone(&sender),
    }));
    view.render_frame();
    view.run_layout_pass();
    assert_eq!(log.take(), ["build 0"]);
    wakes.store(0, Ordering::Relaxed);
    let sender = sender.take().unwrap();
    Fixture {
        view,
        log,
        sender,
        wakes,
    }
}

#[test]
fn values_of_another_thread_arrive_in_order_as_one_update() {
    let mut page = page();
    let sender = page.sender.clone();
    let worker = std::thread::spawn(move || [1, 2, 3].map(|value| sender.send(value)));
    worker.join().unwrap();
    // The first of them wakes the host, which has not looked yet.
    assert_eq!(page.wakes.load(Ordering::Relaxed), 1);
    assert!(page.log.borrow().is_empty());
    run_due_timers(Instant::now());
    assert_eq!(page.log.take(), ["got 1", "got 2", "got 3"]);
    page.view.render_frame();
    assert_eq!(page.log.take(), ["build 6"]);

    // A frame brings them as well. A receiver that panics gets the next one.
    page.sender.send(13);
    page.sender.send(4);
    page.view.render_frame();
    assert_eq!(page.log.take(), ["got 4", "build 10"]);

    assert!(!page.sender.is_closed());
    drop(page.view);
    assert!(page.sender.is_closed());
    page.sender.send(5);
    run_due_timers(Instant::now());
    assert!(page.log.borrow().is_empty());
}

#[test]
fn the_app_may_refuse_to_close_and_show_why() {
    let mut page = page();
    assert!(!page.view.app_should_close());
    page.view.render_frame();
    assert_eq!(page.log.take(), ["build 100"]);
    assert!(page.view.app_should_close());
    assert!(Viewport::with_platform(RecordingPlatform::default()).app_should_close());
}

#[test]
fn only_harmless_urls_open() {
    let mut page = page();
    let good = [
        OpenTarget::Url("https://example.com".into()),
        OpenTarget::Url("mailto:someone@example.com".into()),
        OpenTarget::Reveal("/tmp/a".into()),
    ];
    for target in good.clone() {
        page.view.open(target);
    }
    for url in [
        "example.com",
        "C:\\a.exe",
        "FILE:///a",
        "javascript:alert(1)",
        " data:text/html,a",
        "-a:b",
    ] {
        page.view.open(OpenTarget::Url(url.into()));
    }
    page.view.flush_platform();
    let platform: &mut RecordingPlatform = page.view.platform_mut().unwrap();
    assert_eq!(platform.opened, good);
}

#[test]
fn files_of_another_app_reach_the_element_under_them() {
    let path = std::env::temp_dir().join(format!("rfgui-drop-{}.txt", std::process::id()));
    std::fs::write(&path, "content").unwrap();
    let mut page = page();
    let mut data = DataTransfer::with_items(vec![DragPayload::Files(vec![path.clone().into()])]);
    data.set_effect_allowed(DragEffect::All);
    let name = path.file_name().unwrap().to_str().unwrap();
    let mut send = |x: f32, drop: bool| {
        let (position, data) = ((x, 10.), data.clone());
        page.view.dispatch_app_incoming_drag(if drop {
            PlatformIncomingDrag::Drop { position, data }
        } else {
            PlatformIncomingDrag::Over { position, data }
        })
    };
    let over = format!("over {name}");
    assert_eq!(send(10., false), Some(DragEffect::Copy));
    assert_eq!(page.log.take(), [over.clone()]);
    assert_eq!(send(70., false), None);
    assert_eq!(page.log.take(), ["leave"]);
    assert_eq!(send(70., true), None);
    assert!(page.log.take().is_empty());

    assert_eq!(send(10., true), Some(DragEffect::Copy));
    // It is over: nothing is left to leave.
    (page.view).dispatch_app_incoming_drag(PlatformIncomingDrag::Leave);
    let started = Instant::now();
    while page.log.borrow().len() < 2 && started.elapsed().as_secs() < 10 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        run_due_timers(Instant::now());
    }
    let _ = std::fs::remove_file(&path);
    assert_eq!(page.log.take(), [over, "read Some(\"content\")".into()]);
}

/// A file and a picture, with the forms that somebody read.
struct Offer(Rc<RefCell<Vec<PayloadKind>>>);

impl PayloadOffer for Offer {
    fn has(&self, kind: PayloadKind) -> bool {
        matches!(kind, PayloadKind::Files | PayloadKind::Image)
    }
    fn read(&self, kind: PayloadKind) -> Option<DragPayload> {
        self.0.borrow_mut().push(kind);
        (kind == PayloadKind::Files)
            .then(|| DragPayload::Files(vec![std::path::PathBuf::from("/tmp/a").into()]))
    }
}

#[test]
fn another_app_is_only_asked_for_what_somebody_reads() {
    let mut page = page();
    let reads = Rc::default();
    let mut data = DataTransfer::with_offer(Offer(Rc::clone(&reads)));
    assert!(data.has(PayloadKind::Image) && !data.has(PayloadKind::Text));
    let position = (10., 10.);
    for (allowed, effect) in [
        (DragEffect::Move, None),
        (DragEffect::All, Some(DragEffect::Copy)),
    ] {
        data.set_effect_allowed(allowed);
        let data = data.clone();
        let over = PlatformIncomingDrag::Over { position, data };
        assert_eq!(page.view.dispatch_app_incoming_drag(over), effect);
    }
    assert_eq!(reads.take(), [PayloadKind::Files]);

    let kept = data.clone();
    (page.view).dispatch_app_incoming_drag(PlatformIncomingDrag::Drop { position, data });
    // The other app is no longer there to answer.
    assert!(kept.image().is_none() && reads.take().is_empty());
    assert_eq!(kept.files().map(|files| files.len()), Some(1));
}

/// Two boxes of 50 by 50 side by side: a title bar and a button.
struct Main {
    log: Log,
}

impl App for Main {
    fn build(&mut self, _: &mut AppContext<'_>) -> RsxNode {
        let (cancel, click) = (self.log.clone(), self.log.clone());
        let size = || (Length::px(50.), Length::px(50.));
        let ((w, h), (w2, h2)) = (size(), size());
        rsx! {
            <Host style={{ layout: Layout::flow().row() }}>
                <Host
                    style={{ width: w, height: h }}
                    on_pointer_down={|event: &mut PointerDownEvent| {
                        event.viewport.window_command(WindowCommand::StartMove);
                    }}
                    on_pointer_cancel={move |_: &mut crate::ui::PointerCancelEvent| {
                        cancel.borrow_mut().push("cancel".into());
                    }}
                />
                <Host
                    style={{ width: w2, height: h2 }}
                    on_click={move |event: &mut ClickEvent| {
                        let mut viewport = event.meta.viewport();
                        let config = AppConfig { title: "Second".into(), ..Default::default() };
                        viewport.open_window(Main { log: Log::default() }, config);
                        let log = click.clone();
                        viewport.with_platform(move |platform: &mut RecordingPlatform| {
                            let title = &platform.windows[0].config.title;
                            log.borrow_mut().push(format!("opened {title}"));
                        });
                        viewport.with_platform(|_: &mut crate::platform::HeadlessBackend| panic!());
                    }}
                />
            </Host>
        }
    }

    fn on_launch(&mut self, launch: &Launch, ctx: &mut AppContext<'_>) {
        let app = Main {
            log: self.log.clone(),
        };
        let config = AppConfig {
            title: launch.args[0].to_string_lossy().into(),
            ..Default::default()
        };
        ctx.viewport.open_window(app, config);
    }
}

#[test]
fn handlers_reach_the_windows_of_the_system() {
    use PlatformPointerEventKind as Kind;
    let log = Log::default();
    let mut view = Viewport::with_platform(RecordingPlatform::default());
    view.set_size(200, 100);
    view.set_app(Box::new(Main { log: log.clone() }));
    view.render_frame();
    view.run_layout_pass();
    let mut press = |x: f32| {
        for kind in [
            Kind::Move { x, y: 10. },
            Kind::Down(PointerButton::Left),
            Kind::Up(PointerButton::Left),
        ] {
            view.dispatch_app_pointer(&PlatformPointerEvent {
                kind,
                pointer_id: 0,
                pointer_type: PointerType::Mouse,
                pressure: 0.,
            });
        }
        assert_eq!(view.pressed_pointer_buttons().count(), 0);
    };
    // The system may still report the release of a press that it took over.
    press(10.);
    assert_eq!(log.take(), ["cancel"]);
    press(60.);
    assert_eq!(log.take(), ["opened Second"]);
    view.dispatch_app_launch(&Launch {
        args: vec!["Third".into()],
        ..Default::default()
    });
    let platform: &mut RecordingPlatform = view.platform_mut().unwrap();
    assert_eq!(platform.window, [WindowCommand::StartMove]);
    let titles: Vec<_> = (platform.windows.iter())
        .map(|window| window.config.title.as_str())
        .collect();
    assert_eq!(titles, ["Second", "Third"]);
}
