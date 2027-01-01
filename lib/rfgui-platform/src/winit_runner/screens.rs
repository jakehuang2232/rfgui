//! The screens of the system, as winit lists them.
use crate::screen_plane::{Area, Plane};
use rfgui::platform::Screen;
use winit::event_loop::ActiveEventLoop;
use winit::monitor::MonitorHandle;
use winit::window::Window;

fn area(monitor: &MonitorHandle) -> Area {
    let (corner, size) = (monitor.position(), monitor.size());
    Area {
        x: corner.x,
        y: corner.y,
        width: size.width,
        height: size.height,
    }
}

/// winit does not tell what panels and docks take.
pub(super) fn work_area(monitor: &MonitorHandle) -> Area {
    area(monitor)
}

fn main_first(
    main: Option<MonitorHandle>,
    all: impl Iterator<Item = MonitorHandle>,
) -> Vec<MonitorHandle> {
    let mut monitors: Vec<_> = all.collect();
    monitors.sort_by_key(|monitor| main.as_ref() != Some(monitor));
    monitors
}

fn plane(monitors: &[MonitorHandle]) -> Plane {
    Plane::new((monitors.iter()).map(|monitor| (area(monitor), monitor.scale_factor())))
}

/// To place a window that does not exist yet.
pub(super) fn plane_of(event_loop: &ActiveEventLoop) -> Plane {
    let main = event_loop.primary_monitor();
    plane(&main_first(main, event_loop.available_monitors()))
}

/// winit needs a window to tell.
pub(crate) fn under_pointer() -> Option<Screen> {
    None
}

/// The last is the place in the list of the one that has the window.
pub(super) fn read(window: &Window) -> (Plane, Vec<Screen>, Option<usize>) {
    let monitors = main_first(window.primary_monitor(), window.available_monitors());
    let plane = plane(&monitors);
    let screens = monitors.iter().map(|monitor| {
        let own = area(monitor);
        let mut screen = Screen::default();
        screen.name = monitor.name().unwrap_or_default();
        screen.frame = plane.part(own, own);
        screen.work_area = plane.part(own, work_area(monitor));
        screen.scale_factor = monitor.scale_factor() as f32;
        screen
    });
    let screens = screens.collect();
    let own = window.current_monitor();
    let own = (monitors.iter()).position(|monitor| own.as_ref() == Some(monitor));
    (plane, screens, own)
}
