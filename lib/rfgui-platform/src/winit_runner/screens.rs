//! The screens of the system, as winit lists them.
use crate::winit_screens::{Area, Plane};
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

/// Without the task bar.
#[cfg(windows)]
pub(super) fn work_area(monitor: &MonitorHandle) -> Area {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    use winit::platform::windows::MonitorHandleExtWindows;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure tells its size.
    if unsafe { GetMonitorInfoW(monitor.hmonitor() as _, &mut info) } == 0 {
        return area(monitor);
    }
    let work = info.rcWork;
    Area {
        x: work.left,
        y: work.top,
        width: (work.right - work.left) as u32,
        height: (work.bottom - work.top) as u32,
    }
}

/// winit does not tell what panels and docks take.
#[cfg(not(windows))]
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

pub(super) fn read(window: &Window) -> (Plane, Vec<Screen>) {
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
    (plane, screens)
}
