//! The message loop that drives every window.
//!
//! Windows runs loops of its own while the user moves or resizes a window,
//! while a menu is open and while something is dragged to another app. It hands
//! out our messages there too, so a timer keeps the windows alive meanwhile.
use super::host;
use super::window::NativeWindow;
use super::{drag, menu};
use crate::exit::Exit;
use crate::instance::Starts;
use rfgui::host::{WindowHost, WindowInput, Windows, guard, has_panicked, resume_panic};
use rfgui::platform::{ContextMenuRequest, PendingDrag};
use rfgui::time::{Duration, Instant};
use rfgui::ui::next_timer_deadline;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, KillTimer, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW,
    PostQuitMessage, QS_ALLINPUT, RegisterClassExW, SetTimer, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_QUIT, WM_TIMER, WNDCLASSEXW,
};
use windows_core::{PCWSTR, w};

/// Something wants the attention of the loop.
const WAKE: u32 = WM_APP;
const TICK: usize = 1;
/// In milliseconds. Windows does not count much finer.
const TICK_INTERVAL: u32 = 10;
/// How long messages may keep the windows from drawing.
const LONGEST_BATCH: Duration = Duration::from_millis(8);

/// The window that takes [`WAKE`], from any thread.
static RECEIVER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// A `WAKE` is on its way, and more would only fill the queue.
static AWAKE: AtomicBool = AtomicBool::new(false);

/// These only return once the user is done.
pub(super) enum Modal {
    Menu(Rc<NativeWindow>, ContextMenuRequest),
    Drag(Rc<NativeWindow>, PendingDrag),
}

struct Loop {
    receiver: HWND,
    starts: Starts,
    windows: Windows<Rc<NativeWindow>>,
    modals: RefCell<VecDeque<Modal>>,
    /// The last window with focus.
    front: RefCell<Option<Rc<WindowHost>>>,
    /// The app wants to quit, and maybe start again.
    quit: Cell<Option<bool>>,
    restart: Cell<bool>,
    in_turn: Cell<bool>,
    is_ticking: Cell<bool>,
    is_over: Cell<bool>,
    /// The apps agreed to the end of the session.
    may_end: Cell<bool>,
    exit: RefCell<Option<Exit>>,
}

thread_local! {
    static LOOP: RefCell<Option<Rc<Loop>>> = const { RefCell::new(None) };
}

fn current() -> Option<Rc<Loop>> {
    LOOP.with_borrow(Clone::clone)
}

/// Any thread may call this.
pub(super) fn wake() {
    let receiver = RECEIVER.load(Ordering::Acquire);
    if receiver.is_null() || AWAKE.swap(true, Ordering::AcqRel) {
        return;
    }
    // SAFETY: a window that is gone only makes the call fail.
    let sent = unsafe { PostMessageW(Some(HWND(receiver)), WAKE, WPARAM(0), LPARAM(0)) };
    if sent.is_err() {
        AWAKE.store(false, Ordering::Release);
    }
}

/// Call it before Windows may run a loop of its own.
pub(super) fn enter_modal() {
    let Some(state) = current() else { return };
    if !state.is_ticking.replace(true) {
        // SAFETY: the receiver belongs to this thread.
        unsafe { SetTimer(Some(state.receiver), TICK, TICK_INTERVAL, None) };
    }
}

/// Run it once the event is over that asks for it.
pub(super) fn request_modal(modal: Modal) {
    let Some(state) = current() else { return };
    let mut modals = state.modals.borrow_mut();
    // Only the last menu that an app asks for matters.
    if matches!(modal, Modal::Menu(..)) {
        modals.retain(|waiting| !matches!(waiting, Modal::Menu(..)));
    }
    modals.push_back(modal);
}

pub(super) fn has_waiting_menu() -> bool {
    current().is_some_and(|state| {
        let modals = state.modals.borrow();
        modals.iter().any(|modal| matches!(modal, Modal::Menu(..)))
    })
}

pub(super) fn request_quit(restart: bool) {
    if let Some(state) = current() {
        state.quit.set(Some(restart));
    }
}

pub(super) fn set_front(host: &Rc<WindowHost>) {
    if let Some(state) = current() {
        *state.front.borrow_mut() = Some(host.clone());
    }
}

/// Close the window if no app speaks against it.
pub(super) fn ask_to_close(host: &Rc<WindowHost>) {
    let stays = host.ask_to_close();
    if let Some(stays) = stays.and_then(|host| current()?.windows.get(&host)) {
        stays.bring_forward();
    }
}

/// The user logs out or shuts down. Windows asks every window, but the apps
/// answer for all of them at once.
pub(super) fn may_end_session() -> bool {
    let Some(state) = current() else { return true };
    if state.may_end.get() {
        return true;
    }
    match state.windows.ask_to_quit() {
        Some(stays) => {
            stays.bring_forward();
            false
        }
        None => {
            state.may_end.set(true);
            true
        }
    }
}

/// The answer to all that were asked. Windows ends the process soon after.
pub(super) fn session_ended(ended: bool) {
    let Some(state) = current() else { return };
    state.may_end.set(false);
    if ended {
        state.restart.set(false);
        state.finish();
        state.end();
    }
}

impl Loop {
    /// Everything that is due. It also runs inside the loops of Windows.
    fn turn(&self) {
        if self.is_over.get() || self.in_turn.replace(true) {
            return;
        }
        self.deliver_starts();
        self.windows.update();
        self.ask_to_quit();
        // Before the check for the last window, which may have asked for another.
        self.open_requested();
        self.close_finished();
        if has_panicked() || (self.windows.is_empty() && !host::has_requests()) {
            self.end();
        }
        self.in_turn.set(false);
    }

    fn end(&self) {
        self.is_over.set(true);
    }

    /// Whether a turn left something for the next one.
    fn has_more(&self) -> bool {
        host::has_requests()
            || self.quit.get().is_some()
            || self.windows.needs_frame()
            || !self.starts.lock().unwrap().is_empty()
    }

    fn ask_to_quit(&self) {
        let Some(restart) = self.quit.take() else {
            return;
        };
        match self.windows.ask_to_quit() {
            Some(stays) => stays.bring_forward(),
            None => {
                self.restart.set(restart);
                self.end();
            }
        }
    }

    fn open_requested(&self) {
        for window in host::open_requested() {
            self.windows.add(window.host().clone(), window.clone());
            window.show();
        }
        self.update_blocked();
    }

    fn close_finished(&self) {
        let closed = RefCell::new(Vec::new());
        self.windows
            .close_finished(|window| closed.borrow_mut().push(window));
        let closed = closed.take();
        // Before the windows go, or Windows activates another app.
        self.update_blocked();
        for window in closed {
            window.close();
        }
        let mut front = self.front.borrow_mut();
        if let Some(gone) = front.take_if(|front| self.windows.get(front).is_none()) {
            *front = gone.owner().filter(|owner| !owner.is_closing());
        }
    }

    /// Dialogs opened, closed, or were hidden.
    fn update_blocked(&self) {
        for window in self.windows.all() {
            window.set_blocked(window.host().dialog_over().is_some());
        }
    }

    /// Tell the window in front what the user started the app with.
    fn deliver_starts(&self) {
        if self.starts.lock().unwrap().is_empty() {
            return;
        }
        let front = self.front.borrow().as_ref().map(|front| front.root());
        let front = (front.and_then(|front| self.windows.get(&front)))
            .or_else(|| self.windows.all().into_iter().next());
        // Without a window the starts wait for it.
        let Some(front) = front else { return };
        let starts = std::mem::take(&mut *self.starts.lock().unwrap());
        front.bring_forward();
        for start in starts {
            front.host().push(WindowInput::Launch(start.launch()));
        }
    }

    fn run_modal(&self) -> bool {
        let Some(modal) = self.modals.borrow_mut().pop_front() else {
            return false;
        };
        enter_modal();
        guard(|| match modal {
            Modal::Menu(window, menu) => menu::run(&window, &menu),
            Modal::Drag(window, drag) => drag::run(&window, drag),
        });
        true
    }

    /// Take away every window without asking, and do what comes last.
    fn finish(&self) {
        let windows = self.windows.all();
        self.windows.shutdown();
        for window in windows.into_iter().rev() {
            window.close();
        }
        if let Some(exit) = self.exit.take() {
            guard(|| exit.finish(self.restart.get()));
        }
    }

    fn run(&self) {
        let mut message = MSG::default();
        loop {
            // The system puts posted messages before input, so a turn only
            // comes once there is nothing left to handle. A fast mouse may
            // never let that happen.
            let start = Instant::now();
            // SAFETY: the messages belong to this thread.
            while start.elapsed() < LONGEST_BATCH
                && unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool()
            {
                if message.message == WM_QUIT {
                    return;
                }
                if message.message == WAKE && message.hwnd == self.receiver {
                    AWAKE.store(false, Ordering::Release);
                    continue;
                }
                // SAFETY: Windows has just filled in the message.
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if self.is_ticking.take() {
                // SAFETY: `enter_modal` started it.
                let _ = unsafe { KillTimer(Some(self.receiver), TICK) };
            }
            self.turn();
            if self.is_over.get() {
                return;
            }
            if self.run_modal() || self.has_more() {
                continue;
            }
            let wait = next_timer_deadline().map(|deadline| {
                let wait = deadline.saturating_duration_since(Instant::now());
                // Whole milliseconds, and not too early.
                (wait + Duration::from_micros(999)).as_millis()
            });
            let wait = wait.map_or(u32::MAX, |wait| wait.try_into().unwrap_or(u32::MAX - 1));
            // SAFETY: it waits for messages only.
            unsafe { MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
}

/// Only runs inside the loops of Windows. Ours handles these messages itself.
unsafe extern "system" fn receive(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let wakes = message == WAKE || (message == WM_TIMER && wparam.0 == TICK);
    let Some(state) = current().filter(|_| wakes) else {
        // SAFETY: these are the arguments of the call.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    if message == WAKE {
        AWAKE.store(false, Ordering::Release);
    }
    state.turn();
    if state.is_over.get() {
        // Ends the inner loop, and reaches ours afterwards.
        // SAFETY: it only leaves a note in the queue of this thread.
        unsafe { PostQuitMessage(0) };
    }
    LRESULT(0)
}

fn create_receiver() -> windows_core::Result<HWND> {
    let name = w!("rfgui message loop");
    // SAFETY: the class outlives the window, and `receive` takes any message.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(receive),
            hInstance: instance.into(),
            lpszClassName: name,
            ..Default::default()
        };
        // It fails if the app has run before, and then the class is there.
        RegisterClassExW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            name,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// Have Windows tell the real size and scale of each screen. The manifest of
/// the app may have chosen already.
pub(super) fn know_scales() {
    // SAFETY: it only has to come before the first window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Run until every window has closed.
pub(super) fn run(starts: Starts, exit: Exit) {
    know_scales();
    // SAFETY: it only has to come before the first window.
    unsafe {
        if let Err(error) = OleInitialize(None) {
            eprintln!("[warn] drag and drop needs a thread with single-threaded COM: {error}");
        }
    }
    let receiver = create_receiver().expect("failed to create the message loop");
    let state = Rc::new(Loop {
        receiver,
        starts,
        windows: Windows::default(),
        modals: RefCell::default(),
        front: RefCell::default(),
        quit: Cell::new(None),
        restart: Cell::new(false),
        in_turn: Cell::new(false),
        is_ticking: Cell::new(false),
        is_over: Cell::new(false),
        may_end: Cell::new(false),
        exit: RefCell::new(Some(exit)),
    });
    LOOP.set(Some(state.clone()));
    AWAKE.store(false, Ordering::Release);
    RECEIVER.store(receiver.0, Ordering::Release);

    state.run();

    RECEIVER.store(null_mut(), Ordering::Release);
    state.finish();
    LOOP.set(None);
    // SAFETY: the window belongs to this thread. An end inside a loop of
    // Windows may have left its note, which the next run must not find.
    unsafe {
        let _ = DestroyWindow(receiver);
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, WM_QUIT, WM_QUIT, PM_REMOVE);
    }
    resume_panic();
}
