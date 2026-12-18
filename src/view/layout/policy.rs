//! Public layout protocol: custom layout algorithms for `<Element>`.
//!
//! A [`LayoutPolicy`] decides how the in-flow children of one `<Element>` are
//! measured and where they go. Everything else stays with the element:
//! padding, border, scrolling, clipping, hit testing, invalidation and
//! retained painting. A policy sees its direct children only, through
//! [`LayoutChildren`], and never the node arena or grandchildren.
//!
//! See `docs/design/layout-protocol.md` for the rules and their rationale.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::fmt;
use std::rc::Rc;

use crate::style::Length;
use crate::ui::{FromPropValue, IntoPropValue, PropValue, Rect, SharedPropValue};
use crate::view::base_component::{
    Element, ElementTrait, LayoutConstraints, LayoutPlaceTiming, LayoutPlacement,
    profile_layout_place_time, with_layout_place_profile,
};
use crate::view::layout::ContentWidths;
use crate::view::node_arena::{NodeArena, NodeChange, NodeKey};

/// The largest extent handed to a child. Infinite and larger values are
/// clamped to it, as the engine does for scrolling axes; a space this wide
/// is reported to policies as unbounded.
const UNBOUNDED_EXTENT: f32 = crate::view::layout::SCROLL_EXPANDED_LIMIT;

/// A width and a height in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Horizontal extent.
    pub width: f32,
    /// Vertical extent.
    pub height: f32,
}

impl Size {
    /// A size of zero by zero.
    pub const ZERO: Self = Self {
        width: 0.0,
        height: 0.0,
    };

    /// A size of `width` by `height`.
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// A layout algorithm for the in-flow children of one `<Element>`.
///
/// Attach it with the `custom_layout` prop and [`CustomLayout::new`]. Once
/// attached, it replaces the element's `layout` style for in-flow children.
/// Absolutely positioned children stay with the engine and never appear in
/// [`LayoutChildren`].
///
/// # Purity
///
/// The engine skips `measure` or `place` when nothing they read has changed,
/// and may call `measure` more than once before a `place`. Both methods must
/// therefore depend only on `self`, the children's measurements and the
/// space they are given. Keep state that `place` needs from `measure` in
/// [`Self::Cache`], and do not count calls.
///
/// # Equality
///
/// The engine compares a new policy value with the previous one through
/// `PartialEq`. An equal value keeps the current layout; a different one
/// measures the children again. Compare every field that affects the
/// result.
pub trait LayoutPolicy: PartialEq + 'static {
    /// Intermediate results carried from `measure` to `place`, such as
    /// column widths or row heights.
    ///
    /// The cache lives on the container and persists across frames, so it
    /// can keep allocations. `measure` must overwrite everything `place`
    /// reads; `place` sees the cache written by the most recent `measure` of
    /// the same container.
    type Cache: Default + 'static;

    /// Measures the children and returns the size of the content, without
    /// the container's padding and border.
    ///
    /// The result becomes the container's size only on an axis whose
    /// `width` or `height` is automatic; explicit sizes and `min_*` /
    /// `max_*` constraints follow the usual element rules. Children not
    /// measured here are measured afterwards against the whole `space`, so
    /// [`LayoutChild::size`] is always current in `place`.
    fn measure(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut Self::Cache,
    ) -> Size;

    /// Places every child inside the content box.
    ///
    /// `bounds` is the final size of the content box. It may differ from the
    /// space `measure` saw: a flex parent can stretch, grow or shrink the
    /// container without measuring it again. Children may be measured again
    /// here, before they are placed, to fit the final bounds; the container's
    /// size is settled by then and does not follow a child that grows. Store
    /// the space `measure` used in [`Self::Cache`] and compare it with
    /// `bounds` to tell whether the cached results still apply.
    ///
    /// Coordinates are relative to the top-left corner of the content box;
    /// padding, border, scrolling and the container's position are added by
    /// the engine. A child left unplaced goes to the origin at its measured
    /// size.
    fn place(&self, children: &mut LayoutChildren<'_>, bounds: Size, cache: &mut Self::Cache);

    /// The widths the content can take, without the container's padding
    /// and border, read from the `cache` the latest `measure` wrote. A
    /// parent with a custom layout reads them through
    /// [`LayoutChild::min_content_width`] and
    /// [`LayoutChild::max_content_width`].
    ///
    /// The answer must not depend on the space that `measure` was given:
    /// keep the children's own content widths in the cache and combine
    /// them here. Return `None`, the default, when the policy cannot tell,
    /// for example when one of its children could not.
    fn content_widths(&self, cache: &Self::Cache) -> Option<ContentWidths> {
        let _ = cache;
        None
    }

    /// The distance from the top of the content box to the baseline of the
    /// first line of text, read from the `cache` the latest `measure` or
    /// `place` wrote; see [`LayoutChild::first_baseline`]. `None`, the
    /// default, when the content has no text or the policy cannot tell.
    fn first_baseline(&self, cache: &Self::Cache) -> Option<f32> {
        let _ = cache;
        None
    }
}

/// The space a container offers its content during [`LayoutPolicy::measure`].
///
/// Extents exclude the container's padding and border. An axis is definite
/// when the container's size on it does not depend on its content: it has
/// an explicit `width` or `height` and does not scroll. Automatic sizes and
/// scrolling axes are indefinite, and the extent is then an upper bound
/// rather than a size to fill. An axis with no bound at all, such as a
/// scrolling one, has an infinite extent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutSpace {
    width: f32,
    height: f32,
    width_is_definite: bool,
    height_is_definite: bool,
    viewport: Size,
    percent_base_width: Option<f32>,
    percent_base_height: Option<f32>,
}

impl LayoutSpace {
    /// Builds the space for one container. `percent_base_*` is what the
    /// children's percentage sizes resolve against.
    pub(crate) fn new(
        width: f32,
        height: f32,
        width_is_definite: bool,
        height_is_definite: bool,
        viewport: Size,
        percent_base_width: Option<f32>,
        percent_base_height: Option<f32>,
    ) -> Self {
        Self {
            width: sanitize_extent(width),
            height: sanitize_extent(height),
            width_is_definite,
            height_is_definite,
            viewport,
            percent_base_width,
            percent_base_height,
        }
    }

    /// The available content width; `f32::INFINITY` when unbounded.
    pub fn width(&self) -> f32 {
        unbounded_as_infinity(self.width)
    }

    /// The available content height; `f32::INFINITY` when unbounded.
    pub fn height(&self) -> f32 {
        unbounded_as_infinity(self.height)
    }

    /// Whether the content width is fixed rather than an upper bound.
    pub fn width_is_definite(&self) -> bool {
        self.width_is_definite
    }

    /// Whether the content height is fixed rather than an upper bound.
    pub fn height_is_definite(&self) -> bool {
        self.height_is_definite
    }

    /// The size of the viewport, which `vw` and `vh` lengths refer to.
    pub fn viewport(&self) -> Size {
        self.viewport
    }

    /// Converts `length` to logical pixels. Percentages refer to
    /// `percent_base`; `vw` and `vh` to [`Self::viewport`]. A length that
    /// cannot be resolved is zero.
    pub fn resolve(&self, length: Length, percent_base: f32) -> f32 {
        length
            .resolve_with_base(
                Some(percent_base),
                self.viewport.width,
                self.viewport.height,
            )
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    }

    /// The whole space, offered to one child.
    pub fn child_space(&self) -> ChildSpace {
        ChildSpace::new(self.width(), self.height())
    }
}

/// The space offered to one child by [`LayoutChild::measure`].
///
/// The child sizes itself within these maxima, following its own `width`,
/// `height` and constraints. Text wraps to `max_width` when the container's
/// width is known. Negative and NaN extents count as zero; infinite ones as
/// unbounded.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChildSpace {
    /// The widest the child may be.
    pub max_width: f32,
    /// The tallest the child may be.
    pub max_height: f32,
}

impl ChildSpace {
    /// A space of at most `max_width` by `max_height`.
    pub const fn new(max_width: f32, max_height: f32) -> Self {
        Self {
            max_width,
            max_height,
        }
    }
}

/// A [`LayoutPolicy`] in a form that can be passed as the `custom_layout`
/// prop of `<Element>`.
///
/// Two values are equal when they hold policies of the same type that
/// compare equal, so rebuilding an unchanged policy on every render keeps
/// the current layout.
#[derive(Clone)]
pub struct CustomLayout(Rc<dyn ErasedPolicy>);

impl CustomLayout {
    /// Wraps `policy`.
    pub fn new<P: LayoutPolicy>(policy: P) -> Self {
        Self(Rc::new(policy))
    }

    /// Whether `cache` holds this policy's cache type.
    pub(crate) fn cache_matches(&self, cache: &Option<Box<dyn Any>>) -> bool {
        self.0.cache_matches(cache)
    }

    /// The policy's content widths from `cache`; `None` without a cache of
    /// its type or when it reports non-finite or negative widths.
    pub(crate) fn content_widths(&self, cache: &Option<Box<dyn Any>>) -> Option<ContentWidths> {
        let widths = self.0.content_widths_erased(cache.as_deref()?)?;
        let valid = widths.min.is_finite() && widths.max.is_finite() && widths.min >= 0.0;
        valid.then(|| ContentWidths::new(widths.min.min(widths.max), widths.max))
    }

    /// The policy's first baseline in its content box, from `cache`.
    pub(crate) fn first_baseline(&self, cache: &Option<Box<dyn Any>>) -> Option<f32> {
        self.0
            .first_baseline_erased(cache.as_deref()?)
            .filter(|baseline| baseline.is_finite() && *baseline >= 0.0)
    }
}

impl PartialEq for CustomLayout {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.eq_erased(other.0.as_ref())
    }
}

impl fmt::Debug for CustomLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("CustomLayout")
            .field(&self.0.type_name())
            .finish()
    }
}

impl IntoPropValue for CustomLayout {
    fn into_prop_value(self) -> PropValue {
        PropValue::Shared(SharedPropValue::with_value_eq(
            Rc::new(self),
            |old, new| match (
                old.downcast_ref::<CustomLayout>(),
                new.downcast_ref::<CustomLayout>(),
            ) {
                (Some(old), Some(new)) => old == new,
                _ => false,
            },
        ))
    }
}

impl FromPropValue for CustomLayout {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        if let PropValue::Shared(shared) = value
            && let Ok(layout) = shared.into_inner().downcast::<CustomLayout>()
        {
            return Ok(CustomLayout::clone(&layout));
        }
        Err("expected a CustomLayout".into())
    }
}

/// Data a child carries for its parent's [`LayoutPolicy`], such as a column
/// span. Pass it as the `layout_data` prop of `<Element>` and read it with
/// [`LayoutChild::data`].
///
/// Two values are equal when they hold values of the same type that compare
/// equal. Changing it measures the parent again.
#[derive(Clone)]
pub struct LayoutData(Rc<dyn ErasedData>);

impl LayoutData {
    /// Wraps `value`.
    pub fn new<T: PartialEq + 'static>(value: T) -> Self {
        Self(Rc::new(value))
    }

    /// The wrapped value, when it is a `T`.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.0.as_any().downcast_ref::<T>()
    }
}

impl PartialEq for LayoutData {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.0.eq_erased(other.0.as_ref())
    }
}

impl fmt::Debug for LayoutData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LayoutData")
            .field(&self.0.type_name())
            .finish()
    }
}

impl IntoPropValue for LayoutData {
    fn into_prop_value(self) -> PropValue {
        PropValue::Shared(SharedPropValue::with_value_eq(
            Rc::new(self),
            |old, new| match (
                old.downcast_ref::<LayoutData>(),
                new.downcast_ref::<LayoutData>(),
            ) {
                (Some(old), Some(new)) => old == new,
                _ => false,
            },
        ))
    }
}

impl FromPropValue for LayoutData {
    fn from_prop_value(value: PropValue) -> Result<Self, String> {
        if let PropValue::Shared(shared) = value
            && let Ok(data) = shared.into_inner().downcast::<LayoutData>()
        {
            return Ok(LayoutData::clone(&data));
        }
        Err("expected a LayoutData".into())
    }
}

/// The in-flow children of a container, in child order.
///
/// Components expand to the hosts they render and fragments are flattened,
/// so these are the container's direct host children. Absolutely positioned
/// children are not included; the engine places them.
pub struct LayoutChildren<'a> {
    arena: RefCell<&'a mut NodeArena>,
    keys: &'a [NodeKey],
    space: LayoutSpace,
    /// `Some` while placing; measuring has nowhere to place children.
    placement: Option<LayoutPlacement>,
    measured: Box<[Cell<bool>]>,
    placed: Box<[Cell<bool>]>,
}

impl<'a> LayoutChildren<'a> {
    fn new(
        arena: &'a mut NodeArena,
        keys: &'a [NodeKey],
        space: LayoutSpace,
        placement: Option<LayoutPlacement>,
    ) -> Self {
        Self {
            arena: RefCell::new(arena),
            keys,
            space,
            placement,
            measured: keys.iter().map(|_| Cell::new(false)).collect(),
            placed: keys.iter().map(|_| Cell::new(false)).collect(),
        }
    }

    /// The number of children.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Whether there are no children.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The child at `index`, or `None` past the end.
    pub fn get(&self, index: usize) -> Option<LayoutChild<'_>> {
        (index < self.keys.len()).then(|| LayoutChild::new(self, index))
    }

    /// The children in order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = LayoutChild<'_>> + '_ {
        (0..self.keys.len()).map(move |index| LayoutChild::new(self, index))
    }

    fn constraints(&self, space: ChildSpace) -> LayoutConstraints {
        LayoutConstraints {
            max_width: sanitize_extent(space.max_width),
            max_height: sanitize_extent(space.max_height),
            viewport_width: self.space.viewport.width,
            viewport_height: self.space.viewport.height,
            percent_base_width: self.space.percent_base_width,
            percent_base_height: self.space.percent_base_height,
        }
    }

    fn measure_child(&self, index: usize, space: ChildSpace) {
        let constraints = self.constraints(space);
        let mut arena = self.arena.borrow_mut();
        crate::view::layout::measure::measure_child_if_needed(
            &mut arena,
            self.keys[index],
            constraints,
        );
        self.measured[index].set(true);
    }

    fn place_child(&self, index: usize, x: f32, y: f32, size: Option<Size>) {
        let Some(placement) = self.placement else {
            warn_once(Misuse::PlacedWhileMeasuring);
            return;
        };
        if self.placed[index].replace(true) {
            warn_once(Misuse::PlacedTwice);
        }
        let key = self.keys[index];
        let (x, y) = (sanitize_coordinate(x), sanitize_coordinate(y));
        let size =
            size.map(|size| Size::new(sanitize_extent(size.width), sanitize_extent(size.height)));
        let mut arena = self.arena.borrow_mut();
        arena.with_element_taken_classified(key, |child, arena| {
            let element = child.as_any_mut().downcast_mut::<Element>();
            match size {
                Some(size) => {
                    if let Some(element) = element {
                        element.restore_reusable_assignment([Some(size.width), Some(size.height)]);
                    }
                    child.set_layout_width(size.width);
                    child.set_layout_height(size.height);
                }
                // Keeping the measured size drops any size an earlier
                // placement assigned.
                None => {
                    if let Some(element) = element {
                        element.release_reusable_assignment();
                    }
                }
            }
            child.set_layout_offset(x, y);
            match Element::in_flow_placement_skip_failure(child.as_ref(), key, arena, placement) {
                None => {
                    with_layout_place_profile(|profile| profile.skipped_child_place_calls += 1);
                    ((), None)
                }
                Some(reason) => {
                    with_layout_place_profile(|profile| {
                        profile.placement_skip_failures.record(reason);
                        profile.child_place_calls += 1;
                    });
                    profile_layout_place_time(LayoutPlaceTiming::ChildPlace, || {
                        child.place(placement, arena)
                    });
                    // A place that found nothing to do leaves the node as it
                    // was, so later passes keep their observations of it.
                    let unchanged = child
                        .as_any_mut()
                        .downcast_mut::<Element>()
                        .is_some_and(Element::take_place_was_clean);
                    ((), (!unchanged).then_some(NodeChange::Mutation))
                }
            }
        });
    }

    fn with_child<R>(&self, index: usize, f: impl FnOnce(&dyn ElementTrait) -> R) -> Option<R> {
        let arena = self.arena.borrow();
        let node = arena.get(self.keys[index])?;
        Some(f(&**node.element))
    }

    /// Measures every child the policy left unmeasured against the whole
    /// space, so each child's size is current before placement.
    fn measure_remaining(&self) {
        for index in 0..self.keys.len() {
            if !self.measured[index].get() {
                self.measure_child(index, self.space.child_space());
            }
        }
    }

    /// Places every child the policy left unplaced at the origin, at its
    /// measured size.
    fn place_remaining(&self) {
        for index in 0..self.keys.len() {
            if !self.placed[index].get() {
                warn_once(Misuse::LeftUnplaced);
                self.place_child(index, 0.0, 0.0, None);
            }
        }
    }
}

impl ChildAccess for LayoutChildren<'_> {
    fn measure(&self, index: usize, space: ChildSpace) -> Size {
        self.measure_child(index, space);
        self.size(index)
    }

    fn size(&self, index: usize) -> Size {
        self.with_child(index, |child| {
            let (width, height) = child.measured_size();
            Size::new(width.max(0.0), height.max(0.0))
        })
        .unwrap_or(Size::ZERO)
    }

    fn place(&self, index: usize, x: f32, y: f32, size: Option<Size>) {
        self.place_child(index, x, y, size);
    }

    fn data(&self, index: usize) -> Option<LayoutData> {
        self.with_child(index, |child| child.layout_data().cloned())
            .flatten()
    }

    fn content_widths(&self, index: usize) -> Option<ContentWidths> {
        // While measuring, an unmeasured child is measured first, as it
        // would be after the policy returns.
        if self.placement.is_none() && !self.measured[index].get() {
            self.measure_child(index, self.space.child_space());
        }
        let arena = self.arena.borrow();
        let widths = arena
            .get(self.keys[index])?
            .element
            .content_widths(&arena)
            .filter(|widths| widths.min.is_finite() && widths.max.is_finite())?;
        let max = widths.max.max(0.0);
        Some(ContentWidths {
            min: widths.min.clamp(0.0, max),
            max,
        })
    }

    fn first_baseline(&self, index: usize) -> Option<f32> {
        // While measuring, an unmeasured child is measured first, as it
        // would be after the policy returns.
        if self.placement.is_none() && !self.measured[index].get() {
            self.measure_child(index, self.space.child_space());
        }
        let arena = self.arena.borrow();
        let baseline = arena
            .get(self.keys[index])?
            .element
            .first_baseline(&arena)?;
        (baseline.is_finite() && baseline >= 0.0).then_some(baseline)
    }

    fn auto_size(&self, index: usize) -> (bool, bool) {
        self.with_child(index, |child| {
            let props = child.flex_props();
            (
                props.allows_cross_stretch_when_col,
                props.allows_cross_stretch_when_row,
            )
        })
        .unwrap_or((false, false))
    }
}

/// One child of a container, as seen by its [`LayoutPolicy`].
pub struct LayoutChild<'c> {
    owner: &'c dyn ChildAccess,
    index: usize,
    data: OnceCell<Option<LayoutData>>,
}

impl<'c> LayoutChild<'c> {
    fn new(owner: &'c dyn ChildAccess, index: usize) -> Self {
        Self {
            owner,
            index,
            data: OnceCell::new(),
        }
    }

    /// The child's position among the in-flow children.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Measures the child within `space` and returns its size.
    ///
    /// The child can be measured more than once, for example at its natural
    /// width and then at a narrower width so its text wraps; the latest
    /// measurement counts. The engine reuses the previous result when
    /// nothing has changed.
    ///
    /// Measuring is allowed in [`LayoutPolicy::place`] too, to fit the final
    /// bounds; measure a child before placing it, since measuring resets the
    /// size a placement assigned. The container keeps its size.
    pub fn measure(&self, space: ChildSpace) -> Size {
        self.owner.measure(self.index, space)
    }

    /// The child's size from its latest measurement. Once [`Self::place`]
    /// has given an element a size, that size; while a size transition runs
    /// on the child, the size of the current frame.
    pub fn size(&self) -> Size {
        self.owner.size(self.index)
    }

    /// Places the child at `rect`, in content-box coordinates, and gives it
    /// that size.
    ///
    /// The size replaces the child's own `width`, `height`, `min_*` and
    /// `max_*` for this placement, so stretch only children whose size is
    /// automatic ([`Self::width_is_auto`], [`Self::height_is_auto`]). Size
    /// transitions on the child animate towards it. Ignored during
    /// [`LayoutPolicy::measure`]; placing a child twice keeps the second
    /// placement.
    pub fn place(&self, rect: Rect) {
        self.owner.place(
            self.index,
            rect.x,
            rect.y,
            Some(Size::new(rect.width, rect.height)),
        );
    }

    /// Places the child with its top-left corner at `(x, y)`, in content-box
    /// coordinates, at the size it measured. Otherwise as [`Self::place`].
    pub fn place_at(&self, x: f32, y: f32) {
        self.owner.place(self.index, x, y, None);
    }

    /// The narrowest width the child can take without its content
    /// overflowing, border box included: for text, the longest piece that
    /// cannot wrap, such as the longest word. A child with an explicit
    /// width reports that width; `min_width` and `max_width` apply.
    ///
    /// Like [`Self::size`], it follows the latest measurement, but not the
    /// width it was measured at: a child measured narrower still reports
    /// its content's widths. During [`LayoutPolicy::measure`], a child not
    /// measured yet is first measured against the whole space. Asking does
    /// not measure again or change the child.
    ///
    /// `None` when the child cannot tell, such as a container with its own
    /// custom layout, or a container holding such a child; then
    /// [`Self::max_content_width`] is `None` too. Its last [`Self::size`]
    /// is not a substitute: it follows the width the child was measured
    /// at. A policy that needs the natural width of such a child measures
    /// it against a wide enough space and reads [`Self::size`].
    pub fn min_content_width(&self) -> Option<f32> {
        self.owner
            .content_widths(self.index)
            .map(|widths| widths.min)
    }

    /// The width the child takes when nothing in it wraps, border box
    /// included. Otherwise as [`Self::min_content_width`]: `None` exactly
    /// when it is, and never less than it.
    pub fn max_content_width(&self) -> Option<f32> {
        self.owner
            .content_widths(self.index)
            .map(|widths| widths.max)
    }

    /// The distance from the top of the child's border box to the baseline
    /// of its first line of text, to align children of different font sizes
    /// on a common baseline. `None` when the child has no text or cannot
    /// tell, such as an image or a container with its own custom layout.
    ///
    /// A container reports the baseline of its first in-flow child that has
    /// one (in a row, on its first line only), shifted by where its layout
    /// puts that child and by its own top border and padding. Follows the
    /// latest measurement as [`Self::min_content_width`] does; asking does
    /// not measure again or change the child.
    pub fn first_baseline(&self) -> Option<f32> {
        self.owner.first_baseline(self.index)
    }

    /// The child's `layout_data`, when it holds a `T`.
    pub fn data<T: 'static>(&self) -> Option<&T> {
        self.data
            .get_or_init(|| self.owner.data(self.index))
            .as_ref()
            .and_then(LayoutData::get::<T>)
    }

    /// Whether the child's width is automatic, so the policy may stretch it.
    /// Text and elements without an explicit `width` are; images are not.
    pub fn width_is_auto(&self) -> bool {
        self.owner.auto_size(self.index).0
    }

    /// Whether the child's height is automatic, so the policy may stretch
    /// it. Text and elements without an explicit `height` are; images are
    /// not.
    pub fn height_is_auto(&self) -> bool {
        self.owner.auto_size(self.index).1
    }
}

/// Operations a [`LayoutChild`] forwards to its [`LayoutChildren`]. A trait
/// object, so a child handle carries one lifetime only.
trait ChildAccess {
    fn measure(&self, index: usize, space: ChildSpace) -> Size;
    fn size(&self, index: usize) -> Size;
    fn place(&self, index: usize, x: f32, y: f32, size: Option<Size>);
    fn data(&self, index: usize) -> Option<LayoutData>;
    fn auto_size(&self, index: usize) -> (bool, bool);
    fn content_widths(&self, index: usize) -> Option<ContentWidths>;
    fn first_baseline(&self, index: usize) -> Option<f32>;
}

/// Type-erased [`LayoutPolicy`]: owns the cache downcast and the equality
/// across policy types.
trait ErasedPolicy {
    fn as_any(&self) -> &dyn Any;
    fn eq_erased(&self, other: &dyn ErasedPolicy) -> bool;
    fn type_name(&self) -> &'static str;
    fn cache_matches(&self, cache: &Option<Box<dyn Any>>) -> bool;
    fn measure_erased(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut Option<Box<dyn Any>>,
    ) -> Size;
    fn place_erased(
        &self,
        children: &mut LayoutChildren<'_>,
        bounds: Size,
        cache: &mut Option<Box<dyn Any>>,
    );
    fn content_widths_erased(&self, cache: &dyn Any) -> Option<ContentWidths>;
    fn first_baseline_erased(&self, cache: &dyn Any) -> Option<f32>;
}

impl<P: LayoutPolicy> ErasedPolicy for P {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_erased(&self, other: &dyn ErasedPolicy) -> bool {
        other.as_any().downcast_ref::<P>() == Some(self)
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<P>()
    }

    fn cache_matches(&self, cache: &Option<Box<dyn Any>>) -> bool {
        cache.as_ref().is_some_and(|cache| cache.is::<P::Cache>())
    }

    fn measure_erased(
        &self,
        children: &mut LayoutChildren<'_>,
        space: LayoutSpace,
        cache: &mut Option<Box<dyn Any>>,
    ) -> Size {
        let mut typed = cache
            .take()
            .and_then(|cache| cache.downcast::<P::Cache>().ok())
            .unwrap_or_default();
        let size = self.measure(children, space, &mut typed);
        *cache = Some(typed as Box<dyn Any>);
        size
    }

    fn place_erased(
        &self,
        children: &mut LayoutChildren<'_>,
        bounds: Size,
        cache: &mut Option<Box<dyn Any>>,
    ) {
        let Some(cache) = cache
            .as_mut()
            .and_then(|cache| cache.downcast_mut::<P::Cache>())
        else {
            return;
        };
        self.place(children, bounds, cache);
    }

    fn content_widths_erased(&self, cache: &dyn Any) -> Option<ContentWidths> {
        self.content_widths(cache.downcast_ref::<P::Cache>()?)
    }

    fn first_baseline_erased(&self, cache: &dyn Any) -> Option<f32> {
        self.first_baseline(cache.downcast_ref::<P::Cache>()?)
    }
}

trait ErasedData {
    fn as_any(&self) -> &dyn Any;
    fn eq_erased(&self, other: &dyn ErasedData) -> bool;
    fn type_name(&self) -> &'static str;
}

impl<T: PartialEq + 'static> ErasedData for T {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn eq_erased(&self, other: &dyn ErasedData) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
}

/// Runs the policy's `measure` over `keys`, the container's in-flow
/// children, then measures any child it skipped. Returns the content size.
pub(crate) fn measure_children(
    layout: &CustomLayout,
    cache: &mut Option<Box<dyn Any>>,
    arena: &mut NodeArena,
    keys: &[NodeKey],
    space: LayoutSpace,
) -> Size {
    let mut children = LayoutChildren::new(arena, keys, space, None);
    let size = layout.0.measure_erased(&mut children, space, cache);
    children.measure_remaining();
    if !(size.width.is_finite() && size.height.is_finite()) || size.width < 0.0 || size.height < 0.0
    {
        warn_once(Misuse::InvalidContentSize);
    }
    Size::new(sanitize_extent(size.width), sanitize_extent(size.height))
}

/// Runs the policy's `place` over `keys` within `bounds`, then places any
/// child it skipped. Without a cache from a previous `measure`, measures
/// first against `space`.
pub(crate) fn place_children(
    layout: &CustomLayout,
    cache: &mut Option<Box<dyn Any>>,
    arena: &mut NodeArena,
    keys: &[NodeKey],
    space: LayoutSpace,
    bounds: Size,
    placement: LayoutPlacement,
) {
    if !layout.cache_matches(cache) {
        measure_children(layout, cache, arena, keys, space);
    }
    let mut children = LayoutChildren::new(arena, keys, space, Some(placement));
    let bounds = Size::new(
        sanitize_extent(bounds.width),
        sanitize_extent(bounds.height),
    );
    layout.0.place_erased(&mut children, bounds, cache);
    children.place_remaining();
}

fn sanitize_extent(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, UNBOUNDED_EXTENT)
    }
}

fn unbounded_as_infinity(extent: f32) -> f32 {
    if extent >= UNBOUNDED_EXTENT {
        f32::INFINITY
    } else {
        extent
    }
}

fn sanitize_coordinate(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[derive(Clone, Copy)]
enum Misuse {
    LeftUnplaced,
    PlacedTwice,
    PlacedWhileMeasuring,
    InvalidContentSize,
}

/// Reports a policy misuse once per kind and process, in debug builds only.
fn warn_once(misuse: Misuse) {
    #[cfg(debug_assertions)]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        static WARNED: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
        let (slot, message) = match misuse {
            Misuse::LeftUnplaced => (
                0,
                "a child was left unplaced; it goes to the origin at its measured size",
            ),
            Misuse::PlacedTwice => (1, "a child was placed twice; the last placement wins"),
            Misuse::PlacedWhileMeasuring => (2, "a child was placed during measure; ignored"),
            Misuse::InvalidContentSize => (
                3,
                "measure returned a negative or non-finite size; it was clamped",
            ),
        };
        if !WARNED[slot].swap(true, Ordering::Relaxed) {
            eprintln!("[warn] layout policy: {message}");
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = misuse;
}

#[cfg(test)]
mod tests;
