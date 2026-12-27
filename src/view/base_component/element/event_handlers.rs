//! What an element does when it gets an event.
//!
//! Any element can listen to any event, but few listen to more than one or
//! two kinds. The handlers are kept in one list that holds only the ones that
//! were registered, so a kind nobody listens to takes no space.

use super::*;

/// The handlers of one element, in the order they were registered.
#[derive(Default)]
pub(super) struct ElementEventHandlers(Vec<ElementHandler>);

impl ElementEventHandlers {
    fn push(&mut self, handler: ElementHandler) {
        // Growing by doubling starts at four, and most elements stop at one.
        self.0.reserve_exact(1);
        self.0.push(handler);
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, ElementHandler> {
        self.0.iter()
    }

    pub(super) fn iter_mut(&mut self) -> std::slice::IterMut<'_, ElementHandler> {
        self.0.iter_mut()
    }
}

/// Makes everything that has to know each kind of event from one table: the
/// handler enum, the RSX prop names and the `Element::on_*` methods.
macro_rules! element_handlers {
    ($($kind:ident, $method:ident, $prop:literal, ($($arg:ty),+);)+) => {
        pub(super) enum ElementHandler {
            $($kind(Box<dyn FnMut($($arg),+)>),)+
        }

        impl ElementHandler {
            /// The RSX prop that registers this kind of handler.
            fn prop(&self) -> &'static str {
                match self {
                    $(Self::$kind(_) => $prop,)+
                }
            }
        }

        /// The RSX props that are event handlers.
        pub(super) const RSX_EVENT_HANDLER_PROPS: &[&str] = &[$($prop),+];

        impl Element {
            $(
                pub fn $method<F>(&mut self, handler: F)
                where
                    F: FnMut($($arg),+) + 'static,
                {
                    self.event_handlers
                        .get_or_insert_with(Default::default)
                        .push(ElementHandler::$kind(Box::new(handler)));
                }
            )+
        }
    };
}

element_handlers! {
    PointerDown, on_pointer_down, "on_pointer_down", (&mut PointerDownEvent, &mut ViewportControl<'_>);
    PointerUp, on_pointer_up, "on_pointer_up", (&mut PointerUpEvent, &mut ViewportControl<'_>);
    PointerMove, on_pointer_move, "on_pointer_move", (&mut PointerMoveEvent, &mut ViewportControl<'_>);
    PointerEnter, on_pointer_enter, "on_pointer_enter", (&mut PointerEnterEvent);
    PointerLeave, on_pointer_leave, "on_pointer_leave", (&mut PointerLeaveEvent);
    Click, on_click, "on_click", (&mut ClickEvent, &mut ViewportControl<'_>);
    ContextMenu, on_context_menu, "on_context_menu", (&mut crate::ui::ContextMenuEvent, &mut ViewportControl<'_>);
    Wheel, on_wheel, "on_wheel", (&mut crate::ui::WheelEvent, &mut ViewportControl<'_>);
    KeyDown, on_key_down, "on_key_down", (&mut KeyDownEvent, &mut ViewportControl<'_>);
    KeyUp, on_key_up, "on_key_up", (&mut KeyUpEvent, &mut ViewportControl<'_>);
    Focus, on_focus, "on_focus", (&mut FocusEvent, &mut ViewportControl<'_>);
    Blur, on_blur, "on_blur", (&mut BlurEvent, &mut ViewportControl<'_>);
    ImeCommit, on_ime_commit, "on_ime_commit", (&mut crate::ui::ImeCommitEvent, &mut ViewportControl<'_>);
    ImeEnabled, on_ime_enabled, "on_ime_enabled", (&mut crate::ui::ImeEnabledEvent, &mut ViewportControl<'_>);
    ImeDisabled, on_ime_disabled, "on_ime_disabled", (&mut crate::ui::ImeDisabledEvent, &mut ViewportControl<'_>);
    DragStart, on_drag_start, "on_drag_start", (&mut crate::ui::DragStartEvent, &mut ViewportControl<'_>);
    DragOver, on_drag_over, "on_drag_over", (&mut crate::ui::DragOverEvent, &mut ViewportControl<'_>);
    DragLeave, on_drag_leave, "on_drag_leave", (&mut crate::ui::DragLeaveEvent, &mut ViewportControl<'_>);
    Drop, on_drop, "on_drop", (&mut crate::ui::DropEvent, &mut ViewportControl<'_>);
    DragEnd, on_drag_end, "on_drag_end", (&mut crate::ui::DragEndEvent, &mut ViewportControl<'_>);
    Copy, on_copy, "on_copy", (&mut crate::ui::CopyEvent, &mut ViewportControl<'_>);
    Cut, on_cut, "on_cut", (&mut crate::ui::CutEvent, &mut ViewportControl<'_>);
    Paste, on_paste, "on_paste", (&mut crate::ui::PasteEvent, &mut ViewportControl<'_>);
}

impl Element {
    /// Removes the handlers that the RSX prop `prop` (`on_click`, …)
    /// registered. Returns whether `prop` is an event handler prop at all, so
    /// `true` also when it had no handler.
    ///
    /// The `on_*` methods add a handler, so updating a prop has to call this
    /// first or the element would keep the old handler next to the new one.
    pub fn clear_rsx_event_handler(&mut self, prop: &str) -> bool {
        if !RSX_EVENT_HANDLER_PROPS.contains(&prop) {
            return false;
        }
        if let Some(handlers) = &mut self.event_handlers {
            handlers.0.retain(|handler| handler.prop() != prop);
        }
        true
    }

    /// How many handlers the RSX prop `prop` registered.
    #[cfg(test)]
    pub(crate) fn rsx_event_handler_count(&self, prop: &str) -> usize {
        self.event_handlers.as_ref().map_or(0, |handlers| {
            handlers
                .iter()
                .filter(|handler| handler.prop() == prop)
                .count()
        })
    }
}
