//! Layout protocol for custom layout algorithms.
//!
//! A [`LayoutPolicy`] measures and places the in-flow children of an
//! `<Element>` given its `custom_layout` prop; see
//! `docs/design/layout-protocol.md`. The engine's built-in layouts (axis
//! solver, place pipelines) live in crate-private submodules.

pub(crate) mod flex_solver;
pub(crate) mod measure;
pub(crate) mod place;
pub(crate) mod policy;
mod types;

/// The extent a scrolling axis offers its content: large enough to be
/// unbounded in practice while staying finite for the solvers.
pub(crate) const SCROLL_EXPANDED_LIMIT: f32 = 1_000_000.0;

/// What `insets` leave of the `extent` offered to a box sized by its content.
/// Without a bound there is none inside of the insets either.
pub(crate) fn content_extent(extent: f32, insets: f32) -> f32 {
    if extent >= SCROLL_EXPANDED_LIMIT {
        extent
    } else {
        (extent - insets).max(0.0)
    }
}

pub use policy::{
    ChildSpace, CustomLayout, LayoutChild, LayoutChildren, LayoutData, LayoutPolicy, LayoutSpace,
    Size,
};

pub use types::ContentWidths;
pub(crate) use types::{FlexLayoutInfo, LayoutState, LineSizes};
