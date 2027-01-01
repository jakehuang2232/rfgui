//! The window's content view. It translates AppKit input into engine types and
//! implements the text input protocol for input methods.
use super::clipboard;
use super::drag;
use super::ime::{KeyOutcome, KeyTurn};
use super::keys;
use super::menu;
use super::screens;
use crate::utf16::utf8_range;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSColor, NSColorSpace, NSCursor,
    NSDragOperation, NSDraggingContext, NSDraggingDestination, NSDraggingInfo, NSDraggingSession,
    NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventPhase, NSEventType, NSMenuItem,
    NSResponder, NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSViewLayerContentsRedrawPolicy, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSLocale, NSNotFound, NSObject,
    NSObjectProtocol, NSPoint, NSRange, NSRangePointer, NSRect, NSSize, NSString, NSUInteger,
    NSUserDefaults, ns_string,
};
use rfgui::app::{AppEvent, WindowTheme};
use rfgui::host::{WindowHost, WindowInput};
use rfgui::platform::{
    ContextMenuRequest, Key, Modifiers, PendingDrag, PlatformDrag, PlatformGesture,
    PlatformGestureEvent, PlatformImePreedit, PlatformIncomingDrag, PlatformInfo, PlatformKeyEvent,
    PlatformPointerButton, PlatformPointerEvent, PlatformPointerEventKind, PlatformWheelEvent,
    WheelDeltaMode, WheelPhase,
};
use rfgui::style::Color;
use rfgui::time::Instant;
use rfgui::ui::{DataTransfer, DefaultShortcut, DragEffect, GesturePhase, Menu, StandardItem};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(super) struct ViewState {
    host: Rc<WindowHost>,
    cursor: RefCell<Retained<NSCursor>>,
    pointer_inside: Cell<bool>,
    modifiers: Cell<Modifiers>,
    /// Keys whose press reached the host. Only those report a release.
    keys_down: RefCell<Vec<u16>>,
    size: Cell<(u32, u32)>,
    scale: Cell<f64>,
    info: RefCell<PlatformInfo>,
    ime_allowed: Cell<bool>,
    /// The host was told that an input method is in use.
    ime_active: Cell<bool>,
    marked: RefCell<String>,
    caret: Cell<NSRect>,
    input_source: RefCell<Option<Retained<NSString>>>,
    /// Set while the input method interprets a key.
    turn: RefCell<Option<KeyTurn>>,
    /// The press the host got last, and whether something used it. AppKit
    /// offers a press as a shortcut first, and then again as a key.
    offered: RefCell<Option<(Retained<NSEvent>, bool)>>,
    menu: RefCell<Option<(Menu, DefaultShortcut)>>,
    /// To open once the event is over.
    context_menu: RefCell<Option<ContextMenuRequest>>,
    /// The left button went down with Ctrl, which makes it the right one.
    ctrl_click: Cell<bool>,
    /// The host was told of a press of the right button, but not of its end.
    right_down: Cell<bool>,
    /// Dragged over the view from another app.
    incoming: RefCell<Option<DataTransfer>>,
    /// The press that a move of the window starts from.
    press: RefCell<Option<Retained<NSEvent>>>,
    /// The system carries a drag that started here, which allows this.
    own_drag: Cell<Option<DragEffect>>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and RfguiView has no Drop impl.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewState]
    pub(super) struct RfguiView;

    unsafe impl NSObjectProtocol for RfguiView {}

    /// Geometry and appearance.
    impl RfguiView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        // The app decides where the title bar is.
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        // A layer update needs no backing store, unlike drawRect:.
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            self.ivars().host.render();
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.report_size();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_backing_properties(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            let Some(scale) = self.window().map(|window| window.backingScaleFactor()) else {
                return;
            };
            if self.ivars().scale.replace(scale) != scale {
                let _hold = self.ivars().host.hold();
                self.push(AppEvent::ScaleFactorChanged {
                    scale: scale as f32,
                    suggested_size: None,
                });
                self.report_size();
            }
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn did_change_effective_appearance(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.update_info();
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &self.ivars().cursor.borrow());
        }
    }

    /// Pointer and wheel.
    impl RfguiView {
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            *self.ivars().press.borrow_mut() = Some(event.retain());
            self.pointer_button(event, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.take_press();
            self.pointer_button(event, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.pointer_button(event, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.pointer_button(event, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.pointer_button(event, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.pointer_button(event, false);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.ivars().pointer_inside.set(true);
            self.pointer_moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().pointer_inside.set(false);
            self.push(WindowInput::PointerLeft);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let _hold = self.ivars().host.hold();
            self.pointer_moved(event);
            let point = self.point(event);
            // Momentum events carry no ordinary phase.
            let phase = match (event.phase(), event.momentumPhase()) {
                (_, NSEventPhase::Ended | NSEventPhase::Cancelled) => WheelPhase::Ended,
                (_, momentum) if momentum != NSEventPhase::None => WheelPhase::Momentum,
                (NSEventPhase::MayBegin | NSEventPhase::Began, _) => WheelPhase::Began,
                (NSEventPhase::Ended | NSEventPhase::Cancelled, _) => WheelPhase::Ended,
                _ => WheelPhase::Changed,
            };
            self.push(WindowInput::Wheel(PlatformWheelEvent {
                // AppKit moves the content. The engine moves the scroll offset.
                delta_x: -event.scrollingDeltaX() as f32,
                delta_y: -event.scrollingDeltaY() as f32,
                position: (point.x as f32, point.y as f32),
                modifiers: keys::modifiers(event.modifierFlags()),
                delta_mode: if event.hasPreciseScrollingDeltas() {
                    WheelDeltaMode::Pixel
                } else {
                    WheelDeltaMode::Line
                },
                phase,
                timestamp: Instant::now(),
            }));
        }
    }

    /// Two fingers on a trackpad.
    impl RfguiView {
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            self.gesture(event, PlatformGesture::Pinch(event.magnification() as f32));
        }

        #[unsafe(method(rotateWithEvent:))]
        fn rotate(&self, event: &NSEvent) {
            // AppKit counts degrees the other way round.
            self.gesture(
                event,
                PlatformGesture::Rotate(-event.rotation().to_radians()),
            );
        }
    }

    /// Keyboard.
    impl RfguiView {
        // The window comes before the menu bar, so what an element or the app
        // does with a key counts.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let ours = event.r#type() == NSEventType::KeyDown
                && (self.window()).is_some_and(|window| {
                    let first = window.firstResponder();
                    first.is_some_and(|first| std::ptr::eq(&*first, &***self))
                });
            ours && self.offer_key(event)
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.offer_key(event);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            let _hold = self.ivars().host.hold();
            self.sync_modifiers(event.modifierFlags());
            let code = event.keyCode();
            let mut down = self.ivars().keys_down.borrow_mut();
            let Some(index) = down.iter().position(|key| *key == code) else {
                return;
            };
            down.swap_remove(index);
            drop(down);
            self.push_key(code, None, false, false, None);
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let _hold = self.ivars().host.hold();
            let flags = event.modifierFlags();
            self.sync_modifiers(flags);
            let code = event.keyCode();
            if let Some(pressed) = keys::modifier_pressed(keys::physical_key(code), flags) {
                self.push_key(code, None, pressed, false, None);
            }
        }

        // Cmd+. arrives here instead of keyDown:.
        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            if let Some(event) = NSApplication::sharedApplication(self.mtm()).currentEvent()
                && event.r#type() == NSEventType::KeyDown
            {
                self.offer_key(&event);
            }
        }

        // AppKit otherwise keeps Ctrl+Tab and Ctrl+Esc for itself.
        #[unsafe(method(_wantsKeyDownForEvent:))]
        fn wants_key_down(&self, _event: &NSEvent) -> bool {
            true
        }
    }

    /// The menu bar.
    impl RfguiView {
        #[unsafe(method(pickMenuItem:))]
        fn pick_menu_item(&self, item: &NSMenuItem) {
            self.push(WindowInput::MenuItem(item.tag() as usize));
        }

        #[unsafe(method(pickContextMenuItem:))]
        fn pick_context_menu_item(&self, item: &NSMenuItem) {
            self.push(WindowInput::ContextMenuItem(item.tag() as usize));
        }

        #[unsafe(method(openContextMenu:))]
        fn open_context_menu(&self, _: Option<&AnyObject>) {
            let Some(request) = self.ivars().context_menu.take() else {
                return;
            };
            // Returns once the menu is closed.
            menu::pop_up(self, &request);
            self.after_menu();
        }

        // Ctrl+Return since macOS 15, and assistive technology.
        #[unsafe(method(showContextMenuForSelection:))]
        fn show_context_menu_for_selection(&self, _sender: Option<&AnyObject>) {
            let _hold = self.ivars().host.hold();
            for pressed in [true, false] {
                self.push(WindowInput::Key {
                    event: PlatformKeyEvent {
                        key: Key::ContextMenu,
                        characters: None,
                        modifiers: Modifiers::empty(),
                        repeat: false,
                        is_composing: self.composing(),
                        pressed,
                        timestamp: Instant::now(),
                    },
                    text: None,
                });
            }
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::Undo));
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::Redo));
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::Cut));
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::Copy));
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::Paste));
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            self.push(WindowInput::StandardItem(StandardItem::SelectAll));
        }

        // AppKit asks each time it opens a menu or matches a key.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            self.can_pick(item)
        }
    }

    unsafe impl NSTextInputClient for RfguiView {
        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.composing()
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().marked.borrow().encode_utf16().count() {
                0 => NSRange::new(NSNotFound as NSUInteger, 0),
                length => NSRange::new(0, length),
            }
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            // The engine does not expose the text around the caret.
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, selected: NSRange, _replacement: NSRange) {
            let text = plain_text(string);
            let _hold = self.ivars().host.hold();
            *self.ivars().marked.borrow_mut() = text.clone();
            if !self.ivars().ime_active.replace(true) {
                self.push(WindowInput::ImeEnabled);
            }
            let cursor =
                (!text.is_empty()).then(|| utf8_range(&text, selected.location, selected.length));
            self.push(preedit(text, cursor));
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            // The system accepts the marked text as it stands, for example
            // when the user switches the input source.
            let text = std::mem::take(&mut *self.ivars().marked.borrow_mut());
            if !text.is_empty() {
                self.commit(text);
            }
        }

        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, _replacement: NSRange) {
            let text = plain_text(string);
            let had_marked = !std::mem::take(&mut *self.ivars().marked.borrow_mut()).is_empty();
            let control = text.chars().next().is_none_or(char::is_control);
            let mut turn = self.ivars().turn.borrow_mut();
            if let Some(turn) = turn.as_mut() {
                if control {
                    turn.command = true;
                } else if !(had_marked || turn.was_composing || turn.committed) {
                    turn.inserted.get_or_insert_default().push_str(&text);
                    return;
                }
            }
            drop(turn);
            if !control {
                self.commit(text);
            } else if had_marked {
                self.push(preedit(String::new(), None));
            }
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _command: Sel) {
            // The engine has its own key bindings. The default implementation
            // would beep for every command it does not know.
            if let Some(turn) = self.ivars().turn.borrow_mut().as_mut() {
                turn.command = true;
            }
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(
            &self,
            _range: NSRange,
            _actual: NSRangePointer,
        ) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _point: NSPoint) -> NSUInteger {
            0
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _range: NSRange, _actual: NSRangePointer) -> NSRect {
            let rect = self.convertRect_toView(self.ivars().caret.get(), None);
            self.window()
                .map_or(rect, |window| window.convertRectToScreen(rect))
        }
    }

    unsafe impl NSDraggingDestination for RfguiView {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.is_own_drag(info) {
                return self.own_drag_over(info);
            }
            let blocked = self.ivars().host.dialog_over().is_some();
            let offer = || DataTransfer::with_offer(clipboard::Dragged(info.draggingPasteboard()));
            *self.ivars().incoming.borrow_mut() = (!blocked).then(offer);
            self.incoming_over(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if self.is_own_drag(info) {
                return self.own_drag_over(info);
            }
            self.incoming_over(info)
        }

        // Only when the pointer moves.
        #[unsafe(method(wantsPeriodicDraggingUpdates))]
        fn wants_periodic_dragging_updates(&self) -> bool {
            false
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if info.is_some_and(|info| self.is_own_drag(info)) {
                self.push(WindowInput::OwnDrag(PlatformDrag::Leave));
            } else if self.ivars().incoming.take().is_some() {
                let left = PlatformIncomingDrag::Leave;
                self.push(WindowInput::IncomingDrag(left));
            }
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            if self.is_own_drag(info) {
                let position = self.drag_position(info);
                self.push(WindowInput::OwnDrag(PlatformDrag::Drop { position }));
                self.ivars().host.drop_effect().is_some()
            } else {
                self.incoming_dropped(info)
            }
        }
    }

    unsafe impl NSDraggingSource for RfguiView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn allowed_operations(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            let allowed = self.ivars().own_drag.get();
            drag::operations(allowed.unwrap_or_default())
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn drag_ended(
            &self,
            _session: &NSDraggingSession,
            _point: NSPoint,
            operation: NSDragOperation,
        ) {
            self.ivars().own_drag.set(None);
            let effect = drag::effect(operation);
            self.push(WindowInput::OwnDrag(PlatformDrag::Ended { effect }));
        }
    }
);

/// The application follows the system, while a window may look different.
fn is_dark(mtm: MainThreadMarker) -> bool {
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    NSApplication::sharedApplication(mtm)
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]))
        .is_some_and(|name| &*name == dark)
}

/// Without a window. Like all that this calls, it must not touch
/// `NSApplication`, as that turns a command line program into an app.
pub(crate) fn info() -> PlatformInfo {
    let style = ns_string!("AppleInterfaceStyle");
    let style = NSUserDefaults::standardUserDefaults().stringForKey(style);
    let is_dark = style.is_some_and(|style| &*style == ns_string!("Dark"));
    system_info(MainThreadMarker::new(), is_dark)
}

/// AppKit tells of the screens on the main thread only.
fn system_info(mtm: Option<MainThreadMarker>, is_dark: bool) -> PlatformInfo {
    let mut info = PlatformInfo::default();
    if is_dark {
        info.theme = WindowTheme::Dark;
    }
    info.opens_windows = true;
    info.screens = mtm.map(screens::all).unwrap_or_default().into();
    info.shows_menu_bar = true;
    let workspace = NSWorkspace::sharedWorkspace();
    info.reduce_motion = workspace.accessibilityDisplayShouldReduceMotion();
    info.high_contrast = workspace.accessibilityDisplayShouldIncreaseContrast();
    let accent =
        NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
    info.accent_color = accent.map(|color| {
        let [red, green, blue] = [
            color.redComponent(),
            color.greenComponent(),
            color.blueComponent(),
        ]
        .map(|part| (part * 255.).round() as u8);
        Color::rgb(red, green, blue)
    });
    info.languages = languages().into();
    info
}

pub(crate) fn languages() -> Vec<String> {
    let languages = NSLocale::preferredLanguages();
    languages.iter().map(|tag| tag.to_string()).collect()
}

impl RfguiView {
    pub(super) fn new(
        mtm: MainThreadMarker,
        host: Rc<WindowHost>,
        frame: NSRect,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewState {
            host,
            cursor: RefCell::new(NSCursor::arrowCursor()),
            pointer_inside: Cell::new(false),
            modifiers: Cell::new(Modifiers::empty()),
            keys_down: RefCell::default(),
            size: Cell::new((0, 0)),
            scale: Cell::new(1.),
            info: RefCell::new(system_info(Some(mtm), is_dark(mtm))),
            ime_allowed: Cell::new(false),
            ime_active: Cell::new(false),
            marked: RefCell::default(),
            caret: Cell::new(NSRect::ZERO),
            input_source: RefCell::new(None),
            turn: RefCell::new(None),
            offered: RefCell::default(),
            menu: RefCell::default(),
            context_menu: RefCell::default(),
            ctrl_click: Cell::new(false),
            right_down: Cell::new(false),
            incoming: RefCell::default(),
            press: RefCell::default(),
            own_drag: Cell::new(None),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setWantsLayer(true);
        this.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
        // The area follows the visible part of the view. It stays active in a
        // background window, so hover keeps working there.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveAlways
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this.registerForDraggedTypes(&clipboard::all_types());
        this
    }

    fn push(&self, input: impl Into<WindowInput>) {
        self.ivars().host.push(input);
    }

    pub(super) fn scale(&self) -> f64 {
        self.ivars().scale.get()
    }

    /// Content size in physical pixels.
    pub(super) fn physical_size(&self) -> (u32, u32) {
        let size = self.frame().size;
        let scale = self.scale();
        (
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        )
    }

    fn report_size(&self) {
        let size = self.physical_size();
        if self.ivars().size.replace(size) != size {
            self.push(AppEvent::Resized {
                width: size.0,
                height: size.1,
                scale: self.scale() as f32,
            });
        }
    }

    pub(super) fn info(&self) -> PlatformInfo {
        self.ivars().info.borrow().clone()
    }

    /// Ask the system again. The next frame passes on what changed.
    pub(super) fn update_info(&self) {
        let mtm = self.mtm();
        let info = system_info(Some(mtm), is_dark(mtm));
        if self.info() != info {
            self.ivars().info.replace(info);
            self.ivars().host.request_redraw();
        }
    }

    pub(super) fn set_cursor(&self, cursor: Retained<NSCursor>) {
        let state = self.ivars();
        if *state.cursor.borrow() == cursor {
            return;
        }
        *state.cursor.borrow_mut() = cursor.clone();
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
            // Cursor rectangles rest while a button is held.
            if window.isKeyWindow()
                && (state.pointer_inside.get() || NSEvent::pressedMouseButtons() != 0)
            {
                cursor.set();
            }
        }
    }

    /// The press of the left button that is still held.
    pub(super) fn take_press(&self) -> Option<Retained<NSEvent>> {
        self.ivars().press.take()
    }

    fn drag_position(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> (f32, f32) {
        let point = self.convertPoint_fromView(info.draggingLocation(), None);
        (point.x as f32, point.y as f32)
    }

    fn incoming_over(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let Some(mut data) = self.ivars().incoming.borrow().clone() else {
            return NSDragOperation::None;
        };
        let allowed = info.draggingSourceOperationMask();
        data.set_effect_allowed(drag::allowed_effect(allowed));
        let position = self.drag_position(info);
        let over = PlatformIncomingDrag::Over { position, data };
        self.push(WindowInput::IncomingDrag(over));
        drag::operation(self.ivars().host.drop_effect(), allowed)
    }

    /// Let the system carry a drag that started with the button still held.
    pub(super) fn start_drag(&self, drag: &PendingDrag) -> bool {
        let Some(press) = self.take_press() else {
            return false;
        };
        self.ivars().own_drag.set(Some(drag.effect_allowed));
        let begun = drag::begin(self, &press, drag);
        if !begun {
            self.ivars().own_drag.set(None);
            *self.ivars().press.borrow_mut() = Some(press);
        }
        begun
    }

    fn is_own_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        self.ivars().own_drag.get().is_some()
            && (info.draggingSource()).is_some_and(|source| std::ptr::eq(&*source, &*****self))
    }

    fn own_drag_over(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let position = self.drag_position(info);
        self.push(WindowInput::OwnDrag(PlatformDrag::Over { position }));
        let allowed = info.draggingSourceOperationMask();
        drag::operation(self.ivars().host.drop_effect(), allowed)
    }

    /// Whether an element took it.
    fn incoming_dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let Some(data) = self.ivars().incoming.take() else {
            return false;
        };
        let position = self.drag_position(info);
        let dropped = PlatformIncomingDrag::Drop { position, data };
        self.push(WindowInput::IncomingDrag(dropped));
        self.ivars().host.drop_effect().is_some()
    }

    fn point(&self, event: &NSEvent) -> NSPoint {
        self.convertPoint_fromView(event.locationInWindow(), None)
    }

    fn gesture(&self, event: &NSEvent, gesture: PlatformGesture) {
        let phase = match event.phase() {
            NSEventPhase::Began => GesturePhase::Started,
            NSEventPhase::Changed => GesturePhase::Changed,
            NSEventPhase::Ended => GesturePhase::Ended,
            NSEventPhase::Cancelled => GesturePhase::Cancelled,
            _ => return,
        };
        let point = self.point(event);
        self.push(WindowInput::Gesture(PlatformGestureEvent {
            gesture,
            phase,
            position: (point.x as f32, point.y as f32),
            timestamp: Instant::now(),
        }));
    }

    fn pointer_moved(&self, event: &NSEvent) {
        let point = self.point(event);
        let size = self.frame().size;
        let inside =
            (0. ..=size.width).contains(&point.x) && (0. ..=size.height).contains(&point.y);
        if inside || NSEvent::pressedMouseButtons() != 0 {
            self.report_point(event);
        }
    }

    fn report_point(&self, event: &NSEvent) {
        let point = self.point(event);
        let _hold = self.ivars().host.hold();
        self.sync_modifiers(event.modifierFlags());
        self.push(PlatformPointerEvent::mouse(
            PlatformPointerEventKind::Move {
                x: point.x as f32,
                y: point.y as f32,
            },
        ));
    }

    fn pointer_button(&self, event: &NSEvent, pressed: bool) {
        let _hold = self.ivars().host.hold();
        // A drag can end outside the window, after the last button is up.
        self.report_point(event);
        let button = match event.buttonNumber() {
            0 if pressed => {
                let ctrl = event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Control);
                self.ivars().ctrl_click.set(ctrl);
                match ctrl {
                    true => PlatformPointerButton::Right,
                    false => PlatformPointerButton::Left,
                }
            }
            0 if self.ivars().ctrl_click.take() => PlatformPointerButton::Right,
            0 => PlatformPointerButton::Left,
            1 => PlatformPointerButton::Right,
            2 => PlatformPointerButton::Middle,
            3 => PlatformPointerButton::Back,
            4 => PlatformPointerButton::Forward,
            other => PlatformPointerButton::Other(other as u16),
        };
        if button == PlatformPointerButton::Right {
            self.ivars().right_down.set(pressed);
        }
        self.push(PlatformPointerEvent::mouse(if pressed {
            PlatformPointerEventKind::Down(button)
        } else {
            PlatformPointerEventKind::Up(button)
        }));
    }

    /// A menu blocks until it closes, which the call that asks for it must not.
    pub(super) fn show_context_menu(&self, request: ContextMenuRequest) {
        *self.ivars().context_menu.borrow_mut() = Some(request);
        // SAFETY: the view implements the method, and AppKit keeps the view
        // until then.
        unsafe {
            msg_send![
                self,
                performSelector: sel!(openContextMenu:),
                withObject: None::<&AnyObject>,
                afterDelay: 0f64,
            ]
        }
    }

    #[cfg(test)]
    pub(super) fn take_context_menu(&self) -> Option<ContextMenuRequest> {
        self.ivars().context_menu.take()
    }

    /// The menu kept the end of the press that opened it, and the moves.
    fn after_menu(&self) {
        let state = self.ivars();
        let _hold = state.host.hold();
        self.sync_modifiers(NSEvent::modifierFlags_class());
        if NSEvent::pressedMouseButtons() != 0 {
            return;
        }
        if let Some(window) = self.window() {
            let point =
                self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            self.push(PlatformPointerEvent::mouse(
                PlatformPointerEventKind::Move {
                    x: point.x as f32,
                    y: point.y as f32,
                },
            ));
        }
        if state.right_down.take() {
            state.ctrl_click.set(false);
            self.take_press();
            let released = PlatformPointerEventKind::Up(PlatformPointerButton::Right);
            self.push(PlatformPointerEvent::mouse(released));
        }
    }

    fn sync_modifiers(&self, flags: NSEventModifierFlags) {
        let modifiers = keys::modifiers(flags);
        if self.ivars().modifiers.replace(modifiers) != modifiers {
            self.push(WindowInput::Modifiers(modifiers));
        }
    }

    /// AppKit sends key releases to the key window only. Forget what was held
    /// when focus leaves, and read the real state when it comes back.
    pub(super) fn focus_changed(&self, focused: bool) {
        let _hold = self.ivars().host.hold();
        self.ivars().keys_down.borrow_mut().clear();
        if focused {
            // The engine ignores modifiers until it has focus.
            self.push(AppEvent::HostFocus(true));
            self.sync_modifiers(NSEvent::modifierFlags_class());
        } else {
            self.sync_modifiers(NSEventModifierFlags::empty());
            self.push(AppEvent::HostFocus(false));
        }
    }

    fn can_pick(&self, item: &NSMenuItem) -> bool {
        let action = item.action();
        let standard = (menu::edit_actions().into_iter())
            .find_map(|(item, edit)| (Some(edit) == action).then_some(item));
        let host = &self.ivars().host;
        let enabled = if let Some(item) = standard {
            host.with_viewport(|viewport| viewport.standard_item_enabled(item))
        } else if action == Some(sel!(pickMenuItem:)) {
            host.with_viewport(|viewport| viewport.menu_item_enabled(item.tag() as usize))
        } else {
            return true;
        };
        enabled.unwrap_or(false) && host.dialog_over().is_none()
    }

    /// The menu bar of the app, for while this window has the keyboard.
    pub(super) fn menu(&self) -> (Menu, DefaultShortcut) {
        let menu = self.ivars().menu.borrow().clone();
        menu.unwrap_or_else(|| (Menu::new(), DefaultShortcut::apple()))
    }

    pub(super) fn set_menu(&self, menu: Menu, keys: DefaultShortcut) {
        *self.ivars().menu.borrow_mut() = Some((menu, keys));
    }

    /// Report a press once, and tell whether something used it.
    fn offer_key(&self, event: &NSEvent) -> bool {
        let state = self.ivars();
        if let Some((last, used)) = &*state.offered.borrow()
            && (std::ptr::eq(&**last, event)
                // Something on the way may hand on a copy.
                || (event.timestamp() > 0.
                    && event.timestamp() == last.timestamp()
                    && event.keyCode() == last.keyCode()))
        {
            return *used;
        }
        let used = state.host.offer_key(|| self.press_key(event));
        *state.offered.borrow_mut() = Some((event.retain(), used));
        used
    }

    fn press_key(&self, event: &NSEvent) {
        let state = self.ivars();
        let _hold = state.host.hold();
        self.sync_modifiers(event.modifierFlags());
        self.sync_input_source();
        let raw = event.characters().map(|text| text.to_string());
        let outcome = if state.ime_allowed.get() {
            *state.turn.borrow_mut() = Some(KeyTurn {
                was_composing: self.composing(),
                ..Default::default()
            });
            self.interpretKeyEvents(&NSArray::from_slice(&[event]));
            let turn = state.turn.borrow_mut().take().unwrap_or_default();
            turn.finish(raw.as_deref(), self.composing())
        } else {
            let shortcut = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
            KeyOutcome::Forward(
                raw.as_deref()
                    .filter(|text| {
                        keys::is_typed_text(text) && !event.modifierFlags().intersects(shortcut)
                    })
                    .map(Into::into),
            )
        };
        match outcome {
            KeyOutcome::Consumed => {}
            KeyOutcome::Commit(text) => self.push(WindowInput::ImeCommit(text)),
            KeyOutcome::Forward(text) => {
                let code = event.keyCode();
                let mut down = state.keys_down.borrow_mut();
                if !down.contains(&code) {
                    down.push(code);
                }
                drop(down);
                self.push_key(
                    code,
                    self.reported_text(event),
                    true,
                    event.isARepeat(),
                    text,
                );
            }
        }
    }

    /// The key's text as the engine reports it. Ctrl and Cmd would otherwise
    /// turn letters into control characters.
    fn reported_text(&self, event: &NSEvent) -> Option<smol_str::SmolStr> {
        let shortcut = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
        let text = if event.modifierFlags().intersects(shortcut) {
            event.charactersIgnoringModifiers()
        } else {
            event.characters()
        };
        keys::key_text(&text?.to_string())
    }

    fn push_key(
        &self,
        code: u16,
        characters: Option<smol_str::SmolStr>,
        pressed: bool,
        repeat: bool,
        text: Option<smol_str::SmolStr>,
    ) {
        let key: Key = keys::physical_key(code);
        self.push(WindowInput::Key {
            event: PlatformKeyEvent {
                key,
                characters,
                modifiers: self.ivars().modifiers.get(),
                repeat,
                is_composing: self.composing(),
                pressed,
                timestamp: Instant::now(),
            },
            text,
        });
    }

    fn composing(&self) -> bool {
        !self.ivars().marked.borrow().is_empty()
    }

    fn commit(&self, text: String) {
        let _hold = self.ivars().host.hold();
        if let Some(turn) = self.ivars().turn.borrow_mut().as_mut() {
            turn.committed = true;
        }
        self.push(preedit(String::new(), None));
        self.push(WindowInput::ImeCommit(text));
    }

    /// Another input source starts a new input method session.
    fn sync_input_source(&self) {
        let state = self.ivars();
        let source = self
            .inputContext()
            .and_then(|context| context.selectedKeyboardInputSource());
        if *state.input_source.borrow() == source {
            return;
        }
        *state.input_source.borrow_mut() = source;
        if state.ime_active.replace(false) {
            state.marked.borrow_mut().clear();
            self.push(WindowInput::ImeDisabled);
        }
    }

    pub(super) fn set_ime_allowed(&self, allowed: bool) {
        let state = self.ivars();
        if state.ime_allowed.replace(allowed) == allowed || allowed {
            return;
        }
        state.marked.borrow_mut().clear();
        // The input method keeps its own copy, and would show it again the
        // next time a text field gets focus.
        if let Some(context) = self.inputContext() {
            context.discardMarkedText();
        }
        if state.ime_active.replace(false) {
            self.push(WindowInput::ImeDisabled);
        }
    }

    /// Where the input method places its candidate window, in logical pixels.
    pub(super) fn set_ime_caret(&self, x: f32, y: f32, width: f32, height: f32) {
        self.ivars().caret.set(NSRect::new(
            NSPoint::new(x.into(), y.into()),
            NSSize::new(width.into(), height.into()),
        ));
        if let Some(context) = self.inputContext() {
            context.invalidateCharacterCoordinates();
        }
    }
}

fn preedit(text: String, cursor: Option<(usize, usize)>) -> WindowInput {
    WindowInput::ImePreedit(PlatformImePreedit {
        text,
        cursor_start: cursor.map(|(start, _)| start),
        cursor_end: cursor.map(|(_, end)| end),
        selection_start: None,
        selection_end: None,
        attributes: Vec::new(),
    })
}

/// Input methods pass either a plain or an attributed string.
fn plain_text(string: &AnyObject) -> String {
    if let Some(text) = string.downcast_ref::<NSString>() {
        text.to_string()
    } else if let Some(text) = string.downcast_ref::<NSAttributedString>() {
        text.string().to_string()
    } else {
        String::new()
    }
}
