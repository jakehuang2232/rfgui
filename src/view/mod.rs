//! Public view-layer APIs, including host tags, low-level base components, and the viewport.

#[allow(missing_docs)]
pub(crate) mod autoscroll_mark;
pub mod base_component;
pub(crate) mod compositor;
pub mod debug;
pub(crate) mod fiber_work;
pub(crate) mod font_system;
/// Passes with declared resources, for GPU work written outside of the engine.
pub mod frame_graph;
pub mod host_element;
pub(crate) mod image_resource;
pub(crate) mod inline_formatting_context;
pub(crate) mod inline_text_pass_adapter;
pub mod layout;
mod menu;
pub mod node_arena;
pub(crate) mod node_map;
pub(crate) mod paint;
pub(crate) mod popup_stack;
pub(crate) mod raster_cost;
/// What a pass written outside of the engine implements and draws with.
pub mod render_pass;
mod resource_redraw;
#[cfg(all(feature = "renderer-test-support", feature = "background-workers", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use crate::platform::assets::hold_next_resource_load_for_test;
mod renderer_adapter;
#[cfg(test)]
mod renderer_adapter_tests;
pub(crate) mod sampled_texture;
mod screen_table;
pub(crate) mod svg_resource;
mod tags;
/// The retained viewport runtime and platform-facing integration surface.
pub mod viewport;

#[cfg(test)]
pub(crate) mod test_support;

pub use base_component::{TextAreaProjection, TextAreaRenderString};
pub use debug::DebugType;
pub use fiber_work::{ApplyContext, PropApplyOutcome};
pub use font_system::register_font_bytes;
pub use font_system::set_default_font_families;
pub use font_system::set_emoji_font_family;
pub use menu::{MenuBar, MenuLook};
pub use host_element::{
    BuildCtx, HostBuilder, HostElementDescBox, erased_host_builder, host_builder_descriptor,
    host_builder_node, host_builder_of,
};
pub use node_arena::{NodeArena, NodeKey};
pub use renderer_adapter::{
    ElementDescriptor, commit_descriptor_tree, rsx_to_descriptors_with_context,
};
pub use tags::*;
pub use viewport::*;

pub mod gpu_paint;
