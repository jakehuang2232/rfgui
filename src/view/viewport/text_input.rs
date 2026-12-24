use super::*;
use crate::platform::ImeCommand;

/// A capability for one composition in one viewport. Equal arena slots,
/// or returning to the same editor later, cannot revive an old generation.
#[derive(Clone, Debug)]
pub struct TextInputSession {
    owner: NodeId,
    generation: Arc<()>,
}

impl TextInputSession {
    pub fn owner(&self) -> NodeId {
        self.owner
    }
}

#[derive(Default)]
pub(super) struct TextInputState {
    session: Option<TextInputSession>,
    // Untagged backends can report an empty preedit immediately before
    // Commit. Keep the owner until the terminal event, even when empty.
    composing: bool,
    reject_next_untagged_commit: bool,
    // Permit the matching TextInput observation only for an accepted commit.
    committed: Option<NodeId>,
    cursor_rect: Option<[f32; 5]>,
    enabled: bool,
}

impl Viewport {
    pub(super) fn active_input_target(&self) -> Option<NodeId> {
        self.focused_node_id()
            .filter(|&key| self.scene.node_arena.interaction_state(key).focusable)
    }

    pub fn is_ime_composing(&self) -> bool {
        self.focus.text.composing
    }

    /// Capture at compositionstart, before queuing asynchronous events.
    pub fn begin_ime_session(&mut self) -> Option<TextInputSession> {
        let owner = self.active_input_target()?;
        self.input_state.keyboard_press = None;
        let session = TextInputSession {
            owner,
            generation: Arc::new(()),
        };
        let state = &mut self.focus.text;
        state.session = Some(session.clone());
        state.reject_next_untagged_commit = false;
        state.committed = None;
        state.composing = true;
        Some(session)
    }

    pub fn is_current_ime_session(&self, session: &TextInputSession) -> bool {
        self.active_input_target() == Some(session.owner)
            && self
                .focus
                .text
                .session
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(&current.generation, &session.generation))
    }

    pub fn dispatch_ime_preedit_for_session(
        &mut self,
        session: &TextInputSession,
        event: &PlatformImePreedit,
    ) -> bool {
        self.is_current_ime_session(session) && self.dispatch_platform_ime_preedit(event)
    }

    /// An empty result cancels. A confirmed result sends the lifecycle
    /// event and its TextInput observation to the same owner, at most once.
    pub fn finish_ime_session(&mut self, session: &TextInputSession, text: String) -> bool {
        if !self.is_current_ime_session(session) {
            return false;
        }
        if text.is_empty() {
            let handled = self.dispatch_ime_preedit_event(String::new(), None);
            self.focus.text.session = None;
            self.focus.text.composing = false;
            return handled;
        }
        let handled = self.dispatch_ime_commit_event(text.clone());
        self.dispatch_text_input_event_full(text, crate::ui::InputType::ImeCommit, false) || handled
    }

    /// Pin the owner before an application callback can move focus.
    pub fn dispatch_app_ime_preedit(&mut self, event: &PlatformImePreedit) -> bool {
        self.begin_host_call();
        let handled = self.app_ime_preedit(event);
        self.flush_platform();
        handled
    }

    fn app_ime_preedit(&mut self, event: &PlatformImePreedit) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(owner) = self.preedit_target(event.text.is_empty()) else {
            return false;
        };
        self.notify_app(&crate::app::AppEvent::ImePreedit(event.clone()));
        self.active_input_target() == Some(owner) && self.dispatch_platform_ime_preedit(event)
    }

    pub(super) fn preedit_target(&mut self, empty: bool) -> Option<NodeId> {
        let owner = self.active_input_target()?;
        if !empty {
            self.input_state.keyboard_press = None;
            if self.focus.text.session.is_none() {
                self.begin_ime_session()?;
            }
        }
        let state = &mut self.focus.text;
        // A clear is idempotent even after cancellation. It neither opens
        // a new generation nor authorizes a following untagged commit.
        state.composing = !empty;
        state.committed = None;
        Some(owner)
    }

    /// Accept one untagged platform commit before notifying the app. A
    /// callback that moves focus cannot forward either event to the new field.
    /// It may also come without a composition, from an emoji panel or
    /// dictation.
    pub fn dispatch_app_ime_commit(&mut self, text: String) -> bool {
        self.begin_host_call();
        let handled = self.app_ime_commit(text);
        self.flush_platform();
        handled
    }

    fn app_ime_commit(&mut self, text: String) -> bool {
        let _batch = self.runtime.begin_batch();
        let Some(target) = self.commit_target() else {
            return false;
        };
        if text.is_empty() {
            return self.dispatch_ime_preedit_event(String::new(), None);
        }
        let input = PlatformTextInput {
            text: text.clone(),
            input_type: crate::platform::PlatformInputType::ImeCommit,
            is_composing: false,
        };
        self.notify_app(&crate::app::AppEvent::TextInput(input.clone()));
        if self.active_input_target() != Some(target) || self.focus.text.committed != Some(target) {
            return false;
        }
        let handled = self.send_ime_commit(target, text);
        self.dispatch_platform_text_input(&input) || handled
    }

    pub(super) fn commit_target(&mut self) -> Option<NodeId> {
        let owner = self.active_input_target()?;
        let state = &mut self.focus.text;
        state.committed = None;
        if std::mem::take(&mut state.reject_next_untagged_commit) {
            return None;
        }
        state.composing = false;
        if state
            .session
            .take()
            .is_some_and(|session| session.owner != owner)
        {
            return None;
        }
        state.committed = Some(owner);
        Some(owner)
    }

    pub(super) fn text_target(&mut self, kind: crate::ui::InputType) -> Option<NodeId> {
        let owner = self.active_input_target()?;
        let committed = self.focus.text.committed.take();
        if kind == crate::ui::InputType::ImeCommit && committed != Some(owner) {
            return None;
        }
        Some(owner)
    }

    pub(super) fn cancel_composition(&mut self) {
        let state = &mut self.focus.text;
        state.reject_next_untagged_commit |= state.session.take().is_some();
        state.composing = false;
        state.committed = None;
    }

    pub(super) fn end_text_input(&mut self) {
        self.cancel_composition();
        if self.focus.text.enabled {
            self.queue_ime_command(ImeCommand::Disable);
        }
    }

    pub(super) fn queue_ime_command(&mut self, command: ImeCommand) {
        match command {
            ImeCommand::Disable => {
                self.cancel_composition();
                self.focus.text.enabled = false;
                self.focus.text.cursor_rect = None;
            }
            _ if !self.has_host_focus() => return,
            ImeCommand::Enable => self.focus.text.enabled = true,
            ImeCommand::SetCursorRect(x, y, w, h) => {
                let rect = [x, y, w, h, self.scale_factor()];
                if self.focus.text.cursor_rect == Some(rect) {
                    return;
                }
                self.focus.text.cursor_rect = Some(rect);
            }
        }
        self.pending_platform_requests.ime_commands.push(command);
    }

    pub(super) fn sync_ime_geometry(&mut self) {
        // An editor may turn read-only, or stop being it, while it has focus.
        let editor = self.active_input_target().and_then(|key| {
            match self.scene.node_arena.get(key)?.element.semantic_text()? {
                crate::ui::SemanticText::Editor { read_only, .. } => Some(!read_only),
                _ => None,
            }
        });
        if let Some(accepts_text) = editor
            && accepts_text != self.focus.text.enabled
        {
            self.queue_ime_command(if accepts_text {
                ImeCommand::Enable
            } else {
                ImeCommand::Disable
            });
        }
        if self.focus.text.enabled
            && let Some((x, y, w, h)) = self.focused_ime_cursor_rect()
        {
            self.queue_ime_command(ImeCommand::SetCursorRect(x, y, w, h));
        }
    }

    /// Read after layout so scrolling and reflow move the candidate window
    /// without requiring another key event. Never search by stable ID.
    pub fn focused_ime_cursor_rect(&self) -> Option<(f32, f32, f32, f32)> {
        let key = self.active_input_target()?;
        let arena = &self.scene.node_arena;
        let (x, y, width, height) = arena.get(key)?.element.ime_cursor_rect_in(arena)?;
        let [dx, dy] = arena.viewport_offset(key);
        Some((x + dx, y + dy, width, height))
    }
}
