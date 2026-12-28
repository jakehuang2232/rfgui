//! Main-thread native regression. Real surfaces and redraws, scripted winit inputs.
use super::*;
use rfgui::time::{Duration, Instant};
use rfgui::view::{NodeKey, Viewport};
use rfgui_platform::winit_runner::WindowGroup;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalPosition,
    event::{DeviceId, ElementState, MouseButton, Touch, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

pub(super) fn run(
    apps: [(Box<dyn App>, AppConfig); 2],
    shutdowns: [Rc<Cell<usize>>; 2],
    routing_only: bool,
) {
    let event_loop = EventLoop::new().unwrap();
    let mut check = Check {
        windows: WindowGroup::new(&event_loop, apps),
        shutdowns,
        deadline: Instant::now() + Duration::from_secs(8),
        phase: 0,
        routing_only,
        before: [0; 2],
    };
    event_loop.run_app(&mut check).unwrap();
    assert_eq!(check.phase, 4, "incomplete two-window run");
    assert!(check.shutdowns.iter().all(|n| n.get() == 1));
    println!(
        "two-window verification passed ({})",
        if routing_only {
            "routing only"
        } else {
            "routing and presentation"
        }
    );
}

struct Check {
    windows: WindowGroup,
    shutdowns: [Rc<Cell<usize>>; 2],
    deadline: Instant,
    phase: u8,
    routing_only: bool,
    before: [u64; 2],
}

impl Check {
    fn view<R>(&self, id: WindowId, look: impl FnOnce(&mut Viewport) -> R) -> R {
        let (_, host) = (self.windows.windows())
            .find(|(window, _)| window.id() == id)
            .unwrap();
        host.with_viewport(look).unwrap()
    }

    fn focused(&self, id: WindowId) -> Option<NodeKey> {
        self.view(id, |view| view.focused_node_id())
    }

    fn logical_focus(&self, id: WindowId) -> Option<NodeKey> {
        self.view(id, |view| view.logical_focus_node_id())
    }

    fn count(&self, id: WindowId) -> usize {
        self.view(id, |view| {
            view.with_ui_runtime(|| rfgui::ui::use_global_state::<usize>().get())
        })
    }

    fn ids(&self) -> Vec<WindowId> {
        self.windows
            .windows()
            .map(|(window, _)| window.id())
            .collect()
    }

    fn activate(&mut self, loop_: &ActiveEventLoop, id: WindowId) {
        // Inject the same activation boundary as an OS click. The remote
        // window server can leave both test windows inactive.
        for other in self.ids().into_iter().filter(|other| *other != id) {
            self.windows
                .window_event(loop_, other, WindowEvent::Focused(false));
        }
        self.windows
            .window_event(loop_, id, WindowEvent::Focused(true));
        for window in self.ids() {
            assert_eq!(
                self.view(window, |view| view.has_host_focus()),
                window == id
            );
        }
    }

    fn click(&mut self, loop_: &ActiveEventLoop, id: WindowId, index: usize) {
        self.activate(loop_, id);
        let position = self.view(id, |view| {
            let arena = view.node_arena();
            let target = arena.children_of(arena.roots()[0])[index];
            let bounds = arena.get(target).unwrap().element.box_model_snapshot();
            let position =
                LogicalPosition::new(bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.);
            assert!(position.y > 0. && position.y < view.logical_size().1);
            position.to_physical::<f64>(view.scale_factor().into())
        });
        let device_id = DeviceId::dummy();
        // Exercise the same runner and hit testing after a surface restart.
        // A cancelled tap and its late release must have no effect.
        if self.phase == 2 {
            for (contact, phase) in [
                (70, TouchPhase::Started),
                (70, TouchPhase::Cancelled),
                (70, TouchPhase::Ended),
                (71, TouchPhase::Started),
                (71, TouchPhase::Ended),
            ] {
                self.windows.window_event(
                    loop_,
                    id,
                    WindowEvent::Touch(Touch {
                        device_id,
                        phase,
                        location: position,
                        force: None,
                        id: contact,
                    }),
                );
            }
            return;
        }
        self.windows.window_event(
            loop_,
            id,
            WindowEvent::CursorMoved {
                device_id,
                position,
            },
        );
        for state in [ElementState::Pressed, ElementState::Released] {
            self.windows.window_event(
                loop_,
                id,
                WindowEvent::MouseInput {
                    device_id,
                    state,
                    button: MouseButton::Left,
                },
            );
        }
    }

    fn advance(&mut self, loop_: &ActiveEventLoop) {
        let mut views = Vec::new();
        for (window, _) in self.windows.windows() {
            let (submits, presents, aborts) =
                self.view(window.id(), |view| view.renderer_performance_sample().2);
            if presents == 0 && (!self.routing_only || aborts == 0) {
                return;
            }
            assert_eq!(submits, presents);
            views.push((
                self.count(window.id()),
                window.id(),
                window.scale_factor(),
                presents,
            ));
        }
        views.sort_by_key(|view| view.0);
        let counts: Vec<_> = views.iter().map(|v| v.0).collect();
        match self.phase {
            0 => {
                assert_eq!(counts, [0, 100]);
                self.before = [views[0].3, views[1].3];
                self.click(loop_, views[0].1, 0);
            }
            1 => {
                assert_eq!(counts, [1, 100]);
                if !self.routing_only && views[0].3 <= self.before[0] {
                    return;
                }
                assert_eq!(views[1].3, self.before[1], "idle B submitted for A");
                let (a, b) = (views[0].1, views[1].1);
                let target = self.view(a, |view| {
                    let arena = view.node_arena();
                    arena.children_of(arena.roots()[0])[0]
                });
                assert_eq!(self.focused(a), Some(target));
                self.activate(loop_, b);
                assert_eq!(self.logical_focus(a), Some(target));
                assert_eq!(self.focused(a), None);
                assert_eq!(self.logical_focus(b), None);
                self.activate(loop_, a);
                assert_eq!(self.focused(a), Some(target));
                for _ in 0..2 {
                    self.windows.suspended(loop_);
                    for window in self.ids() {
                        self.view(window, |view| {
                            assert!(!view.has_surface() && !view.has_host_focus());
                        });
                    }
                }
                assert_eq!(self.logical_focus(a), Some(target));
                for _ in 0..2 {
                    self.windows.resumed(loop_);
                }
                assert!(
                    (self.ids().into_iter()).all(|id| self.view(id, |view| view.has_surface()))
                );
                assert_eq!((self.count(a), self.count(b)), (1, 100));
                self.activate(loop_, a);
                assert_eq!(self.focused(a), Some(target));
                self.click(loop_, a, 1);
            }
            2 => {
                assert_eq!(counts, [100]);
                assert_eq!(self.shutdowns[0].get(), 1);
                assert_eq!(self.shutdowns[1].get(), 0);
                self.before[1] = views[0].3;
                self.click(loop_, views[0].1, 0);
            }
            3 => {
                assert_eq!(counts, [101]);
                if !self.routing_only && views[0].3 <= self.before[1] {
                    return;
                }
                self.windows
                    .window_event(loop_, views[0].1, WindowEvent::CloseRequested);
            }
            _ => return,
        }
        println!("phase={} windows={views:?}", self.phase);
        self.phase += 1;
    }
}

impl ApplicationHandler for Check {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.windows.resumed(event_loop);
        for (i, (window, _)) in self.windows.windows().enumerate() {
            window.set_outer_position(LogicalPosition::new(80. + 340. * i as f64, 110.));
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.windows.window_event(event_loop, id, event);
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.windows.about_to_wait(event_loop);
        if Instant::now() >= self.deadline {
            for (window, _) in self.windows.windows() {
                let (acquires, counts) = self.view(window.id(), |view| {
                    (
                        view.frame_acquisition_count_for_test(),
                        view.renderer_performance_sample().2,
                    )
                });
                eprintln!(
                    "phase={} window={:?} visible={:?} acquires={acquires} (submits, presents, aborts)={counts:?}",
                    self.phase,
                    window.id(),
                    window.is_visible(),
                );
            }
            event_loop.exit();
            return;
        }
        self.advance(event_loop);
        event_loop.set_control_flow(ControlFlow::WaitUntil(
            Instant::now() + Duration::from_millis(15),
        ));
    }
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.windows.exiting(event_loop);
    }
}
