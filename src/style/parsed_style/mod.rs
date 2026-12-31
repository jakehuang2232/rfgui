#![allow(missing_docs)]

//! Typed parsed-style declarations accepted by RSX and style construction APIs.

use crate::style::backdrop::Backdrop;
use crate::style::background::Background;
use crate::style::color::{Color, ColorLike, IntoColor, OklchColor, StyleColor};
use crate::style::gradient::Gradient;

use std::marker::PhantomData;
use std::ops::Add;
use std::rc::Rc;
use std::sync::Arc;

// Catalog of CSS-style property keys. Several variants are matched in the
// cascade but not yet produced by the schema → parsed conversion path; kept
// here so adding a new schema field doesn't require simultaneously expanding
// this enum.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PropertyId {
    Layout,
    Flex,
    Position,
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    Gap,
    ScrollDirection,
    Overflow,
    ScrollbarTheme,
    Cursor,
    Color,
    BackgroundColor,
    BackgroundImage,
    BorderImage,
    FontFamily,
    FontSize,
    FontWeight,
    FontVariant,
    LineHeight,
    TextWrap,
    BorderRadius,
    BorderTopLeftRadius,
    BorderTopRightRadius,
    BorderBottomRightRadius,
    BorderBottomLeftRadius,
    BorderWidth,
    BorderColor,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    Opacity,
    BoxShadow,
    Backdrop,
    Transform,
    TransformOrigin,
    BackfaceVisibility,
    IgnorePointer,
    Transition,
    Animator,
    VerticalAlign,
    TextAlign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransitionProperty {
    All,
    Position,
    PositionX,
    PositionY,
    X,
    Y,
    Width,
    Height,
    Gap,
    Padding,
    BorderWidth,
    BorderColor,
    BorderRadius,
    Opacity,
    BackgroundColor,
    Color,
    BoxShadow,
    Backdrop,
    Transform,
    TransformOrigin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionTiming {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    Count(u32),
    Infinite,
}

impl Repeat {
    pub const fn once() -> Self {
        Self::Count(1)
    }

    pub const fn times(count: u32) -> Self {
        Self::Count(count)
    }

    pub const fn infinite() -> Self {
        Self::Infinite
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillMode {
    None,
    Forwards,
    Backwards,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Running,
    Paused,
}

pub trait IntoAnimationStyle {
    fn into_animation_style(self) -> Style;
}

impl IntoAnimationStyle for Style {
    fn into_animation_style(self) -> Style {
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Keyframe {
    progress: f32,
    style: Style,
}

impl Keyframe {
    pub fn new<T>(progress: f32, style: T) -> Self
    where
        T: IntoAnimationStyle,
    {
        assert!(
            (0.0..=1.0).contains(&progress),
            "animation keyframe progress must be within 0.0..=1.0"
        );
        Self {
            progress,
            style: style.into_animation_style(),
        }
    }

    pub const fn progress(&self) -> f32 {
        self.progress
    }

    pub fn style(&self) -> &Style {
        &self.style
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    keyframes: Vec<Keyframe>,
    duration_ms: Option<u32>,
    delay_ms: Option<i32>,
    timing: Option<TransitionTiming>,
    repeat: Option<Repeat>,
    direction: Option<Direction>,
    fill_mode: Option<FillMode>,
    play_state: Option<PlayState>,
}

impl Animation {
    pub fn new<const N: usize>(keyframes: [Keyframe; N]) -> Self {
        let mut keyframes = keyframes.to_vec();
        keyframes.sort_by(|lhs, rhs| lhs.progress.total_cmp(&rhs.progress));
        Self {
            keyframes,
            duration_ms: None,
            delay_ms: None,
            timing: None,
            repeat: None,
            direction: None,
            fill_mode: None,
            play_state: None,
        }
    }

    pub fn keyframes(&self) -> &[Keyframe] {
        &self.keyframes
    }

    pub const fn duration(mut self, duration_ms: u32) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub const fn delay(mut self, delay_ms: i32) -> Self {
        self.delay_ms = Some(delay_ms);
        self
    }

    pub const fn timing(mut self, timing: TransitionTiming) -> Self {
        self.timing = Some(timing);
        self
    }

    pub const fn linear(self) -> Self {
        self.timing(TransitionTiming::Linear)
    }

    pub const fn ease_in(self) -> Self {
        self.timing(TransitionTiming::EaseIn)
    }

    pub const fn ease_out(self) -> Self {
        self.timing(TransitionTiming::EaseOut)
    }

    pub const fn ease_in_out(self) -> Self {
        self.timing(TransitionTiming::EaseInOut)
    }

    pub const fn repeat(mut self, repeat: Repeat) -> Self {
        self.repeat = Some(repeat);
        self
    }

    pub const fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    pub const fn fill_mode(mut self, fill_mode: FillMode) -> Self {
        self.fill_mode = Some(fill_mode);
        self
    }

    pub const fn play_state(mut self, play_state: PlayState) -> Self {
        self.play_state = Some(play_state);
        self
    }

    pub const fn duration_ms(&self) -> Option<u32> {
        self.duration_ms
    }

    pub const fn delay_ms(&self) -> Option<i32> {
        self.delay_ms
    }

    pub const fn timing_value(&self) -> Option<TransitionTiming> {
        self.timing
    }

    pub const fn repeat_value(&self) -> Option<Repeat> {
        self.repeat
    }

    pub const fn direction_value(&self) -> Option<Direction> {
        self.direction
    }

    pub const fn fill_mode_value(&self) -> Option<FillMode> {
        self.fill_mode
    }

    pub const fn play_state_value(&self) -> Option<PlayState> {
        self.play_state
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animator {
    animations: Vec<Animation>,
    duration_ms: Option<u32>,
    delay_ms: Option<i32>,
    timing: Option<TransitionTiming>,
    repeat: Option<Repeat>,
    direction: Option<Direction>,
    fill_mode: Option<FillMode>,
    play_state: Option<PlayState>,
}

impl Animator {
    pub fn new<const N: usize>(animations: [Animation; N]) -> Self {
        Self {
            animations: animations.to_vec(),
            duration_ms: None,
            delay_ms: None,
            timing: None,
            repeat: None,
            direction: None,
            fill_mode: None,
            play_state: None,
        }
    }

    pub fn animations(&self) -> &[Animation] {
        &self.animations
    }

    pub fn from_vec(animations: Vec<Animation>) -> Self {
        Self {
            animations,
            duration_ms: None,
            delay_ms: None,
            timing: None,
            repeat: None,
            direction: None,
            fill_mode: None,
            play_state: None,
        }
    }

    pub const fn duration(mut self, duration_ms: u32) -> Self {
        self.duration_ms = Some(duration_ms);
        self
    }

    pub const fn delay(mut self, delay_ms: i32) -> Self {
        self.delay_ms = Some(delay_ms);
        self
    }

    pub const fn timing(mut self, timing: TransitionTiming) -> Self {
        self.timing = Some(timing);
        self
    }

    pub const fn repeat(mut self, repeat: Repeat) -> Self {
        self.repeat = Some(repeat);
        self
    }

    pub const fn direction(mut self, direction: Direction) -> Self {
        self.direction = Some(direction);
        self
    }

    pub const fn fill_mode(mut self, fill_mode: FillMode) -> Self {
        self.fill_mode = Some(fill_mode);
        self
    }

    pub const fn play_state(mut self, play_state: PlayState) -> Self {
        self.play_state = Some(play_state);
        self
    }

    pub const fn linear(self) -> Self {
        self.timing(TransitionTiming::Linear)
    }

    pub const fn ease_in(self) -> Self {
        self.timing(TransitionTiming::EaseIn)
    }

    pub const fn ease_out(self) -> Self {
        self.timing(TransitionTiming::EaseOut)
    }

    pub const fn ease_in_out(self) -> Self {
        self.timing(TransitionTiming::EaseInOut)
    }

    pub fn is_empty(&self) -> bool {
        self.animations.is_empty()
    }

    pub fn resolved_duration_ms(&self, animation: &Animation) -> u32 {
        animation
            .duration_ms
            .unwrap_or(self.duration_ms.unwrap_or(0))
    }

    pub fn resolved_delay_ms(&self, animation: &Animation) -> i32 {
        animation.delay_ms.unwrap_or(self.delay_ms.unwrap_or(0))
    }

    pub fn resolved_timing(&self, animation: &Animation) -> TransitionTiming {
        animation
            .timing
            .unwrap_or(self.timing.unwrap_or(TransitionTiming::EaseInOut))
    }

    pub fn resolved_repeat(&self, animation: &Animation) -> Repeat {
        animation
            .repeat
            .unwrap_or(self.repeat.unwrap_or(Repeat::once()))
    }

    pub fn resolved_direction(&self, animation: &Animation) -> Direction {
        animation
            .direction
            .unwrap_or(self.direction.unwrap_or(Direction::Normal))
    }

    pub fn resolved_fill_mode(&self, animation: &Animation) -> FillMode {
        animation
            .fill_mode
            .unwrap_or(self.fill_mode.unwrap_or(FillMode::None))
    }

    pub fn resolved_play_state(&self, animation: &Animation) -> PlayState {
        animation
            .play_state
            .unwrap_or(self.play_state.unwrap_or(PlayState::Running))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    pub property: TransitionProperty,
    pub duration_ms: u32,
    pub delay_ms: u32,
    pub timing: TransitionTiming,
}

impl Transition {
    pub const fn new(property: TransitionProperty, duration_ms: u32) -> Self {
        Self {
            property,
            duration_ms,
            delay_ms: 0,
            timing: TransitionTiming::Linear,
        }
    }

    pub const fn delay(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    pub const fn timing(mut self, timing: TransitionTiming) -> Self {
        self.timing = timing;
        self
    }

    pub const fn linear(self) -> Self {
        self.timing(TransitionTiming::Linear)
    }

    pub const fn ease_in(self) -> Self {
        self.timing(TransitionTiming::EaseIn)
    }

    pub const fn ease_out(self) -> Self {
        self.timing(TransitionTiming::EaseOut)
    }

    pub const fn ease_in_out(self) -> Self {
        self.timing(TransitionTiming::EaseInOut)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Transitions(Vec<Transition>);

impl Transitions {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn single(transition: Transition) -> Self {
        Self(vec![transition])
    }

    pub fn as_slice(&self) -> &[Transition] {
        &self.0
    }

    pub fn into_vec(self) -> Vec<Transition> {
        self.0
    }
}

impl From<Transition> for Transitions {
    fn from(value: Transition) -> Self {
        Self::single(value)
    }
}

impl From<Vec<Transition>> for Transitions {
    fn from(value: Vec<Transition>) -> Self {
        Self(value)
    }
}

impl<const N: usize> From<[Transition; N]> for Transitions {
    fn from(value: [Transition; N]) -> Self {
        Self(value.to_vec())
    }
}

/// How an element arranges its children.
///
/// `Flow` and `Flex` both place children along a row or a column, but only
/// `Flex` sizes them. Use `Flex` when a child should give up room to its
/// siblings, such as text that wraps next to an icon or a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Layout {
    /// The default. Text and inline children run in lines that wrap at the
    /// element's width, like CSS inline formatting. An inline child's
    /// horizontal padding and border stay on the line of the content they
    /// border.
    Inline,
    /// Children on a single line along `direction`, sized like CSS flexbox
    /// by `flex` grow, shrink and basis. One difference: an auto basis is
    /// zero rather than the child's content size, except for images and
    /// SVGs. A child with no width, basis or `min_width` therefore sizes to
    /// its content and is not shrunk below it. When the line overflows,
    /// such children first share the room the other children leave and are
    /// measured again at it, so their text wraps; shrink then takes any
    /// overflow left from the other children.
    Flex {
        direction: FlowDirection,
        justify_content: JustifyContent,
        cross_axis: CrossAxis,
    },
    /// Children in order along `direction`, each at the size it measures
    /// against the element's whole inner size. `Flow` never resizes a child
    /// along `direction`: with [`FlowWrap::Wrap`] a child that does not fit
    /// the rest of a line starts the next one, and with [`FlowWrap::NoWrap`]
    /// (the default) the line overflows. Across the line,
    /// [`CrossSize::Stretch`] can still size the children to match.
    Flow {
        direction: FlowDirection,
        wrap: FlowWrap,
        justify_content: JustifyContent,
        cross_axis: CrossAxis,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlexLayout {
    direction: FlowDirection,
    justify_content: JustifyContent,
    cross_axis: CrossAxis,
}

impl FlexLayout {
    pub const fn row(mut self) -> Self {
        self.direction = FlowDirection::Row;
        self
    }

    pub const fn column(mut self) -> Self {
        self.direction = FlowDirection::Column;
        self
    }

    pub const fn justify_content(mut self, justify_content: JustifyContent) -> Self {
        self.justify_content = justify_content;
        self
    }

    pub const fn cross_size(mut self, cross_size: CrossSize) -> Self {
        self.cross_axis.size = cross_size;
        self
    }

    pub const fn align(mut self, align: Align) -> Self {
        self.cross_axis.align = align;
        self
    }
}

impl From<FlexLayout> for Layout {
    fn from(value: FlexLayout) -> Self {
        Self::Flex {
            direction: value.direction,
            justify_content: value.justify_content,
            cross_axis: value.cross_axis,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowLayout {
    direction: FlowDirection,
    wrap: FlowWrap,
    justify_content: JustifyContent,
    cross_axis: CrossAxis,
}

impl FlowLayout {
    pub const fn row(mut self) -> Self {
        self.direction = FlowDirection::Row;
        self
    }

    pub const fn column(mut self) -> Self {
        self.direction = FlowDirection::Column;
        self
    }

    pub const fn wrap(mut self) -> Self {
        self.wrap = FlowWrap::Wrap;
        self
    }

    pub const fn no_wrap(mut self) -> Self {
        self.wrap = FlowWrap::NoWrap;
        self
    }

    pub const fn justify_content(mut self, justify_content: JustifyContent) -> Self {
        self.justify_content = justify_content;
        self
    }

    pub const fn cross_size(mut self, cross_size: CrossSize) -> Self {
        self.cross_axis.size = cross_size;
        self
    }

    pub const fn align(mut self, align: Align) -> Self {
        self.cross_axis.align = align;
        self
    }
}

impl From<FlowLayout> for Layout {
    fn from(value: FlowLayout) -> Self {
        Self::Flow {
            direction: value.direction,
            wrap: value.wrap,
            justify_content: value.justify_content,
            cross_axis: value.cross_axis,
        }
    }
}

impl Layout {
    pub const fn flex() -> FlexLayout {
        FlexLayout {
            direction: FlowDirection::Row,
            justify_content: JustifyContent::Start,
            cross_axis: CrossAxis::new(CrossSize::Fit, Align::Start),
        }
    }

    pub const fn flow() -> FlowLayout {
        FlowLayout {
            direction: FlowDirection::Row,
            wrap: FlowWrap::NoWrap,
            justify_content: JustifyContent::Start,
            cross_axis: CrossAxis::new(CrossSize::Fit, Align::Start),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowDirection {
    Row,
    Column,
}

/// Whether a [`Layout::Flow`] starts a new line for a child that does not
/// fit the rest of the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowWrap {
    NoWrap,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JustifyContent {
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// How a `Flex` or `Flow` line sizes and aligns its children across the
/// line: their height in a row, their width in a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrossAxis {
    pub size: CrossSize,
    pub align: Align,
}

impl CrossAxis {
    pub const fn new(size: CrossSize, align: Align) -> Self {
        Self { size, align }
    }
}

/// The cross size of the children on a `Flex` or `Flow` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossSize {
    /// Each child keeps the cross size it measures to. The default.
    Fit,
    /// Each child whose cross size is auto takes the cross size of the
    /// largest child on its line, so the siblings line up, such as buttons
    /// and the dividers between them. It matches the siblings, not the
    /// container: a child fills the container only with a 100% width or
    /// height of its own.
    Stretch,
}

/// Where a child sits across its line when it is smaller than the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// Horizontal alignment of each line inside a text box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Cross-axis alignment of an inline fragment within its line box.
/// Inherited prop. Initial value `Baseline` (per
/// `docs/design/inline-baseline.md` D5). Read only by `Layout::Inline`
/// place pipelines; non-inline containers pass through inheritance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerticalAlign {
    Baseline,
    Top,
    Middle,
    Bottom,
}

impl Default for VerticalAlign {
    fn default() -> Self {
        Self::Baseline
    }
}

/// Whether an element stays visible while its own transform turns its
/// back to the viewer, as CSS `backface-visibility`. Only the element's
/// own transform decides; there is no `preserve-3d`, so a flipped
/// ancestor carries its descendants with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackfaceVisibility {
    #[default]
    Visible,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDirection {
    None,
    Vertical,
    Horizontal,
    Both,
}

/// What happens to children that do not fit in the element; see
/// [`ElementStylePropSchema::overflow`](crate::view::ElementStylePropSchema::overflow).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    /// They are cut off at the content box, with its rounded corners.
    #[default]
    Clip,
    /// They are drawn outside of the element too, and can be hit there.
    Visible,
}

/// The kind of interface scrollbars are drawn for. It names the interface,
/// not the scrollbar: over a dark one the thumb is white.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarTheme {
    /// `Dark` where the text color is light, else `Light`.
    #[default]
    Auto,
    /// A black thumb, for light backgrounds.
    Light,
    /// A white thumb, for dark backgrounds.
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cursor {
    Default,
    ContextMenu,
    Help,
    Pointer,
    Progress,
    Wait,
    Cell,
    Crosshair,
    Text,
    VerticalText,
    Alias,
    Copy,
    Move,
    NoDrop,
    NotAllowed,
    Grab,
    Grabbing,
    EResize,
    NResize,
    NeResize,
    NwResize,
    SResize,
    SeResize,
    SwResize,
    WResize,
    EwResize,
    NsResize,
    NeswResize,
    NwseResize,
    ColResize,
    RowResize,
    AllScroll,
    ZoomIn,
    ZoomOut,
    DndAsk,
    AllResize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionMode {
    /// In the parent's flow.
    Static,
    /// Out of the flow, placed against an anchor.
    Absolute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Collision {
    None,
    Flip,
    Fit,
    FlipFit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionBoundary {
    Viewport,
    Parent,
}

/// Clip rect chosen for an absolutely-positioned element.
///
/// Only meaningful when [`Position::mode`] is [`PositionMode::Absolute`].
/// Static elements always clip against their layout parent's inner box, unless
/// its [`Overflow`] is `Visible`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipMode {
    /// Clip against the **layout parent's** inner box — the element where this
    /// node lives in the tree, regardless of where its anchor sits. Default
    /// for `position: absolute` and matches CSS `overflow: hidden` on the
    /// containing block.
    ///
    /// Use when the element should be visually trapped inside its sibling
    /// context (e.g. a badge pinned to a card that must not bleed past the
    /// card's edges).
    Parent,
    /// Clip against the **viewport** — escape every ancestor clip, including
    /// scroll containers and overflow-hidden boxes. Behaves like portaling
    /// the element to the root.
    ///
    /// Use for modal-class overlays (dropdown menus, tooltips, dialogs) that
    /// must remain visible even when their layout parent is scrolled or
    /// clipped.
    Viewport,
    /// Clip against the **anchor target's parent** clip rect — the box that
    /// contains the element referenced by [`Position::anchor`]. Falls back to
    /// `Parent` semantics when no anchor is set or the anchor is unresolved.
    ///
    /// Use for popovers anchored to a trigger inside a scroll container: the
    /// popover lives in a portal (viewport-level rendering) but should still
    /// disappear when the trigger scrolls out of its container.
    AnchorParent,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnchorName(String);

impl AnchorName {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl From<&str> for AnchorName {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for AnchorName {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// What an absolute element is placed against; see [`Position::anchor`].
/// Without one, the anchor is the parent's content box (inside its padding
/// and border), moved by the parent's scroll offset.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// The element whose `anchor` prop has this name. It has to come before
    /// this one in the tree; of several, the last one before it counts. A
    /// name not found falls back to the default anchor.
    ///
    /// A custom layout places its children in the order it likes, and the
    /// positioned ones last.
    Name(AnchorName),
    /// The parent's border box.
    Parent,
    /// The viewport.
    Viewport,
    /// The border box of the `n`-th ancestor, counting the parent as 1:
    /// `Ancestor(1)` is the same as [`Parent`](Self::Parent) and
    /// `Ancestor(2)` the grandparent. 0, or a count past the root, falls
    /// back to the default anchor.
    Ancestor(usize),
}

impl Anchor {
    pub fn name(value: impl Into<AnchorName>) -> Self {
        Self::Name(value.into())
    }
}

impl From<AnchorName> for Anchor {
    fn from(value: AnchorName) -> Self {
        Self::Name(value)
    }
}

impl From<&str> for Anchor {
    fn from(value: &str) -> Self {
        Self::Name(AnchorName::new(value))
    }
}

impl From<String> for Anchor {
    fn from(value: String) -> Self {
        Self::Name(AnchorName::new(value))
    }
}

/// Reference point on the positioned element itself.
///
/// Combined with `Position`'s anchor + `top/right/bottom/left` insets:
/// `final_self.{origin_point} = anchor.{x,y} + {left,top}_inset`,
/// then `final_self.top_left = origin_point - origin · self_size`.
///
/// `Length` percent base is `self_size`. Default semantics (no origin set on
/// `Position`) match `top_left`. Only applied when `Position::mode` is
/// `Absolute`; ignored under `Static`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Origin {
    x: Length,
    y: Length,
}

impl Origin {
    pub const fn new(x: Length, y: Length) -> Self {
        Self { x, y }
    }

    pub const fn top_left() -> Self {
        Self::new(Length::Zero, Length::Zero)
    }

    pub const fn top_center() -> Self {
        Self::new(Length::percent(50.0), Length::Zero)
    }

    pub const fn top_right() -> Self {
        Self::new(Length::percent(100.0), Length::Zero)
    }

    pub const fn center_left() -> Self {
        Self::new(Length::Zero, Length::percent(50.0))
    }

    pub const fn center() -> Self {
        Self::new(Length::percent(50.0), Length::percent(50.0))
    }

    pub const fn center_right() -> Self {
        Self::new(Length::percent(100.0), Length::percent(50.0))
    }

    pub const fn bottom_left() -> Self {
        Self::new(Length::Zero, Length::percent(100.0))
    }

    pub const fn bottom_center() -> Self {
        Self::new(Length::percent(50.0), Length::percent(100.0))
    }

    pub const fn bottom_right() -> Self {
        Self::new(Length::percent(100.0), Length::percent(100.0))
    }

    pub const fn px(x: f32, y: f32) -> Self {
        Self::new(Length::px(x), Length::px(y))
    }

    pub const fn percent(x: f32, y: f32) -> Self {
        Self::new(Length::percent(x), Length::percent(y))
    }

    pub const fn x(&self) -> Length {
        self.x
    }

    pub const fn y(&self) -> Length {
        self.y
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    mode: PositionMode,
    anchor: Option<Anchor>,
    top: Option<Length>,
    right: Option<Length>,
    bottom: Option<Length>,
    left: Option<Length>,
    self_origin: Option<Origin>,
    collision: Collision,
    collision_boundary: CollisionBoundary,
    clip_mode: ClipMode,
}

impl Position {
    pub const fn static_() -> Self {
        Self::new(PositionMode::Static)
    }

    pub const fn absolute() -> Self {
        Self::new(PositionMode::Absolute)
    }

    pub const fn mode(&self) -> PositionMode {
        self.mode
    }

    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = Some(anchor.into());
        self
    }

    pub const fn top(mut self, value: Length) -> Self {
        self.top = Some(value);
        self
    }

    pub const fn right(mut self, value: Length) -> Self {
        self.right = Some(value);
        self
    }

    pub const fn bottom(mut self, value: Length) -> Self {
        self.bottom = Some(value);
        self
    }

    pub const fn left(mut self, value: Length) -> Self {
        self.left = Some(value);
        self
    }

    pub const fn collision(mut self, collision: Collision, boundary: CollisionBoundary) -> Self {
        self.collision = collision;
        self.collision_boundary = boundary;
        self
    }

    pub const fn clip(mut self, mode: ClipMode) -> Self {
        self.clip_mode = mode;
        self
    }

    /// Shifts self by `-origin · self_size` so the placement point
    /// (anchor + insets) lands on `origin` of self instead of self's top-left.
    /// Only applied when `mode` is `Absolute`.
    pub const fn origin(mut self, origin: Origin) -> Self {
        self.self_origin = Some(origin);
        self
    }

    pub const fn self_origin(&self) -> Option<Origin> {
        self.self_origin
    }

    pub fn anchor_ref(&self) -> Option<&Anchor> {
        self.anchor.as_ref()
    }

    /// Convenience: returns `Some(name)` only when the reference is `Anchor::Name`.
    pub fn anchor_name(&self) -> Option<&AnchorName> {
        match self.anchor.as_ref()? {
            Anchor::Name(n) => Some(n),
            _ => None,
        }
    }

    pub const fn top_inset(&self) -> Option<Length> {
        self.top
    }

    pub const fn right_inset(&self) -> Option<Length> {
        self.right
    }

    pub const fn bottom_inset(&self) -> Option<Length> {
        self.bottom
    }

    pub const fn left_inset(&self) -> Option<Length> {
        self.left
    }

    pub const fn collision_mode(&self) -> Collision {
        self.collision
    }

    pub const fn collision_boundary(&self) -> CollisionBoundary {
        self.collision_boundary
    }

    pub const fn clip_mode(&self) -> ClipMode {
        self.clip_mode
    }

    /// Equality apart from the four insets: the same placement rule, at
    /// possibly other offsets.
    pub(crate) fn eq_ignoring_insets(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.anchor == other.anchor
            && self.self_origin == other.self_origin
            && self.collision == other.collision
            && self.collision_boundary == other.collision_boundary
            && self.clip_mode == other.clip_mode
    }

    const fn new(mode: PositionMode) -> Self {
        Self {
            mode,
            anchor: None,
            top: None,
            right: None,
            bottom: None,
            left: None,
            self_origin: None,
            collision: Collision::None,
            collision_boundary: CollisionBoundary::Viewport,
            clip_mode: ClipMode::Parent,
        }
    }
}

impl Default for Position {
    fn default() -> Self {
        Self::static_()
    }
}

/// A distance.
///
/// `Length<NoPercent>` is one that cannot be a percentage. Paddings, border
/// widths and gaps take it, since a percentage of a size that follows from
/// them has no answer. Which of the two a call such as [`Length::px`] makes
/// follows from where its result goes:
///
/// ```
/// use rfgui::style::{Length, Padding};
///
/// let padding = Padding::uniform(Length::px(8.0));
/// ```
///
/// ```compile_fail,E0308
/// use rfgui::style::{Length, Padding};
///
/// let padding = Padding::uniform(Length::percent(5.0));
/// ```
///
/// `into()` turns a `Length<NoPercent>` into a `Length`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length<P = f32> {
    Px(f32),
    Percent(P),
    Vw(f32),
    Vh(f32),
    Calc(LengthCalc<P>),
    Zero,
}

/// In place of the percentage of a [`Length`] that cannot have one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NoPercent {}

#[doc(hidden)]
pub trait PercentAmount: Copy {
    fn amount(self) -> f32;
}

impl PercentAmount for f32 {
    fn amount(self) -> f32 {
        self
    }
}

impl PercentAmount for NoPercent {
    fn amount(self) -> f32 {
        match self {}
    }
}

impl From<Length<NoPercent>> for Length {
    fn from(length: Length<NoPercent>) -> Self {
        match length {
            Length::Px(v) => Self::Px(v),
            Length::Percent(none) => match none {},
            Length::Vw(v) => Self::Vw(v),
            Length::Vh(v) => Self::Vh(v),
            Length::Calc(calc) => Self::Calc(LengthCalc::new(calc.px, 0.0, calc.vw, calc.vh)),
            Length::Zero => Self::Zero,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Angle {
    Deg(f32),
    Rad(f32),
}

impl Angle {
    pub const fn deg(value: f32) -> Self {
        Self::Deg(value)
    }

    pub const fn rad(value: f32) -> Self {
        Self::Rad(value)
    }

    pub fn to_radians(self) -> f32 {
        match self {
            Self::Deg(value) => value.to_radians(),
            Self::Rad(value) => value,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TransformKind {
    Translate { x: Length, y: Length, z: f32 },
    Scale { x: f32, y: f32, z: f32 },
    Rotate { x: Angle, y: Angle, z: Angle },
    Perspective { depth: f32 },
    Matrix { matrix: [f32; 16] },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformEntry {
    kind: TransformKind,
}

pub struct Translate;
pub struct Scale;
pub struct Rotate;
pub struct Perspective;

impl TransformEntry {
    pub const fn y(mut self, value: Angle) -> Self {
        match self.kind {
            TransformKind::Rotate { x, z, .. } => {
                self.kind = TransformKind::Rotate { x, y: value, z };
            }
            _ => {}
        }
        self
    }

    pub const fn z(mut self, value: Angle) -> Self {
        match self.kind {
            TransformKind::Rotate { x, y, .. } => {
                self.kind = TransformKind::Rotate { x, y, z: value };
            }
            _ => {}
        }
        self
    }

    pub const fn with_y(mut self, value: Length) -> Self {
        match self.kind {
            TransformKind::Translate { x, z, .. } => {
                self.kind = TransformKind::Translate { x, y: value, z };
            }
            _ => {}
        }
        self
    }

    pub const fn with_z(mut self, value: f32) -> Self {
        match self.kind {
            TransformKind::Translate { x, y, .. } => {
                self.kind = TransformKind::Translate { x, y, z: value };
            }
            TransformKind::Scale { x, y, .. } => {
                self.kind = TransformKind::Scale { x, y, z: value };
            }
            _ => {}
        }
        self
    }

    pub(crate) const fn kind(self) -> TransformKind {
        self.kind
    }

    pub(crate) const fn from_matrix(matrix: [f32; 16]) -> Self {
        Self {
            kind: TransformKind::Matrix { matrix },
        }
    }

    pub(crate) const fn identity_like(kind: TransformKind) -> Self {
        match kind {
            TransformKind::Translate { .. } => Translate::xy(Length::Zero, Length::Zero),
            TransformKind::Scale { .. } => Scale::xy(1.0, 1.0).with_z(1.0),
            TransformKind::Rotate { .. } => Rotate::x(Angle::deg(0.0))
                .y(Angle::deg(0.0))
                .z(Angle::deg(0.0)),
            TransformKind::Perspective { .. } => Perspective::px(f32::INFINITY),
            TransformKind::Matrix { .. } => Self::from_matrix([
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ]),
        }
    }
}

impl Translate {
    pub const fn x(value: Length) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Translate {
                x: value,
                y: Length::Zero,
                z: 0.0,
            },
        }
    }

    pub const fn xy(x: Length, y: Length) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Translate { x, y, z: 0.0 },
        }
    }
}

impl Scale {
    pub const fn xy(x: f32, y: f32) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Scale { x, y, z: 1.0 },
        }
    }

    pub const fn uniform(value: f32) -> TransformEntry {
        Self::xy(value, value)
    }
}

impl Rotate {
    pub const fn x(value: Angle) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Rotate {
                x: value,
                y: Angle::deg(0.0),
                z: Angle::deg(0.0),
            },
        }
    }

    pub const fn y(value: Angle) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Rotate {
                x: Angle::deg(0.0),
                y: value,
                z: Angle::deg(0.0),
            },
        }
    }

    pub const fn z(value: Angle) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Rotate {
                x: Angle::deg(0.0),
                y: Angle::deg(0.0),
                z: value,
            },
        }
    }

    pub const fn deg(value: f32) -> TransformEntry {
        Self::z(Angle::deg(value))
    }

    pub const fn rad(value: f32) -> TransformEntry {
        Self::z(Angle::rad(value))
    }
}

impl Perspective {
    pub const fn px(value: f32) -> TransformEntry {
        TransformEntry {
            kind: TransformKind::Perspective { depth: value },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transform(Vec<TransformEntry>);

impl Transform {
    pub fn new<const N: usize>(entries: [TransformEntry; N]) -> Self {
        Self(entries.to_vec())
    }

    pub(crate) const fn from_vec(entries: Vec<TransformEntry>) -> Self {
        Self(entries)
    }

    pub fn as_slice(&self) -> &[TransformEntry] {
        self.0.as_slice()
    }

    pub fn into_vec(self) -> Vec<TransformEntry> {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransformOrigin {
    x: Length,
    y: Length,
    z: f32,
}

impl TransformOrigin {
    pub const fn new(x: Length, y: Length) -> Self {
        Self { x, y, z: 0.0 }
    }

    pub const fn center() -> Self {
        Self::new(Length::percent(50.0), Length::percent(50.0))
    }

    pub const fn px(x: f32, y: f32) -> Self {
        Self::new(Length::px(x), Length::px(y))
    }

    pub const fn percent(x: f32, y: f32) -> Self {
        Self::new(Length::percent(x), Length::percent(y))
    }

    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    pub const fn x(self) -> Length {
        self.x
    }

    pub const fn y(self) -> Length {
        self.y
    }

    pub const fn z(self) -> f32 {
        self.z
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Operator;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlusOp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubtractOp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiplyOp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DivideOp;

impl Operator {
    #[allow(non_upper_case_globals)]
    pub const plus: PlusOp = PlusOp;
    #[allow(non_upper_case_globals)]
    pub const subtract: SubtractOp = SubtractOp;
    #[allow(non_upper_case_globals)]
    pub const multiply: MultiplyOp = MultiplyOp;
    #[allow(non_upper_case_globals)]
    pub const divide: DivideOp = DivideOp;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LengthCalc<P = f32> {
    px: f32,
    percent: f32,
    vw: f32,
    vh: f32,
    _percent: PhantomData<P>,
}

impl<P> LengthCalc<P> {
    const fn new(px: f32, percent: f32, vw: f32, vh: f32) -> Self {
        Self {
            px,
            percent,
            vw,
            vh,
            _percent: PhantomData,
        }
    }

    pub const fn zero() -> Self {
        Self::new(0.0, 0.0, 0.0, 0.0)
    }

    /// Applies `f` to each unit of the two.
    fn zip(self, other: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self::new(
            f(self.px, other.px),
            f(self.percent, other.percent),
            f(self.vw, other.vw),
            f(self.vh, other.vh),
        )
    }
}

impl<P: PercentAmount> LengthCalc<P> {
    fn from_length(length: Length<P>) -> Self {
        match length {
            Length::Px(v) => Self::new(v, 0.0, 0.0, 0.0),
            Length::Percent(v) => Self::new(0.0, v.amount(), 0.0, 0.0),
            Length::Vw(v) => Self::new(0.0, 0.0, v, 0.0),
            Length::Vh(v) => Self::new(0.0, 0.0, 0.0, v),
            Length::Calc(v) => v,
            Length::Zero => Self::zero(),
        }
    }

    fn resolve(
        self,
        percent_base: Option<f32>,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Option<f32> {
        if self.percent != 0.0 && percent_base.is_none() {
            return None;
        }
        let percent = percent_base.unwrap_or(0.0).max(0.0) * self.percent * 0.01;
        let vw = viewport_width.max(0.0) * self.vw * 0.01;
        let vh = viewport_height.max(0.0) * self.vh * 0.01;
        Some(self.px + percent + vw + vh)
    }

    const fn resolve_without_percent_base(self, viewport_width: f32, viewport_height: f32) -> f32 {
        let vw = if viewport_width < 0.0 {
            0.0
        } else {
            viewport_width
        } * self.vw
            * 0.01;
        let vh = if viewport_height < 0.0 {
            0.0
        } else {
            viewport_height
        } * self.vh
            * 0.01;
        self.px + vw + vh
    }

    pub const fn has_percent(self) -> bool {
        self.percent != 0.0
    }
}

#[doc(hidden)]
pub trait CalcNumber {
    fn into_calc_number(self) -> f32;
}

impl CalcNumber for f32 {
    fn into_calc_number(self) -> f32 {
        self
    }
}

impl CalcNumber for f64 {
    fn into_calc_number(self) -> f32 {
        self as f32
    }
}

impl CalcNumber for i32 {
    fn into_calc_number(self) -> f32 {
        self as f32
    }
}

#[doc(hidden)]
pub trait CalcRule<Op, Rhs>: Sized {
    fn calc(lhs: Self, op: Op, rhs: Rhs) -> Self;
}

impl Length {
    pub const fn percent(value: f32) -> Self {
        Self::Percent(value)
    }

    pub const fn full() -> Self {
        Self::Percent(100.0)
    }
}

impl<P: PercentAmount> Length<P> {
    pub const fn px(value: f32) -> Self {
        Self::Px(value)
    }

    pub const fn vw(value: f32) -> Self {
        Self::Vw(value)
    }

    pub const fn vh(value: f32) -> Self {
        Self::Vh(value)
    }

    pub fn calc<Op, Rhs>(lhs: Self, operator: Op, rhs: Rhs) -> Self
    where
        Self: CalcRule<Op, Rhs>,
    {
        <Self as CalcRule<Op, Rhs>>::calc(lhs, operator, rhs)
    }

    pub fn resolve_with_base(
        self,
        percent_base: Option<f32>,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Option<f32> {
        match self {
            Self::Px(v) => Some(v),
            Self::Percent(v) => percent_base.map(|base| base.max(0.0) * v.amount() * 0.01),
            Self::Vw(v) => Some(viewport_width.max(0.0) * v * 0.01),
            Self::Vh(v) => Some(viewport_height.max(0.0) * v * 0.01),
            Self::Calc(calc) => calc.resolve(percent_base, viewport_width, viewport_height),
            Self::Zero => Some(0.0),
        }
    }

    pub fn resolve_without_percent_base(self, viewport_width: f32, viewport_height: f32) -> f32 {
        match self {
            Self::Px(v) => v,
            Self::Percent(_) => 0.0,
            Self::Vw(v) => viewport_width.max(0.0) * v * 0.01,
            Self::Vh(v) => viewport_height.max(0.0) * v * 0.01,
            Self::Calc(calc) => calc.resolve_without_percent_base(viewport_width, viewport_height),
            Self::Zero => 0.0,
        }
    }

    pub const fn needs_percent_base(self) -> bool {
        match self {
            Self::Percent(_) => true,
            Self::Calc(calc) => calc.has_percent(),
            _ => false,
        }
    }
}

impl<P: PercentAmount> CalcRule<PlusOp, Length<P>> for Length<P> {
    fn calc(lhs: Self, _op: PlusOp, rhs: Self) -> Self {
        let left = LengthCalc::from_length(lhs);
        Self::Calc(left.zip(LengthCalc::from_length(rhs), |a, b| a + b))
    }
}

impl<P: PercentAmount, N: CalcNumber> CalcRule<PlusOp, N> for Length<P> {
    fn calc(lhs: Self, op: PlusOp, rhs: N) -> Self {
        Self::calc(lhs, op, Self::Px(rhs.into_calc_number()))
    }
}

impl<P: PercentAmount> CalcRule<SubtractOp, Length<P>> for Length<P> {
    fn calc(lhs: Self, _op: SubtractOp, rhs: Self) -> Self {
        let left = LengthCalc::from_length(lhs);
        Self::Calc(left.zip(LengthCalc::from_length(rhs), |a, b| a - b))
    }
}

impl<P: PercentAmount, N: CalcNumber> CalcRule<SubtractOp, N> for Length<P> {
    fn calc(lhs: Self, op: SubtractOp, rhs: N) -> Self {
        Self::calc(lhs, op, Self::Px(rhs.into_calc_number()))
    }
}

impl<P: PercentAmount, N: CalcNumber> CalcRule<MultiplyOp, N> for Length<P> {
    fn calc(lhs: Self, _op: MultiplyOp, rhs: N) -> Self {
        let left = LengthCalc::from_length(lhs);
        let factor = rhs.into_calc_number();
        Self::Calc(left.zip(left, |unit, _| unit * factor))
    }
}

impl<P: PercentAmount, N: CalcNumber> CalcRule<DivideOp, N> for Length<P> {
    fn calc(lhs: Self, _op: DivideOp, rhs: N) -> Self {
        let divisor = rhs.into_calc_number();
        if divisor == 0.0 {
            return Self::Zero;
        }
        let left = LengthCalc::from_length(lhs);
        Self::Calc(left.zip(left, |unit, _| unit / divisor))
    }
}

pub struct Unit;

impl Unit {
    pub const fn px(value: f32) -> Length {
        Length::Px(value)
    }

    pub const fn percent(value: f32) -> Length {
        Length::Percent(value)
    }

    pub const fn pct(value: f32) -> Length {
        Length::Percent(value)
    }

    pub const fn precent(value: f32) -> Length {
        Length::Percent(value)
    }

    pub const fn vw(value: f32) -> Length {
        Length::Vw(value)
    }

    pub const fn vh(value: f32) -> Length {
        Length::Vh(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFamily(Vec<String>);

impl FontFamily {
    pub fn new<I, S>(families: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let values = families
            .into_iter()
            .map(Into::into)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Self(values)
    }

    pub fn from_csv(raw: impl AsRef<str>) -> Self {
        Self::new(
            raw.as_ref()
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty()),
        )
    }

    pub fn as_slice(&self) -> &[String] {
        self.0.as_slice()
    }

    pub fn into_vec(self) -> Vec<String> {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Padding {
    pub top: Length<NoPercent>,
    pub right: Length<NoPercent>,
    pub bottom: Length<NoPercent>,
    pub left: Length<NoPercent>,
}

impl Padding {
    pub const fn new() -> Self {
        Self {
            top: Length::Zero,
            right: Length::Zero,
            bottom: Length::Zero,
            left: Length::Zero,
        }
    }

    pub const fn uniform(value: Length<NoPercent>) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    pub const fn x(mut self, value: Length<NoPercent>) -> Self {
        self.left = value;
        self.right = value;
        self
    }

    pub const fn y(mut self, value: Length<NoPercent>) -> Self {
        self.top = value;
        self.bottom = value;
        self
    }

    pub const fn xy(mut self, x: Length<NoPercent>, y: Length<NoPercent>) -> Self {
        self.left = x;
        self.right = x;
        self.top = y;
        self.bottom = y;
        self
    }

    pub const fn top(mut self, value: Length<NoPercent>) -> Self {
        self.top = value;
        self
    }

    pub const fn right(mut self, value: Length<NoPercent>) -> Self {
        self.right = value;
        self
    }

    pub const fn bottom(mut self, value: Length<NoPercent>) -> Self {
        self.bottom = value;
        self
    }

    pub const fn left(mut self, value: Length<NoPercent>) -> Self {
        self.left = value;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderRadius {
    pub top_left: Length,
    pub top_right: Length,
    pub bottom_right: Length,
    pub bottom_left: Length,
}

impl BorderRadius {
    pub const fn new() -> Self {
        Self::uniform(Length::Zero)
    }

    pub const fn all(value: Length) -> Self {
        Self::uniform(value)
    }

    pub const fn uniform(value: Length) -> Self {
        Self {
            top_left: value,
            top_right: value,
            bottom_right: value,
            bottom_left: value,
        }
    }

    pub const fn top(mut self, value: Length) -> Self {
        self.top_left = value;
        self.top_right = value;
        self
    }

    pub const fn right(mut self, value: Length) -> Self {
        self.top_right = value;
        self.bottom_right = value;
        self
    }

    pub const fn bottom(mut self, value: Length) -> Self {
        self.bottom_left = value;
        self.bottom_right = value;
        self
    }

    pub const fn left(mut self, value: Length) -> Self {
        self.top_left = value;
        self.bottom_left = value;
        self
    }

    pub const fn top_left(mut self, value: Length) -> Self {
        self.top_left = value;
        self
    }

    pub const fn top_right(mut self, value: Length) -> Self {
        self.top_right = value;
        self
    }

    pub const fn bottom_right(mut self, value: Length) -> Self {
        self.bottom_right = value;
        self
    }

    pub const fn bottom_left(mut self, value: Length) -> Self {
        self.bottom_left = value;
        self
    }

    #[allow(non_snake_case)]
    pub const fn topLeft(self, value: Length) -> Self {
        self.top_left(value)
    }

    #[allow(non_snake_case)]
    pub const fn topRight(self, value: Length) -> Self {
        self.top_right(value)
    }

    #[allow(non_snake_case)]
    pub const fn bottomRight(self, value: Length) -> Self {
        self.bottom_right(value)
    }

    #[allow(non_snake_case)]
    pub const fn bottomLeft(self, value: Length) -> Self {
        self.bottom_left(value)
    }
}

pub trait IntoBorderRadius {
    fn into_border_radius(self) -> BorderRadius;
}

impl IntoBorderRadius for BorderRadius {
    fn into_border_radius(self) -> BorderRadius {
        self
    }
}

impl IntoBorderRadius for Length {
    fn into_border_radius(self) -> BorderRadius {
        BorderRadius::uniform(self)
    }
}

impl IntoBorderRadius for f32 {
    fn into_border_radius(self) -> BorderRadius {
        BorderRadius::uniform(Length::px(self))
    }
}

impl IntoBorderRadius for f64 {
    fn into_border_radius(self) -> BorderRadius {
        BorderRadius::uniform(Length::px(self as f32))
    }
}

impl IntoBorderRadius for i32 {
    fn into_border_radius(self) -> BorderRadius {
        BorderRadius::uniform(Length::px(self as f32))
    }
}

impl IntoBorderRadius for i64 {
    fn into_border_radius(self) -> BorderRadius {
        BorderRadius::uniform(Length::px(self as f32))
    }
}

#[derive(Clone)]
pub struct Border {
    pub uniform_width: Length<NoPercent>,
    pub uniform_color: Box<dyn ColorLike>,
    pub top_width: Option<Length<NoPercent>>,
    pub right_width: Option<Length<NoPercent>>,
    pub bottom_width: Option<Length<NoPercent>>,
    pub left_width: Option<Length<NoPercent>>,
    pub top_color: Option<Box<dyn ColorLike>>,
    pub right_color: Option<Box<dyn ColorLike>>,
    pub bottom_color: Option<Box<dyn ColorLike>>,
    pub left_color: Option<Box<dyn ColorLike>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub color: StyleColor,
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub inset: bool,
}

impl Default for BoxShadow {
    fn default() -> Self {
        Self::new()
    }
}

impl BoxShadow {
    pub const fn new() -> Self {
        Self {
            color: StyleColor::Srgb(Color::rgb(0, 0, 0)),
            offset_x: 0.0,
            offset_y: 0.0,
            blur: 0.0,
            spread: 0.0,
            inset: false,
        }
    }

    pub fn color<T: ColorLike>(mut self, color: T) -> Self {
        self.color = color.to_style_color();
        self
    }

    pub const fn offset(mut self, value: f32) -> Self {
        self.offset_x = value;
        self.offset_y = value;
        self
    }

    pub const fn offset_x(mut self, value: f32) -> Self {
        self.offset_x = value;
        self
    }

    pub const fn offset_y(mut self, value: f32) -> Self {
        self.offset_y = value;
        self
    }

    pub const fn blur(mut self, value: f32) -> Self {
        self.blur = if value < 0.0 { 0.0 } else { value };
        self
    }

    pub const fn spread(mut self, value: f32) -> Self {
        self.spread = value;
        self
    }

    pub const fn inset(mut self, value: bool) -> Self {
        self.inset = value;
        self
    }
}

impl Border {
    pub fn all(width: Length<NoPercent>, color: &dyn ColorLike) -> Self {
        Self::uniform(width, color)
    }

    pub fn uniform(width: Length<NoPercent>, color: &dyn ColorLike) -> Self {
        Self {
            uniform_width: width,
            uniform_color: color.box_clone(),
            top_width: None,
            right_width: None,
            bottom_width: None,
            left_width: None,
            top_color: None,
            right_color: None,
            bottom_color: None,
            left_color: None,
        }
    }

    pub fn width(mut self, width: Length<NoPercent>) -> Self {
        self.uniform_width = width;
        self
    }

    pub fn color(mut self, color: &dyn ColorLike) -> Self {
        self.uniform_color = color.box_clone();
        self
    }

    pub fn x(mut self, width: Length<NoPercent>) -> Self {
        self.left_width = Some(width);
        self.right_width = Some(width);
        self
    }

    pub fn y(mut self, width: Length<NoPercent>) -> Self {
        self.top_width = Some(width);
        self.bottom_width = Some(width);
        self
    }

    pub fn top(mut self, width: Option<Length<NoPercent>>, color: Option<&dyn ColorLike>) -> Self {
        self.top_width = width;
        self.top_color = color.map(|c| c.box_clone());
        self
    }

    pub fn right(
        mut self,
        width: Option<Length<NoPercent>>,
        color: Option<&dyn ColorLike>,
    ) -> Self {
        self.right_width = width;
        self.right_color = color.map(|c| c.box_clone());
        self
    }

    pub fn bottom(
        mut self,
        width: Option<Length<NoPercent>>,
        color: Option<&dyn ColorLike>,
    ) -> Self {
        self.bottom_width = width;
        self.bottom_color = color.map(|c| c.box_clone());
        self
    }

    pub fn left(mut self, width: Option<Length<NoPercent>>, color: Option<&dyn ColorLike>) -> Self {
        self.left_width = width;
        self.left_color = color.map(|c| c.box_clone());
        self
    }

    pub fn resolved_top_width(&self) -> Length<NoPercent> {
        self.top_width.unwrap_or(self.uniform_width)
    }

    pub fn resolved_right_width(&self) -> Length<NoPercent> {
        self.right_width.unwrap_or(self.uniform_width)
    }

    pub fn resolved_bottom_width(&self) -> Length<NoPercent> {
        self.bottom_width.unwrap_or(self.uniform_width)
    }

    pub fn resolved_left_width(&self) -> Length<NoPercent> {
        self.left_width.unwrap_or(self.uniform_width)
    }

    pub fn resolved_top_color(&self) -> &dyn ColorLike {
        self.top_color
            .as_deref()
            .unwrap_or(self.uniform_color.as_ref())
    }

    pub fn resolved_right_color(&self) -> &dyn ColorLike {
        self.right_color
            .as_deref()
            .unwrap_or(self.uniform_color.as_ref())
    }

    pub fn resolved_bottom_color(&self) -> &dyn ColorLike {
        self.bottom_color
            .as_deref()
            .unwrap_or(self.uniform_color.as_ref())
    }

    pub fn resolved_left_color(&self) -> &dyn ColorLike {
        self.left_color
            .as_deref()
            .unwrap_or(self.uniform_color.as_ref())
    }

    pub fn top_width(mut self, width: Length<NoPercent>) -> Self {
        self.top_width = Some(width);
        self
    }

    pub fn right_width(mut self, width: Length<NoPercent>) -> Self {
        self.right_width = Some(width);
        self
    }

    pub fn bottom_width(mut self, width: Length<NoPercent>) -> Self {
        self.bottom_width = Some(width);
        self
    }

    pub fn left_width(mut self, width: Length<NoPercent>) -> Self {
        self.left_width = Some(width);
        self
    }

    pub fn top_color(mut self, color: &dyn ColorLike) -> Self {
        self.top_color = Some(color.box_clone());
        self
    }

    pub fn right_color(mut self, color: &dyn ColorLike) -> Self {
        self.right_color = Some(color.box_clone());
        self
    }

    pub fn bottom_color(mut self, color: &dyn ColorLike) -> Self {
        self.bottom_color = Some(color.box_clone());
        self
    }

    pub fn left_color(mut self, color: &dyn ColorLike) -> Self {
        self.left_color = Some(color.box_clone());
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontWeight(u16);

impl FontWeight {
    pub const THIN: Self = Self(100);
    pub const EXTRA_LIGHT: Self = Self(200);
    pub const LIGHT: Self = Self(300);
    pub const NORMAL: Self = Self(400);
    pub const MEDIUM: Self = Self(500);
    pub const SEMI_BOLD: Self = Self(600);
    pub const BOLD: Self = Self(700);
    pub const EXTRA_BOLD: Self = Self(800);
    pub const BLACK: Self = Self(900);

    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn thin() -> Self {
        Self::THIN
    }

    pub const fn extra_light() -> Self {
        Self::EXTRA_LIGHT
    }

    pub const fn light() -> Self {
        Self::LIGHT
    }

    pub const fn normal() -> Self {
        Self::NORMAL
    }

    pub const fn medium() -> Self {
        Self::MEDIUM
    }

    pub const fn semi_bold() -> Self {
        Self::SEMI_BOLD
    }

    pub const fn bold() -> Self {
        Self::BOLD
    }

    pub const fn extra_bold() -> Self {
        Self::EXTRA_BOLD
    }

    pub const fn black() -> Self {
        Self::BLACK
    }

    pub const fn value(self) -> u16 {
        self.0
    }
}

/// How text varies from plain text of its font: slanted, with a line under
/// or through it, with more or less room between letters, or cut short with
/// an ellipsis.
///
/// ```
/// use rfgui::style::FontVariant;
///
/// let link = FontVariant::new().italic().underline();
/// let caption = FontVariant::new().letter_spacing(1.5).ellipsis();
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FontVariant {
    /// The flags in the low bits, and above them the letter spacing in steps
    /// of `1 / SPACING_STEPS` pixels. Every element and text holds one, so it
    /// is kept small.
    bits: i32,
}

impl FontVariant {
    const ITALIC: i32 = 1;
    const UNDERLINE: i32 = 1 << 1;
    const STRIKETHROUGH: i32 = 1 << 2;
    const ELLIPSIS: i32 = 1 << 3;
    const FLAG_BITS: u32 = 4;
    const FLAGS: i32 = (1 << Self::FLAG_BITS) - 1;
    const SPACING_STEPS: f32 = 4096.0;

    /// Plain text: undoes whatever the text inherits.
    pub const NORMAL: Self = Self { bits: 0 };

    /// Plain text, the same as [`FontVariant::NORMAL`].
    pub const fn new() -> Self {
        Self::NORMAL
    }

    const fn with(self, flag: i32) -> Self {
        Self {
            bits: self.bits | flag,
        }
    }

    const fn has(self, flag: i32) -> bool {
        self.bits & flag != 0
    }

    /// Uses the italic face of the font. The glyphs of a font without one
    /// are slanted.
    pub const fn italic(self) -> Self {
        self.with(Self::ITALIC)
    }

    /// Draws a line under the text, in the color of the text.
    pub const fn underline(self) -> Self {
        self.with(Self::UNDERLINE)
    }

    /// Draws a line through the text, in the color of the text.
    pub const fn strikethrough(self) -> Self {
        self.with(Self::STRIKETHROUGH)
    }

    /// Ends a line that is too wide for its box with `…`, in place of the
    /// letters that do not fit. Only text that does not wrap has such lines;
    /// see [`TextWrap::NoWrap`].
    pub const fn ellipsis(self) -> Self {
        self.with(Self::ELLIPSIS)
    }

    /// Adds this many logical pixels after each letter. A negative value
    /// moves them closer together; one that is not a number counts as 0.
    pub const fn letter_spacing(self, pixels: f32) -> Self {
        const LIMIT: f32 = 10_000.0;
        let pixels = if pixels.is_nan() { 0.0 } else { pixels };
        let steps = (pixels.clamp(-LIMIT, LIMIT) * Self::SPACING_STEPS).round() as i32;
        Self {
            bits: (steps << Self::FLAG_BITS) | (self.bits & Self::FLAGS),
        }
    }

    pub const fn is_italic(self) -> bool {
        self.has(Self::ITALIC)
    }

    pub const fn has_underline(self) -> bool {
        self.has(Self::UNDERLINE)
    }

    pub const fn has_strikethrough(self) -> bool {
        self.has(Self::STRIKETHROUGH)
    }

    pub const fn has_ellipsis(self) -> bool {
        self.has(Self::ELLIPSIS)
    }

    /// In logical pixels.
    pub const fn letter_spacing_value(self) -> f32 {
        (self.bits >> Self::FLAG_BITS) as f32 / Self::SPACING_STEPS
    }

    /// How far glyphs of `font_size` may reach beside their text.
    pub(crate) fn side_overhang(self, font_size: f32) -> f32 {
        /// Of the font size. Fonts slant by up to about 15 degrees.
        const SLANT: f32 = 0.3;
        if self.is_italic() {
            font_size * SLANT
        } else {
            0.0
        }
    }
}

impl std::fmt::Debug for FontVariant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontVariant")
            .field("italic", &self.is_italic())
            .field("underline", &self.has_underline())
            .field("strikethrough", &self.has_strikethrough())
            .field("ellipsis", &self.has_ellipsis())
            .field("letter_spacing", &self.letter_spacing_value())
            .finish()
    }
}

pub trait IntoFontWeight {
    fn into_font_weight(self) -> FontWeight;
}

impl IntoFontWeight for FontWeight {
    fn into_font_weight(self) -> FontWeight {
        self
    }
}

impl IntoFontWeight for u16 {
    fn into_font_weight(self) -> FontWeight {
        FontWeight::new(self)
    }
}

impl IntoFontWeight for u32 {
    fn into_font_weight(self) -> FontWeight {
        FontWeight::new(self as u16)
    }
}

impl IntoFontWeight for usize {
    fn into_font_weight(self) -> FontWeight {
        FontWeight::new(self as u16)
    }
}

impl IntoFontWeight for i32 {
    fn into_font_weight(self) -> FontWeight {
        FontWeight::new(self.max(0) as u16)
    }
}

impl IntoFontWeight for i64 {
    fn into_font_weight(self) -> FontWeight {
        FontWeight::new(self.max(0) as u16)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FontSize {
    Px(f32),
    Em(f32),
    Rem(f32),
    Percent(f32),
    Vw(f32),
    Vh(f32),
}

impl FontSize {
    pub const fn px(value: f32) -> Self {
        Self::Px(value)
    }

    pub const fn em(value: f32) -> Self {
        Self::Em(value)
    }

    pub const fn rem(value: f32) -> Self {
        Self::Rem(value)
    }

    pub const fn percent(value: f32) -> Self {
        Self::Percent(value)
    }

    pub const fn vw(value: f32) -> Self {
        Self::Vw(value)
    }

    pub const fn vh(value: f32) -> Self {
        Self::Vh(value)
    }

    pub(crate) fn follows_viewport(self) -> bool {
        matches!(self, Self::Vw(_) | Self::Vh(_))
    }

    pub fn resolve_px(
        self,
        parent_font_size_px: f32,
        root_font_size_px: f32,
        viewport_width: f32,
        viewport_height: f32,
    ) -> f32 {
        let parent = parent_font_size_px.max(0.0);
        let root = root_font_size_px.max(0.0);
        let vw = viewport_width.max(0.0);
        let vh = viewport_height.max(0.0);
        match self {
            Self::Px(value) => value.max(0.0),
            Self::Em(value) => (parent * value).max(0.0),
            Self::Rem(value) => (root * value).max(0.0),
            Self::Percent(value) => (parent * value * 0.01).max(0.0),
            Self::Vw(value) => (vw * value * 0.01).max(0.0),
            Self::Vh(value) => (vh * value * 0.01).max(0.0),
        }
    }
}

pub trait IntoFontSize {
    fn into_font_size(self) -> FontSize;
}

impl IntoFontSize for FontSize {
    fn into_font_size(self) -> FontSize {
        self
    }
}

impl IntoFontSize for f32 {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self)
    }
}

impl IntoFontSize for f64 {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self as f32)
    }
}

impl IntoFontSize for i32 {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self as f32)
    }
}

impl IntoFontSize for i64 {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self as f32)
    }
}

impl IntoFontSize for u32 {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self as f32)
    }
}

impl IntoFontSize for usize {
    fn into_font_size(self) -> FontSize {
        FontSize::px(self as f32)
    }
}

impl From<f32> for FontSize {
    fn from(value: f32) -> Self {
        FontSize::px(value)
    }
}

impl From<f64> for FontSize {
    fn from(value: f64) -> Self {
        FontSize::px(value as f32)
    }
}

impl From<i32> for FontSize {
    fn from(value: i32) -> Self {
        FontSize::px(value as f32)
    }
}

impl From<i64> for FontSize {
    fn from(value: i64) -> Self {
        FontSize::px(value as f32)
    }
}

impl From<u32> for FontSize {
    fn from(value: u32) -> Self {
        FontSize::px(value as f32)
    }
}

impl From<usize> for FontSize {
    fn from(value: usize) -> Self {
        FontSize::px(value as f32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineHeight(f32);

impl LineHeight {
    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWrap {
    Wrap,
    NoWrap,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opacity(f32);

impl Opacity {
    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> f32 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flex {
    grow: f32,
    shrink: f32,
    basis: Option<Length>,
}

impl Flex {
    pub const fn new() -> Self {
        Self {
            grow: 0.0,
            shrink: 1.0,
            basis: None,
        }
    }

    pub const fn grow(mut self, value: f32) -> Self {
        self.grow = value;
        self
    }

    pub const fn shrink(mut self, value: f32) -> Self {
        self.shrink = value;
        self
    }

    pub fn basis<T>(mut self, value: T) -> Self
    where
        T: Into<Option<Length>>,
    {
        self.basis = value.into();
        self
    }

    pub const fn basis_auto(mut self) -> Self {
        self.basis = None;
        self
    }

    pub const fn grow_value(self) -> f32 {
        self.grow
    }

    pub const fn shrink_value(self) -> f32 {
        self.shrink
    }

    pub const fn basis_value(self) -> Option<Length> {
        self.basis
    }
}

pub const fn flex() -> Flex {
    Flex::new()
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ParsedValue {
    Layout(Layout),
    Flex(Flex),
    ScrollDirection(ScrollDirection),
    ScrollbarTheme(ScrollbarTheme),
    Cursor(Cursor),
    // Rare values far larger than the rest are behind a pointer, so a
    // declaration stays small: elements keep several copies of their style.
    // The computed position is this one, not a copy.
    Position(Arc<Position>),
    Auto,
    Length(Length),
    FontSize(FontSize),
    FontFamily(FontFamily),
    FontWeight(FontWeight),
    FontVariant(FontVariant),
    LineHeight(LineHeight),
    TextWrap(TextWrap),
    Opacity(Opacity),
    BoxShadow(Vec<BoxShadow>),
    Backdrop(Vec<Backdrop>),
    Transform(Transform),
    TransformOrigin(TransformOrigin),
    BackfaceVisibility(BackfaceVisibility),
    IgnorePointer(bool),
    Overflow(Overflow),
    Transition(Transitions),
    Animator(Box<Animator>),
    Color(StyleColor),
    Gradient(Box<Gradient>),
    VerticalAlign(VerticalAlign),
    TextAlign(TextAlign),
}

impl ParsedValue {
    pub(crate) fn position(position: Position) -> Self {
        Self::Position(Arc::new(position))
    }

    #[cfg(test)]
    pub(crate) fn color_like<T: ColorLike>(color: T) -> Self {
        Self::Color(color.to_style_color())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Declaration {
    pub(crate) property: PropertyId,
    pub(crate) value: ParsedValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SelectionStyle {
    background: Option<StyleColor>,
}

impl SelectionStyle {
    pub const fn new() -> Self {
        Self { background: None }
    }

    pub fn background<T: ColorLike>(mut self, color: T) -> Self {
        self.background = Some(color.to_style_color());
        self
    }

    pub fn background_color(&self) -> Option<&StyleColor> {
        self.background.as_ref()
    }

    pub fn set_background<T: ColorLike>(&mut self, color: T) {
        self.background = Some(color.to_style_color());
    }

    pub fn merge(self, rhs: Self) -> Self {
        Self {
            background: rhs.background.or(self.background),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Style {
    /// At most one declaration per property. A style holds a handful, so a
    /// scan beats an index that would cost every copy its own table.
    declarations: Vec<Declaration>,
    hover: Option<Box<Style>>,
    selection: Option<Box<SelectionStyle>>,
}

pub trait IntoStyleFieldValue<T> {
    fn into_style_field_value(self) -> T;
}

impl IntoStyleFieldValue<Length> for Length {
    fn into_style_field_value(self) -> Length {
        self
    }
}

impl IntoStyleFieldValue<Length> for f32 {
    fn into_style_field_value(self) -> Length {
        Length::px(self)
    }
}

impl IntoStyleFieldValue<Length> for f64 {
    fn into_style_field_value(self) -> Length {
        Length::px(self as f32)
    }
}

impl IntoStyleFieldValue<Length> for i32 {
    fn into_style_field_value(self) -> Length {
        Length::px(self as f32)
    }
}

impl IntoStyleFieldValue<Length> for i64 {
    fn into_style_field_value(self) -> Length {
        Length::px(self as f32)
    }
}

impl IntoStyleFieldValue<Length> for u32 {
    fn into_style_field_value(self) -> Length {
        Length::px(self as f32)
    }
}

impl IntoStyleFieldValue<Length> for usize {
    fn into_style_field_value(self) -> Length {
        Length::px(self as f32)
    }
}

impl IntoStyleFieldValue<FontSize> for FontSize {
    fn into_style_field_value(self) -> FontSize {
        self
    }
}

impl IntoStyleFieldValue<FontSize> for f32 {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<FontSize> for f64 {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<FontSize> for i32 {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<FontSize> for i64 {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<FontSize> for u32 {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<FontSize> for usize {
    fn into_style_field_value(self) -> FontSize {
        self.into_font_size()
    }
}

impl IntoStyleFieldValue<StyleColor> for Color {
    fn into_style_field_value(self) -> StyleColor {
        self.into()
    }
}

impl IntoStyleFieldValue<StyleColor> for OklchColor {
    fn into_style_field_value(self) -> StyleColor {
        self.into()
    }
}

impl<'a> IntoStyleFieldValue<StyleColor> for crate::style::HexColor<'a> {
    fn into_style_field_value(self) -> StyleColor {
        self.to_style_color()
    }
}

impl IntoStyleFieldValue<StyleColor> for &str {
    fn into_style_field_value(self) -> StyleColor {
        StyleColor::Srgb(self.into_color())
    }
}

impl IntoStyleFieldValue<StyleColor> for String {
    fn into_style_field_value(self) -> StyleColor {
        StyleColor::Srgb(self.into_color())
    }
}

impl IntoStyleFieldValue<StyleColor> for Box<dyn ColorLike> {
    fn into_style_field_value(self) -> StyleColor {
        self.to_style_color()
    }
}

impl IntoStyleFieldValue<FontWeight> for FontWeight {
    fn into_style_field_value(self) -> FontWeight {
        self
    }
}

impl IntoStyleFieldValue<FontWeight> for u16 {
    fn into_style_field_value(self) -> FontWeight {
        self.into_font_weight()
    }
}

impl IntoStyleFieldValue<FontWeight> for u32 {
    fn into_style_field_value(self) -> FontWeight {
        self.into_font_weight()
    }
}

impl IntoStyleFieldValue<FontWeight> for usize {
    fn into_style_field_value(self) -> FontWeight {
        self.into_font_weight()
    }
}

impl IntoStyleFieldValue<FontWeight> for i32 {
    fn into_style_field_value(self) -> FontWeight {
        self.into_font_weight()
    }
}

impl IntoStyleFieldValue<FontWeight> for i64 {
    fn into_style_field_value(self) -> FontWeight {
        self.into_font_weight()
    }
}

impl IntoStyleFieldValue<Flex> for Flex {
    fn into_style_field_value(self) -> Flex {
        self
    }
}

impl IntoStyleFieldValue<TextWrap> for TextWrap {
    fn into_style_field_value(self) -> TextWrap {
        self
    }
}

pub(crate) fn insert_style_length<V>(style: &mut Style, property: PropertyId, value: V)
where
    V: IntoStyleFieldValue<Length>,
{
    style.insert(
        property,
        ParsedValue::Length(value.into_style_field_value()),
    );
}

pub(crate) fn insert_style_font_size<V>(style: &mut Style, property: PropertyId, value: V)
where
    V: IntoStyleFieldValue<FontSize>,
{
    style.insert(
        property,
        ParsedValue::FontSize(value.into_style_field_value()),
    );
}

pub(crate) fn insert_style_font_weight<V>(style: &mut Style, property: PropertyId, value: V)
where
    V: IntoStyleFieldValue<FontWeight>,
{
    style.insert(
        property,
        ParsedValue::FontWeight(value.into_style_field_value()),
    );
}

pub(crate) fn insert_style_flex<V>(style: &mut Style, property: PropertyId, value: V)
where
    V: IntoStyleFieldValue<Flex>,
{
    style.insert(property, ParsedValue::Flex(value.into_style_field_value()));
}

pub(crate) fn insert_style_text_wrap<V>(style: &mut Style, property: PropertyId, value: V)
where
    V: IntoStyleFieldValue<TextWrap>,
{
    style.insert(
        property,
        ParsedValue::TextWrap(value.into_style_field_value()),
    );
}

impl Style {
    pub fn new() -> Self {
        Self::default()
    }

    /// The one empty style everything that declares nothing points at.
    /// The font size as it was written, in its own unit.
    pub(crate) fn font_size(&self) -> Option<FontSize> {
        match self.get(PropertyId::FontSize) {
            Some(ParsedValue::FontSize(size)) => Some(*size),
            _ => None,
        }
    }

    /// Whether the font size, also that while hovered, counts from the size of
    /// the viewport.
    pub(crate) fn font_size_follows_viewport(&self) -> bool {
        [Some(self), self.hover()]
            .into_iter()
            .flatten()
            .filter_map(Style::font_size)
            .any(FontSize::follows_viewport)
    }

    pub(crate) fn shared_empty() -> Rc<Self> {
        thread_local! {
            static EMPTY: Rc<Style> = Rc::default();
        }
        EMPTY.with(Rc::clone)
    }

    /// Makes room for exactly `count` more properties.
    pub(crate) fn reserve(&mut self, count: usize) {
        self.declarations.reserve_exact(count);
    }

    fn position_of(&self, property: PropertyId) -> Option<usize> {
        self.declarations
            .iter()
            .position(|declaration| declaration.property == property)
    }

    pub(crate) fn insert(&mut self, property: PropertyId, value: ParsedValue) {
        let declaration = Declaration { property, value };
        match self.position_of(property) {
            Some(i) => self.declarations[i] = declaration,
            None => self.declarations.push(declaration),
        }
    }

    pub(crate) fn get(&self, property: PropertyId) -> Option<&ParsedValue> {
        self.position_of(property)
            .map(|i| &self.declarations[i].value)
    }

    pub(crate) fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }

    pub(crate) fn remove(&mut self, property: PropertyId) -> Option<ParsedValue> {
        let idx = self.position_of(property)?;
        Some(self.declarations.swap_remove(idx).value)
    }

    /// Whether the two styles are equal once `properties` are left out of
    /// their own declarations. Hover and selection styles compare whole.
    pub(crate) fn eq_without_properties(&self, other: &Self, properties: &[PropertyId]) -> bool {
        fn kept<'a>(
            style: &'a Style,
            properties: &'a [PropertyId],
        ) -> impl Iterator<Item = &'a Declaration> {
            style
                .declarations
                .iter()
                .filter(move |declaration| !properties.contains(&declaration.property))
        }
        if self.hover != other.hover || self.selection != other.selection {
            return false;
        }
        // Styles of one origin mostly set the same properties in one order.
        let (ours, theirs) = (&self.declarations, &other.declarations);
        let pairs = || ours.iter().zip(theirs.iter());
        if ours.len() == theirs.len() && pairs().all(|(a, b)| a.property == b.property) {
            return pairs().all(|(a, b)| properties.contains(&a.property) || a.value == b.value);
        }
        kept(self, properties).eq(kept(other, properties))
    }

    pub fn hover(&self) -> Option<&Style> {
        self.hover.as_deref()
    }

    pub fn selection(&self) -> Option<&SelectionStyle> {
        self.selection.as_deref()
    }

    pub fn set_hover(&mut self, hover: Style) {
        self.hover = Some(Box::new(hover));
    }

    pub fn set_selection(&mut self, selection: SelectionStyle) {
        self.selection = Some(Box::new(selection));
    }

    pub fn with_hover(mut self, hover: Style) -> Self {
        self.set_hover(hover);
        self
    }

    pub fn with_selection(mut self, selection: SelectionStyle) -> Self {
        self.set_selection(selection);
        self
    }

    fn is_empty(&self) -> bool {
        self.declarations.is_empty() && self.hover.is_none() && self.selection.is_none()
    }

    pub fn merge(self, rhs: Self) -> Self {
        // A new element's style starts empty: take the other side whole
        // instead of inserting its declarations one by one.
        if self.is_empty() {
            return rhs;
        }
        if rhs.is_empty() {
            return self;
        }
        let mut merged = self;
        for declaration in rhs.declarations {
            merged.insert(declaration.property, declaration.value);
        }
        merged.hover = match (merged.hover.take(), rhs.hover) {
            (Some(lhs), Some(rhs)) => Some(Box::new((*lhs).merge(*rhs))),
            (Some(lhs), None) => Some(lhs),
            (None, Some(rhs)) => Some(rhs),
            (None, None) => None,
        };
        merged.selection = match (merged.selection.take(), rhs.selection) {
            (Some(lhs), Some(rhs)) => Some(Box::new((*lhs).merge(*rhs))),
            (Some(lhs), None) => Some(lhs),
            (None, Some(rhs)) => Some(rhs),
            (None, None) => None,
        };
        merged
    }

    /// [`merge`](Self::merge) for an `rhs` its owner keeps.
    pub(crate) fn merge_borrowed(mut self, rhs: &Self) -> Self {
        if self.is_empty() {
            return rhs.clone();
        }
        let added = rhs.declarations.iter();
        let added = added.filter(|new| self.position_of(new.property).is_none());
        self.reserve(added.count());
        for declaration in &rhs.declarations {
            self.insert(declaration.property, declaration.value.clone());
        }
        self.hover = match (self.hover.take(), &rhs.hover) {
            (Some(lhs), Some(rhs)) => Some(Box::new((*lhs).merge_borrowed(rhs))),
            (lhs, None) => lhs,
            (None, Some(rhs)) => Some(rhs.clone()),
        };
        self.selection = match (self.selection.take(), rhs.selection.as_deref()) {
            (Some(lhs), Some(rhs)) => Some(Box::new((*lhs).merge(*rhs))),
            (lhs, None) => lhs,
            (None, Some(rhs)) => Some(Box::new(*rhs)),
        };
        self
    }

    pub fn set_padding(&mut self, padding: Padding) {
        self.insert(
            PropertyId::PaddingTop,
            ParsedValue::Length(padding.top.into()),
        );
        self.insert(
            PropertyId::PaddingRight,
            ParsedValue::Length(padding.right.into()),
        );
        self.insert(
            PropertyId::PaddingBottom,
            ParsedValue::Length(padding.bottom.into()),
        );
        self.insert(
            PropertyId::PaddingLeft,
            ParsedValue::Length(padding.left.into()),
        );
    }

    pub fn with_padding(mut self, padding: Padding) -> Self {
        self.set_padding(padding);
        self
    }

    pub fn set_background(&mut self, background: Background) {
        match background {
            Background::Color(color) => {
                self.insert(
                    PropertyId::BackgroundColor,
                    ParsedValue::Color(color.to_style_color()),
                );
                let _ = self.remove(PropertyId::BackgroundImage);
            }
            Background::Gradient(gradient) => {
                self.insert(
                    PropertyId::BackgroundImage,
                    ParsedValue::Gradient(Box::new(gradient)),
                );
            }
        }
    }

    pub fn with_background(mut self, background: Background) -> Self {
        self.set_background(background);
        self
    }

    pub fn set_background_image(&mut self, gradient: Gradient) {
        self.insert(
            PropertyId::BackgroundImage,
            ParsedValue::Gradient(Box::new(gradient)),
        );
    }

    pub fn with_background_image(mut self, gradient: Gradient) -> Self {
        self.set_background_image(gradient);
        self
    }

    pub fn set_border_image(&mut self, gradient: Gradient) {
        self.insert(
            PropertyId::BorderImage,
            ParsedValue::Gradient(Box::new(gradient)),
        );
    }

    pub fn with_border_image(mut self, gradient: Gradient) -> Self {
        self.set_border_image(gradient);
        self
    }

    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.insert(PropertyId::Cursor, ParsedValue::Cursor(cursor));
    }

    pub fn with_cursor(mut self, cursor: Cursor) -> Self {
        self.set_cursor(cursor);
        self
    }

    pub fn set_font_variant(&mut self, font_variant: FontVariant) {
        self.insert(
            PropertyId::FontVariant,
            ParsedValue::FontVariant(font_variant),
        );
    }

    pub fn with_font_variant(mut self, font_variant: FontVariant) -> Self {
        self.set_font_variant(font_variant);
        self
    }

    pub fn set_text_wrap(&mut self, text_wrap: TextWrap) {
        self.insert(PropertyId::TextWrap, ParsedValue::TextWrap(text_wrap));
    }

    pub fn with_text_wrap(mut self, text_wrap: TextWrap) -> Self {
        self.set_text_wrap(text_wrap);
        self
    }

    /// Multiplier-style line height. Inherited typography prop.
    /// Pass the raw `f32` (e.g. `1.2`); construction matches the
    /// existing `LineHeight::new` API.
    pub fn set_line_height(&mut self, line_height: f32) {
        self.insert(
            PropertyId::LineHeight,
            ParsedValue::LineHeight(LineHeight::new(line_height)),
        );
    }

    pub fn with_line_height(mut self, line_height: f32) -> Self {
        self.set_line_height(line_height);
        self
    }

    pub fn set_vertical_align(&mut self, vertical_align: VerticalAlign) {
        self.insert(
            PropertyId::VerticalAlign,
            ParsedValue::VerticalAlign(vertical_align),
        );
    }

    pub fn set_text_align(&mut self, text_align: TextAlign) {
        self.insert(PropertyId::TextAlign, ParsedValue::TextAlign(text_align));
    }

    pub fn with_vertical_align(mut self, vertical_align: VerticalAlign) -> Self {
        self.set_vertical_align(vertical_align);
        self
    }

    pub fn set_border_radius(&mut self, border_radius: BorderRadius) {
        self.insert(
            PropertyId::BorderTopLeftRadius,
            ParsedValue::Length(border_radius.top_left),
        );
        self.insert(
            PropertyId::BorderTopRightRadius,
            ParsedValue::Length(border_radius.top_right),
        );
        self.insert(
            PropertyId::BorderBottomRightRadius,
            ParsedValue::Length(border_radius.bottom_right),
        );
        self.insert(
            PropertyId::BorderBottomLeftRadius,
            ParsedValue::Length(border_radius.bottom_left),
        );
    }

    pub fn with_border_radius(mut self, border_radius: BorderRadius) -> Self {
        self.set_border_radius(border_radius);
        self
    }

    pub fn set_border(&mut self, border: Border) {
        self.insert(
            PropertyId::BorderTopWidth,
            ParsedValue::Length(border.resolved_top_width().into()),
        );
        self.insert(
            PropertyId::BorderRightWidth,
            ParsedValue::Length(border.resolved_right_width().into()),
        );
        self.insert(
            PropertyId::BorderBottomWidth,
            ParsedValue::Length(border.resolved_bottom_width().into()),
        );
        self.insert(
            PropertyId::BorderLeftWidth,
            ParsedValue::Length(border.resolved_left_width().into()),
        );
        self.insert(
            PropertyId::BorderTopColor,
            ParsedValue::Color(border.resolved_top_color().to_color().into()),
        );
        self.insert(
            PropertyId::BorderRightColor,
            ParsedValue::Color(border.resolved_right_color().to_color().into()),
        );
        self.insert(
            PropertyId::BorderBottomColor,
            ParsedValue::Color(border.resolved_bottom_color().to_color().into()),
        );
        self.insert(
            PropertyId::BorderLeftColor,
            ParsedValue::Color(border.resolved_left_color().to_color().into()),
        );
    }

    pub fn with_border(mut self, border: Border) -> Self {
        self.set_border(border);
        self
    }

    pub fn set_box_shadow(&mut self, box_shadow: Vec<BoxShadow>) {
        self.insert(PropertyId::BoxShadow, ParsedValue::BoxShadow(box_shadow));
    }

    pub fn with_box_shadow(mut self, box_shadow: Vec<BoxShadow>) -> Self {
        self.set_box_shadow(box_shadow);
        self
    }

    pub fn set_transform(&mut self, transform: Transform) {
        self.insert(PropertyId::Transform, ParsedValue::Transform(transform));
    }

    pub fn with_transform(mut self, transform: Transform) -> Self {
        self.set_transform(transform);
        self
    }

    pub fn set_transform_origin(&mut self, transform_origin: TransformOrigin) {
        self.insert(
            PropertyId::TransformOrigin,
            ParsedValue::TransformOrigin(transform_origin),
        );
    }

    pub fn with_transform_origin(mut self, transform_origin: TransformOrigin) -> Self {
        self.set_transform_origin(transform_origin);
        self
    }

    pub fn set_flex(&mut self, flex: Flex) {
        self.insert(PropertyId::Flex, ParsedValue::Flex(flex));
    }

    pub fn with_flex(mut self, flex: Flex) -> Self {
        self.set_flex(flex);
        self
    }
}

impl Add for Style {
    type Output = Style;

    fn add(self, rhs: Self) -> Self::Output {
        self.merge(rhs)
    }
}
