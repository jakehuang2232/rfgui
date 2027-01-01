//! Public UI authoring APIs for RSX components, events, state, and rendering.

pub(crate) mod component;
mod context;
mod error_boundary;
mod event;
mod focus;
mod host_state;
mod menu;
mod shortcut;
pub use focus::{FocusRing, InputModality, KeyboardActivation, RovingFocus};
pub use host_state::use_platform;
pub(crate) use host_state::{AutoscrollMark, HostState, Observed, OpenContextMenu, ShownMenu};
pub use menu::{Menu, MenuEntry, MenuEvent, MenuItem, StandardItem};
pub use shortcut::{DefaultShortcut, Shortcut, ShortcutMap};
mod node_id;
mod semantics;
pub use semantics::{AdjustHandler, Adjustment, SemanticText, Semantics};
mod memo;
mod node_command;
pub use node_command::NodeHandle;
pub(crate) use node_command::{CommandTarget, NodeAction, NodeCommand};
mod node_ref;
mod scope;
pub(crate) use scope::SCOPE_PROP;
pub use scope::{Scope, ScopeProps, ScopeValues, scope_node};
mod scroll_window;
pub use scroll_window::{VerticalScrollWindow, use_fixed_rows, use_measured_rows};
pub(crate) mod work_profile;
pub use work_profile::{UiWorkProfile, profile_ui_work};
mod place;
mod provider;
mod reconciler;
mod render_backend;
mod rsx_tree;
mod runtime;
mod state;
mod undo;
mod use_viewport;

pub use component::*;
pub use context::{provide_context_node, use_context, use_context_expect, with_pushed_context_raw};
pub(crate) use error_boundary::run_callback;
pub use error_boundary::{
    ErrorBoundary, ErrorBoundaryHandle, ErrorBoundaryProps, RenderError, ResetKey,
    catch_render_node,
};
pub use event::*;
pub use memo::{Callback, use_callback, use_memo};
pub use node_id::{AriaRole, EventTarget, NodeId, NodeState, Rect};
pub use node_ref::NodeRef;
pub use provider::{Provider, ProviderProps};
pub use reconciler::*;
pub use render_backend::*;
pub use rfgui_rsx::{component, props, rsx};
pub use rsx_tree::*;
pub use runtime::*;
pub use state::*;
pub(crate) use state::{
    UndoSource, defer_node_commands, has_queued_commands, now, push_node_command,
    take_node_commands, take_undo_requests,
};
pub use undo::{UndoCommand, UndoContext, UndoKeys, UndoManager, UndoManagerProps, UndoResult};
pub(crate) use undo::{UndoDirection, UndoHistory, UndoNode, WeakUndoHistory};
pub use use_viewport::{ViewportAction, ViewportHandle, drain_viewport_actions, use_viewport};
