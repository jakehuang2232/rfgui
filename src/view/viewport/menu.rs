//! Carries out what the user picks in a menu, wherever it is shown, and opens
//! context menus.
use super::input::PointerSample;
use super::undo::{OwnHistories, history_for};
use super::*;
use crate::app::WindowMode;
use crate::platform::{
    ContextMenuRequest, FileDialogReply, FileDialogRequest, Key, PlatformContact, WindowCommand,
};
use crate::ui::{
    ContextMenuEvent, FocusReason, Menu, MenuEvent, MenuItem, MenuPick, OpenContextMenu,
    SemanticText, StandardItem, UndoDirection,
};
use crate::view::node_arena::NodeArena;

/// Whether an editing item has something to do for `key`.
pub(super) fn edits_node(
    arena: &NodeArena,
    undo: &OwnHistories,
    key: NodeId,
    item: StandardItem,
) -> bool {
    let direction = match item {
        StandardItem::Undo => Some(UndoDirection::Undo),
        StandardItem::Redo => Some(UndoDirection::Redo),
        _ => None,
    };
    if let Some(direction) = direction {
        return history_for(arena, undo, key).is_some_and(|(_, history)| history.can(direction));
    }
    if !arena.interaction_state(key).focusable {
        return false;
    }
    let Some(node) = arena.get(key) else {
        return false;
    };
    let Some(SemanticText::Editor {
        value,
        read_only,
        anchor,
        focus,
        ..
    }) = node.element.semantic_text()
    else {
        // Any element can listen for these.
        return !matches!(item, StandardItem::SelectAll);
    };
    match item {
        StandardItem::Cut => !read_only && anchor != focus,
        StandardItem::Copy => anchor != focus,
        StandardItem::Paste => !read_only,
        StandardItem::SelectAll => !value.is_empty(),
        _ => true,
    }
}

impl Viewport {
    /// What [`App::menu_bar`](crate::app::App::menu_bar) returned last.
    pub fn menu_bar(&self) -> &Menu {
        &self.menu_bar
    }

    /// Whether the user may pick this item of the menu bar now. A host that
    /// shows the menu bar asks when the user opens it.
    pub fn menu_item_enabled(&self, index: usize) -> bool {
        let items = self.menu_bar.items();
        items.get(index).is_some_and(|item| {
            item.is_enabled()
                && match item.standard_item() {
                    Some(standard) => self.standard_item_enabled(standard),
                    // As for any other command of the app.
                    None => self.active_modal_node_id().is_none(),
                }
        })
    }

    /// Whether a standard item has something to do. For the menus a host adds
    /// by itself.
    pub fn standard_item_enabled(&self, item: StandardItem) -> bool {
        if !item.edits() {
            return true;
        }
        self.active_input_target()
            .is_some_and(|key| edits_node(&self.scene.node_arena, &self.undo.own, key, item))
    }

    /// Report the item the user picked in the menu bar of the system, by its
    /// place in [`Menu::items`].
    pub fn dispatch_app_menu(&mut self, index: usize) {
        self.begin_host_call();
        self.pick_menu_item(MenuPick::Bar(index));
        self.flush_platform();
    }

    /// Report a standard item from a menu the host added by itself.
    pub fn dispatch_app_standard_item(&mut self, item: StandardItem) {
        self.begin_host_call();
        self.pick_menu_item(MenuPick::Item(MenuItem::standard(item)));
        self.flush_platform();
    }

    pub(super) fn pick_menu_item(&mut self, pick: MenuPick) {
        let item = match pick {
            MenuPick::Item(item) => item.is_enabled().then_some(item),
            MenuPick::Bar(index) => {
                let enabled = self.menu_item_enabled(index);
                enabled.then(|| self.menu_bar.items()[index].clone())
            }
        };
        let Some(item) = item else { return };
        let _batch = self.runtime.begin_batch();
        match item.standard_item() {
            Some(standard) => self.run_standard_item(standard),
            None => {
                let mut meta = EventMeta::new(NodeId::default());
                item.select(&mut MenuEvent {
                    viewport: meta.viewport(),
                });
                let actions = meta.take_viewport_listener_actions();
                self.queue_listener_actions(actions, FocusReason::Programmatic);
            }
        }
        self.sync_focus_dispatch();
        self.request_redraw();
    }

    fn run_standard_item(&mut self, item: StandardItem) {
        let command = match item {
            StandardItem::Undo => return self.undo_focused(UndoDirection::Undo),
            StandardItem::Redo => return self.undo_focused(UndoDirection::Redo),
            StandardItem::Cut => {
                self.dispatch_cut_event();
                return;
            }
            StandardItem::Copy => {
                self.dispatch_copy_event();
                return;
            }
            StandardItem::Paste => {
                self.pending_platform_requests.request_paste = true;
                return;
            }
            StandardItem::SelectAll => {
                if let Some(key) = self.active_input_target() {
                    self.select_text(key, |area| area.select_all());
                }
                return;
            }
            StandardItem::Close => WindowCommand::RequestClose,
            StandardItem::Minimize => WindowCommand::Minimize,
            StandardItem::Zoom => match self.runtime.host_state().window_mode.get() {
                WindowMode::Maximized => WindowCommand::Restore,
                _ => WindowCommand::Maximize,
            },
            StandardItem::Fullscreen => {
                let mode = self.runtime.host_state().window_mode.get();
                WindowCommand::SetFullscreen(mode != WindowMode::Fullscreen)
            }
            StandardItem::Quit => WindowCommand::Quit,
        };
        (self.pending_platform_requests.window_commands).push(command);
    }

    fn undo_focused(&mut self, direction: UndoDirection) {
        let history = (self.active_input_target()).and_then(|key| self.undo_history_for(key));
        if let Some((_, history)) = history.filter(|(_, history)| history.can(direction)) {
            self.run_undo(&history, direction);
            self.run_node_commands(FocusReason::Programmatic);
        }
    }

    /// The item of the menu bar that a key picks, and whether holding the key
    /// picks it again.
    pub(super) fn menu_shortcut(&self, key: Key, modifiers: Modifiers) -> Option<(usize, bool)> {
        let items = self.menu_bar.items();
        items.into_iter().enumerate().find_map(|(index, item)| {
            let keys = &self.default_shortcut;
            let mut bound = item.bound_shortcuts(keys).iter();
            let shortcut = bound.find(|s| s.matches(key, modifiers, keys.primary))?;
            (self.menu_item_enabled(index)).then_some((index, shortcut.repeats()))
        })
    }

    /// Take on the menu that the app just built.
    pub(super) fn set_menu_bar(&mut self, menu: Menu) {
        self.menu_bar = menu;
        let shown = crate::ui::ShownMenu(self.menu_bar.clone());
        if self.runtime.host_state().menu_bar.set(shown) {
            self.show_menu_bar();
        }
    }

    pub(super) fn show_menu_bar(&mut self) {
        if self.platform.info().shows_menu_bar {
            let keys = self.runtime.host_state().keys.get();
            self.platform.set_menu_bar(&self.menu_bar, &keys);
        }
    }

    pub(super) fn show_file_dialog_request(&mut self, request: FileDialogRequest) {
        let _runtime = self.runtime.enter();
        let reply = FileDialogReply::new(request.done);
        self.platform.show_file_dialog(request.dialog, reply);
    }

    pub(super) fn request_context_menu(&mut self, mut request: ContextMenuRequest) {
        let has_effect = |item| self.standard_item_enabled(item);
        request.menu = request.menu.disable_idle(&has_effect);
        self.pending_platform_requests.context_menu = Some(request);
    }

    pub(super) fn open_context_menu(&mut self, request: ContextMenuRequest) {
        if self.platform.show_context_menu(&request) {
            self.native_context_menu = Some(request.menu);
            return;
        }
        self.context_menus += 1;
        let _runtime = self.runtime.enter();
        let id = self.context_menus;
        let open = Some(OpenContextMenu { id, request });
        self.runtime.host_state().context_menu.set(open);
        self.platform.request_redraw();
    }

    /// Report the item the user picked in the last context menu that the
    /// platform took on, by its place in [`Menu::items`].
    pub fn dispatch_app_context_menu(&mut self, index: usize) {
        self.begin_host_call();
        let menu = self.native_context_menu.take().unwrap_or_default();
        if let Some(item) = menu.items().get(index) {
            self.pick_menu_item(MenuPick::Item((*item).clone()));
        }
        self.flush_platform();
    }

    /// Returns whether a menu opened.
    pub(super) fn send_context_menu(&mut self, target: NodeId, pointer: PointerEventData) -> bool {
        let mut meta = EventMeta::new(target);
        let root = self.scene.node_arena.root_for(target);
        self.dispatch_scope(|scene, control| {
            let mut event = ContextMenuEvent {
                meta: meta.in_scene(scene),
                pointer,
            };
            dispatch::dispatch_context_menu_to_target(
                scene.arena(),
                root,
                target,
                &mut event,
                control,
            );
            if !event.meta.default_prevented()
                && let Some(menu) = event.text_menu()
            {
                event.show_menu(menu);
            }
        });
        let actions = meta.take_viewport_listener_actions();
        self.queue_listener_actions(actions, FocusReason::Programmatic);
        self.sync_focus_dispatch();
        self.request_redraw();
        meta.handled() || meta.default_prevented()
    }

    /// The menu key, and Shift+F10 on keyboards without one.
    pub(super) fn context_menu_key(&mut self, data: &KeyEventData) -> bool {
        let asks = match data.key {
            Key::ContextMenu => data.modifiers.keys_only().is_empty(),
            Key::F10 => data.modifiers.exactly(Modifiers::SHIFT),
            _ => false,
        };
        if !asks || data.repeat || data.is_composing || self.keyboard_capture_node_id().is_some() {
            return false;
        }
        let Some(target) = self.focused_node_id() else {
            return false;
        };
        let caret = self.focused_ime_cursor_rect();
        let below = |x: f32, y: f32, height: f32| (x, y + height);
        let position = match caret {
            Some((x, y, _, height)) => below(x, y, height),
            None => {
                let arena = &self.scene.node_arena;
                let Some(node) = arena.get(target) else {
                    return false;
                };
                let bounds = node.element.box_model_snapshot();
                let bounds = dispatch::event_bounds(arena, target, &bounds);
                below(bounds.x, bounds.y, bounds.height)
            }
        };
        let pointer = dispatch::pointer_data_for_sample(
            PointerSample::default(),
            position,
            data.modifiers,
            Default::default(),
        );
        self.send_context_menu(target, pointer)
    }

    /// F10, or Alt pressed and let go alone, goes to a menu bar in the window
    /// as a key press, whatever has the focus.
    pub(super) fn menu_bar_key(
        &mut self,
        data: KeyEventData,
        pressed: bool,
        outcome: crate::ui::DispatchOutcome,
    ) -> bool {
        let alt = data.key == Key::AltLeft;
        let armed = std::mem::take(&mut self.input_state.menu_key);
        let plain = !data.repeat && !data.is_composing && outcome.allows_default();
        if pressed && alt {
            self.input_state.menu_key = plain && data.modifiers.exactly(Modifiers::ALT);
            return false;
        }
        let asks = match pressed {
            true => plain && data.key == Key::F10 && data.modifiers.keys_only().is_empty(),
            false => alt && armed,
        };
        if !asks || !self.has_host_focus() || self.is_ime_composing() {
            return false;
        }
        let arena = &self.scene.node_arena;
        let bar = arena.iter().find_map(|(key, node)| {
            let is_bar = node.semantic_role() == Some(crate::ui::AriaRole::MenuBar);
            is_bar.then_some(key)
        });
        let Some(bar) = bar.filter(|&key| arena.interactive(key)) else {
            return false;
        };
        let _batch = self.runtime.begin_batch();
        let mut meta = EventMeta::new(bar);
        self.dispatch_scope(|scene, control| {
            let mut event = crate::ui::KeyDownEvent {
                meta: meta.in_scene(scene),
                key: data,
            };
            dispatch::dispatch_key_down_bubble(scene.arena(), bar, &mut event, control)
        });
        let actions = meta.take_viewport_listener_actions();
        self.queue_listener_actions(actions, FocusReason::Keyboard);
        self.sync_focus_dispatch();
        self.request_redraw();
        meta.handled()
    }

    /// Returns whether a menu opened.
    pub(super) fn context_menu_touch(&mut self, target: NodeId, contact: PlatformContact) -> bool {
        if !self.scene.node_arena.interactive(target) {
            return false;
        }
        let sample = PointerSample {
            id: contact.id.pointer_id,
            kind: contact.id.pointer_type,
            timestamp: Some(contact.timestamp),
            pressure: contact.pressure,
        };
        let modifiers = self.current_key_modifiers();
        let pointer = dispatch::pointer_data_for_sample(
            sample,
            contact.position,
            modifiers,
            Default::default(),
        );
        self.send_context_menu(target, pointer)
    }
}

impl ViewportControl<'_> {
    /// Let the user choose files, a folder or a place to save. See
    /// [`EventViewport::show_file_dialog`](crate::ui::EventViewport::show_file_dialog).
    pub fn show_file_dialog(
        &mut self,
        dialog: crate::platform::FileDialog,
        done: impl FnOnce(Vec<crate::platform::FileHandle>) + 'static,
    ) {
        let request = FileDialogRequest::new(dialog, done);
        (self.viewport.pending_platform_requests.file_dialogs).push(request);
    }
}

#[cfg(test)]
mod tests;
