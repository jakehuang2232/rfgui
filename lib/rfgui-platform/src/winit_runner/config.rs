//! What a window can be told before it opens.
use rfgui::app::{AppConfig, WindowIcon, WindowMode, WindowRelation};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Fullscreen, Icon, Window, WindowAttributes, WindowButtons, WindowLevel};

#[cfg(windows)]
#[path = "config/windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "config/unix.rs"]
mod system;
#[cfg(windows)]
pub use system::{Backdrop, Corners, WindowConfigWindows};
#[cfg(not(windows))]
pub use system::{WindowConfigUnix, X11WindowType};

pub(super) fn attributes(
    event_loop: &ActiveEventLoop,
    config: &crate::NativeConfig,
    owner: Option<&Window>,
) -> WindowAttributes {
    let app = &config.app;
    let size = |(width, height): (u32, u32)| LogicalSize::new(width, height);
    let mut attributes = Window::default_attributes()
        .with_visible(!cfg!(feature = "accessibility"))
        .with_title(&app.title)
        .with_transparent(app.transparent)
        .with_inner_size(size(app.initial_size))
        .with_resizable(app.resizable)
        .with_decorations(app.decorations)
        .with_maximized(app.mode == WindowMode::Maximized)
        .with_window_icon(app.icon.as_ref().and_then(icon));
    if app.mode == WindowMode::Fullscreen {
        attributes = attributes.with_fullscreen(Some(Fullscreen::Borderless(None)));
    }
    if app.always_on_top {
        attributes = attributes.with_window_level(WindowLevel::AlwaysOnTop);
    }
    if let Some(smallest) = app.min_size {
        attributes = attributes.with_min_inner_size(size(smallest));
    }
    if let Some(largest) = app.max_size {
        attributes = attributes.with_max_inner_size(size(largest));
    }
    if app.relation != WindowRelation::Independent {
        attributes = attributes.with_enabled_buttons(!WindowButtons::MINIMIZE);
    }
    if let Some(position) = app.position {
        let (x, y) = super::screens::plane_of(event_loop).to_physical(position);
        attributes = attributes.with_position(PhysicalPosition::new(x, y));
    } else if let Some(place) = owner.and_then(|owner| centered(app, owner)) {
        attributes = attributes.with_position(place);
    }
    system::extend(attributes, config, owner)
}

/// `None` on Wayland, which decides itself.
fn centered(app: &AppConfig, owner: &Window) -> Option<PhysicalPosition<i32>> {
    let corner = owner.outer_position().ok()?;
    let outer = owner.outer_size();
    let (width, height) = app.initial_size;
    let own = LogicalSize::new(width, height).to_physical::<u32>(owner.scale_factor());
    let area = crate::winit_screens::Area {
        x: corner.x,
        y: corner.y,
        width: outer.width,
        height: outer.height,
    };
    let (x, y) = area.centered((own.width, own.height));
    Some(PhysicalPosition::new(x, y))
}

fn icon(icon: &WindowIcon) -> Option<Icon> {
    let (width, height) = icon.size();
    Icon::from_rgba(icon.rgba().to_vec(), width, height).ok()
}
