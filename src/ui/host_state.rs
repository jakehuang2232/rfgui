//! What the system and the window of a viewport are like now, as components
//! read it with [`use_platform`] and [`use_viewport`](super::use_viewport).
use super::state::{RuntimeId, Watched, current_build_depth};
use crate::app::WindowMode;
use crate::platform::{ContextMenuRequest, PlatformInfo, Screen};
use crate::ui::{DefaultShortcut, Menu};
use std::cell::{Cell, RefCell};

/// A value the viewport keeps. Renders that read it run again once it changes.
pub(crate) struct Observed<T> {
    now: RefCell<T>,
    /// Counts the changes that a render has to see.
    changes: Watched<u64>,
    count: Cell<u64>,
    /// Whether a render read the value since it last changed. Without one, a
    /// change such as a window resize builds nothing.
    read: Cell<bool>,
}

impl<T: Clone + PartialEq> Observed<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            now: RefCell::new(value),
            changes: Watched::new(0),
            count: Cell::new(0),
            read: Cell::new(false),
        }
    }

    pub(crate) fn get(&self) -> T {
        if current_build_depth() != 0 {
            self.read.set(true);
            self.changes.watch();
        }
        self.now.borrow().clone()
    }

    /// For the render that is about to read it: no other has to run again.
    pub(crate) fn assume(&self, value: T) {
        self.now.replace(value);
    }

    /// Whether this is another value than before.
    pub(crate) fn set(&self, value: T) -> bool {
        if *self.now.borrow() == value {
            return false;
        }
        self.now.replace(value);
        if self.read.take() {
            self.count.set(self.count.get() + 1);
            self.changes.set(self.count.get());
        }
        true
    }
}

pub(crate) struct HostState {
    pub platform: Observed<PlatformInfo>,
    /// In logical pixels.
    pub size: Observed<(f32, f32)>,
    pub scale_factor: Observed<f32>,
    pub focused: Observed<bool>,
    pub window_mode: Observed<WindowMode>,
    pub screen: Observed<Option<Screen>>,
    /// The keys to show for commands.
    pub keys: Observed<DefaultShortcut>,
    pub menu_bar: Observed<ShownMenu>,
    /// The one that the engine draws, while it is open.
    pub context_menu: Observed<Option<OpenContextMenu>>,
    pub autoscroll: Observed<Option<AutoscrollMark>>,
}

#[derive(Clone)]
pub(crate) struct OpenContextMenu {
    /// Tells it from the one that was open before.
    pub id: u64,
    pub request: ContextMenuRequest,
}

impl PartialEq for OpenContextMenu {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// Where the middle button scrolls from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AutoscrollMark {
    pub position: (f32, f32),
    /// Those that scroll, x first.
    pub axes: [bool; 2],
}

/// Handlers are new in each build, and do not make it another menu.
#[derive(Clone, Default)]
pub(crate) struct ShownMenu(pub Menu);

impl PartialEq for ShownMenu {
    fn eq(&self, other: &Self) -> bool {
        self.0.looks_like(&other.0)
    }
}

impl Default for HostState {
    /// As a new viewport is.
    fn default() -> Self {
        Self {
            platform: Observed::new(PlatformInfo::default()),
            size: Observed::new((1., 1.)),
            scale_factor: Observed::new(1.),
            focused: Observed::new(true),
            window_mode: Observed::new(WindowMode::default()),
            screen: Observed::new(None),
            keys: Observed::new(DefaultShortcut::default()),
            menu_bar: Observed::new(ShownMenu::default()),
            context_menu: Observed::new(None),
            autoscroll: Observed::new(None),
        }
    }
}

/// The settings of the system the viewport runs on.
///
/// A component that calls this renders again when any of them changes. It only
/// gets to read them; what the engine asks of the system goes through
/// [`Platform`](crate::platform::Platform).
///
/// ```ignore
/// let dark = use_platform().theme == WindowTheme::Dark;
/// ```
pub fn use_platform() -> PlatformInfo {
    RuntimeId::current().host_state(|host| host.platform.get())
}
