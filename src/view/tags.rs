#![allow(missing_docs)]

//! Built-in RSX host tags and their typed prop schemas.

use crate::style::style_props::{AllStyleSet, NoStylePropSchema, StylePropTrait, TextStyleSet};
use crate::style::{
    Animator, Backdrop, BackfaceVisibility, BorderRadius, BoxShadow, Cursor, Flex, FontFamily,
    FontSize, FontVariant, FontWeight, IntoAnimationStyle, Layout, Length, NoPercent, Opacity,
    Overflow, Padding, Position, ScrollDirection, ScrollbarTheme, SelectionStyle, Style, TextAlign,
    TextWrap, Transform, TransformOrigin, Transitions, VerticalAlign,
};
use crate::ui::RsxNode;
use crate::ui::{
    BlurHandlerProp, ClickHandlerProp, ContextMenuHandlerProp, CopyHandlerProp, CutHandlerProp,
    DragEndHandlerProp, DragLeaveHandlerProp, DragOverHandlerProp, DragStartHandlerProp,
    DropHandlerProp, FocusHandlerProp, FromPropValue, IntoPropValue, KeyDownHandlerProp,
    KeyUpHandlerProp, PasteHandlerProp, PointerDownHandlerProp, PointerEnterHandlerProp,
    PointerLeaveHandlerProp, PointerMoveHandlerProp, PointerUpHandlerProp, SharedPropValue,
    TextAreaFocusHandlerProp, TextAreaRenderHandlerProp, TextChangeHandlerProp, props,
};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// The built-in container host tag.
pub struct Element;
/// The built-in single-line or wrapped text host tag.
pub struct Text;
/// The built-in editable text host tag.
pub struct TextArea;
/// Internal host tag emitted by [`TextArea`]'s schema render to wrap
/// each projection and atom in the inline child list. Carries the source
/// `char_range` for hit-test / caret / IME routing.
///
/// Not intended for direct author use — `<TextArea>` is the only
/// emitter. Manually placing a `<TextAreaProjectionSegment>` outside a
/// TextArea inline-flow context is unsupported.
pub struct TextAreaProjectionSegment;
/// The built-in image host tag.
pub struct Image;
/// The built-in svg host tag.
pub struct Svg;

/// Controls how an image is fitted into its allocated box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    Contain,
    Cover,
    Fill,
}

/// Controls how image textures are sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageSampling {
    Linear,
    Nearest,
}

/// Which colors an image shows of those it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageColors {
    /// All that the screen can show.
    #[default]
    Full,
    /// Only those of sRGB. A list of thumbnails has no need for more.
    Srgb,
}

/// What the bytes of [`ImageSource::Pixels`] stand for. A pixel has red, green,
/// blue and alpha, in this order, and the alpha is not multiplied into the
/// colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelFormat {
    /// sRGB, with a byte for each.
    #[default]
    Srgb,
    /// Display P3, with a byte for each.
    DisplayP3,
    /// Linear sRGB, with a little-endian 16-bit float for each. White is 1, and
    /// what is brighter has larger numbers. Colors that sRGB does not have go
    /// below 0 or above 1. The alpha is from 0 to 1. Every number has to be
    /// finite.
    LinearSrgbF16,
}

impl PixelFormat {
    pub(crate) fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Srgb | Self::DisplayP3 => 4,
            Self::LinearSrgbF16 => 8,
        }
    }

    pub(crate) fn texture_format(self) -> wgpu::TextureFormat {
        match self {
            Self::Srgb | Self::DisplayP3 => wgpu::TextureFormat::Rgba8UnormSrgb,
            Self::LinearSrgbF16 => wgpu::TextureFormat::Rgba16Float,
        }
    }
}

/// Declares the source backing an [`Image`] host tag.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageSource {
    Path(PathBuf),
    /// Rows from the top, in [`PixelFormat::Srgb`].
    Rgba {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
    /// Rows from the top, for a picture that the app has read itself.
    Pixels {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
        format: PixelFormat,
    },
}

/// Declares the source backing an [`Svg`] host tag.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SvgSource {
    Path(PathBuf),
    Content(String),
}

#[props]
pub struct ElementPropSchema {
    /// Optional mounted interval for a virtualized vertical scroll owner.
    pub scroll_window: Option<crate::ui::VerticalScrollWindow>,
    /// Lays out the in-flow children with a custom algorithm instead of the
    /// `layout` style; see [`crate::view::layout::LayoutPolicy`].
    pub custom_layout: Option<crate::view::layout::CustomLayout>,
    /// Data for the parent's custom layout, read with
    /// [`crate::view::layout::LayoutChild::data`].
    pub layout_data: Option<crate::view::layout::LayoutData>,
    /// Direct contacts, including secondary touches. Use meta.request_pointer_capture()
    /// to retain an individual contact on this element.
    pub on_contact: Option<crate::ui::ContactHandler>,
    /// Commands available when the keyboard target is within this input scope.
    pub shortcuts: Option<crate::ui::ShortcutMap>,
    pub on_gesture: Option<crate::ui::GestureHandler>,
    pub on_pointer_cancel: Option<crate::ui::PointerCancelHandler>,
    pub on_wheel: Option<crate::ui::WheelHandlerProp>,
    /// Told where the content is after it scrolled, at most once a frame.
    pub on_scroll: Option<crate::ui::ScrollHandler>,
    pub on_adjust: Option<crate::ui::AdjustHandler>,
    /// While mounted, restrict interaction to this dialog and its owned popup roots.
    pub modal: Option<bool>,
    /// Opt into keyboard clicks when focused. Does not implicitly set focusable.
    pub keyboard_activation: Option<crate::ui::KeyboardActivation>,
    /// Group or item participating in roving Tab navigation.
    pub roving: Option<crate::ui::RovingFocus>,
    /// Reveal a newly active descendant of the focused control after layout.
    pub active_descendant: Option<bool>,
    /// Join a modal from a separate subtree or viewport root in the same viewport.
    pub scope_owner: Option<crate::ui::NodeRef>,
    /// Binds this element's node to the ref; see [`crate::ui::NodeRef`].
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub anchor: Option<String>,
    pub debug_type: Option<crate::view::debug::DebugType>,
    pub style: Option<ElementStylePropSchema>,
    pub on_pointer_down: Option<PointerDownHandlerProp>,
    pub on_pointer_up: Option<PointerUpHandlerProp>,
    pub on_pointer_move: Option<PointerMoveHandlerProp>,
    pub on_pointer_enter: Option<PointerEnterHandlerProp>,
    pub on_pointer_leave: Option<PointerLeaveHandlerProp>,
    pub on_click: Option<ClickHandlerProp>,
    pub on_context_menu: Option<ContextMenuHandlerProp>,
    pub on_drag_start: Option<DragStartHandlerProp>,
    pub on_drag_over: Option<DragOverHandlerProp>,
    pub on_drag_leave: Option<DragLeaveHandlerProp>,
    pub on_drop: Option<DropHandlerProp>,
    pub on_drag_end: Option<DragEndHandlerProp>,
    /// Copy, cut and paste go to the focused element and bubble up from it.
    pub on_copy: Option<CopyHandlerProp>,
    pub on_cut: Option<CutHandlerProp>,
    pub on_paste: Option<PasteHandlerProp>,
    pub on_key_down: Option<KeyDownHandlerProp>,
    pub on_key_up: Option<KeyUpHandlerProp>,
    pub on_focus: Option<FocusHandlerProp>,
    pub on_blur: Option<BlurHandlerProp>,
}

/// The `style` prop of `<Element>`, `<Image>`, `<Svg>` and `<TextArea>`.
///
/// Every field is optional. An unset field keeps its default, or for an
/// inherited field the value of the nearest ancestor that sets it. The
/// inherited fields are [`color`](Self::color), [`cursor`](Self::cursor),
/// [`font`](Self::font), [`font_size`](Self::font_size),
/// [`font_weight`](Self::font_weight), [`font_variant`](Self::font_variant),
/// [`line_height`](Self::line_height),
/// [`selection`](Self::selection), [`text_wrap`](Self::text_wrap) and
/// [`vertical_align`](Self::vertical_align). All other fields apply to this
/// element only.
///
/// `<TextArea>` takes this schema but applies only `color`, `cursor`, `font`,
/// `font_size`, `font_weight`, `font_variant` (except its ellipsis),
/// `line_height`, `selection` and
/// `vertical_align`.
///
/// Children that overflow an element's content box (inside its border and
/// padding) are clipped to it, unless [`overflow`](Self::overflow) is visible.
#[derive(Clone)]
#[props]
pub struct ElementStylePropSchema {
    /// How the element is placed; see [`Position`]. Default
    /// [`Position::static_`]: the element stays in its parent's flow.
    ///
    /// - Only [`Position::absolute`] changes placement. Under static the
    ///   element stays in flow and its insets are ignored.
    /// - There is no CSS `relative` or `fixed`. For `fixed`, anchor an
    ///   absolute element to the viewport and clip it there, as `Snackbar`
    ///   does: `Position::absolute().anchor(Anchor::Viewport)
    ///   .clip(ClipMode::Viewport)`. To nudge an element from where it sits
    ///   in flow, use a [`transform`](Self::transform) translation.
    /// - An absolute element leaves the flow. It takes no room in its
    ///   parent's layout and does not count toward the parent's auto size or
    ///   scroll extent.
    /// - It is placed against its anchor: by default the parent's content
    ///   box (inside padding and border), moved by the parent's scroll
    ///   offset. [`Position::anchor`] can pick a named element (one whose
    ///   [`ElementPropSchema::anchor`] is set and that is placed earlier in
    ///   the same layout pass), the parent's border box, an ancestor or the
    ///   viewport; see [`Anchor`](crate::style::Anchor). A name that is not
    ///   found falls back to the default.
    /// - The `top`, `right`, `bottom` and `left` insets are distances from
    ///   the anchor's edges. A left or right percent resolves against the
    ///   anchor's width, a top or bottom percent against its height. Setting
    ///   both `left` and `right` sets the width; both `top` and `bottom` set
    ///   the height.
    /// - [`Position::origin`] shifts the element by a fraction of its own
    ///   size. [`Position::collision`] flips the element to the other side
    ///   of the anchor, or shifts it inside the viewport or the parent, when
    ///   it would overflow. [`Position::clip`] picks what clips it; see
    ///   [`ClipMode`](crate::style::ClipMode).
    ///
    /// `TransitionProperty::Position`, `X` and `Y` animate a change in where
    /// the element is placed. Not inherited.
    pub position: Option<Position>,
    /// The element's width. Default auto.
    ///
    /// - A [`Length::vw`] or [`Length::vh`] value resolves against the
    ///   viewport. A percent resolves against the parent's content-box width
    ///   (inside its padding and border). [`Length::calc`] combines units.
    /// - Auto sizes the element to its content, unless the parent's layout
    ///   assigns a width, as `flex` grow and shrink or a cross-axis stretch
    ///   do.
    /// - [`min_width`](Self::min_width) and [`max_width`](Self::max_width)
    ///   clamp the result.
    /// - In a [`Layout::Inline`] parent, an `Inline` element with no width
    ///   and no height flows as a span across the parent's lines. Setting
    ///   either makes it one box on a line.
    ///
    /// Changes animate with `TransitionProperty::Width` or `All`. Not
    /// inherited.
    pub width: Option<Length>,
    /// The element's height. Default auto. Units work as for
    /// [`width`](Self::width), with a percent resolving against the parent's
    /// content-box height.
    ///
    /// A percent needs a parent whose height is known: set explicitly, or
    /// assigned by the parent's own layout. Otherwise, for example when the
    /// parent sizes to its content, the percent does not resolve and gives
    /// no height.
    ///
    /// [`min_height`](Self::min_height) and [`max_height`](Self::max_height)
    /// clamp the result. Changes animate with `TransitionProperty::Height` or
    /// `All`. Not inherited.
    pub height: Option<Length>,
    /// Lower bound for the width. Default 0. A percent resolves against the
    /// parent's content-box width. When it is larger than
    /// [`max_width`](Self::max_width), `min_width` wins.
    ///
    /// In a [`Layout::Flex`] row, setting it (even to zero) replaces the
    /// automatic minimum, so a child without a width or basis can shrink
    /// below its content size. Not inherited.
    pub min_width: Option<Length>,
    /// Upper bound for the width. Default none. A percent resolves against
    /// the parent's content-box width. It never goes below
    /// [`min_width`](Self::min_width). Not inherited.
    pub max_width: Option<Length>,
    /// Lower bound for the height. Default 0. A percent resolves against the
    /// parent's content-box height. When it is larger than
    /// [`max_height`](Self::max_height), `min_height` wins.
    ///
    /// In a [`Layout::Flex`] column, setting it (even to zero) replaces the
    /// automatic minimum, so a child without a height or basis can shrink
    /// below its content size. Not inherited.
    pub min_height: Option<Length>,
    /// Upper bound for the height. Default none. A percent resolves against
    /// the parent's content-box height. It never goes below
    /// [`min_height`](Self::min_height). Not inherited.
    pub max_height: Option<Length>,
    /// How the element arranges its children; see [`Layout`]. Default
    /// [`Layout::Inline`]. Not inherited.
    pub layout: Option<Layout>,
    /// How this element grows, shrinks and sets its starting size when its
    /// parent's layout is [`Layout::Flex`]; any other parent layout ignores
    /// it. See [`Flex`], built with [`flex()`](crate::style::flex).
    ///
    /// Default: grow 0, shrink 1, basis auto. Negative grow or shrink counts
    /// as 0. A percent basis resolves against the parent's content-box size
    /// along its main axis. [`Layout::Flex`] describes how an auto basis
    /// behaves. Not inherited.
    pub flex: Option<Flex>,
    /// Space between children. Default 0.
    ///
    /// - [`Layout::Flex`] and [`Layout::Flow`]: between neighbouring
    ///   children on a line and, in a wrapping `Flow`, between lines.
    /// - [`Layout::Inline`]: horizontal space between neighbouring children
    ///   on a line. It adds no space between lines.
    ///
    /// `TransitionProperty::Gap` animates it. Not inherited.
    pub gap: Option<Length<NoPercent>>,
    /// Lets the user scroll the content along the chosen axis, or both, when
    /// it is larger than the element. Default [`ScrollDirection::None`].
    ///
    /// Children are measured and placed with an available size of
    /// 1,000,000 px along the scroll axis, so the element's size does not
    /// limit them there. Percent sizes of children still resolve against the
    /// element's visible content box. An `Inline` element still breaks its
    /// lines at its own width. Not inherited.
    pub scroll_direction: Option<ScrollDirection>,
    /// What happens to children that do not fit in the content box (inside
    /// the border and padding). Default [`Overflow::Clip`].
    ///
    /// - [`Overflow::Clip`]: they are cut off there, also at the rounded
    ///   corners, and cannot be hit outside of it.
    /// - [`Overflow::Visible`]: they are drawn outside of it too, and can be
    ///   hit there. Layout does not change. Also the rounded corners do not
    ///   cut them. With [`scroll_direction`](Self::scroll_direction) the
    ///   element still scrolls, and its content shows past its edges.
    ///
    /// It is for the children of this element alone: elements further out
    /// still clip them, each by its own `overflow`. Does not animate. Not
    /// inherited.
    pub overflow: Option<Overflow>,
    /// Whether the scrollbars suit a light or a dark interface. Default
    /// [`ScrollbarTheme::Auto`]: dark where the text [`color`](Self::color)
    /// is light, else light. It looks at that color alone, not at what is
    /// behind the scrollbar. Inherited, so setting it once at the root is
    /// enough.
    pub scrollbar_theme: Option<ScrollbarTheme>,
    /// The mouse cursor while the pointer is over this element. Default
    /// [`Cursor::Default`]. Inherited: descendants, including child text,
    /// use it unless they set their own.
    ///
    /// The cursor shown is the one of the element directly under the
    /// pointer, so over a child it is the child's value.
    pub cursor: Option<Cursor>,
    /// Text color. The element draws no text itself: descendant `Text`,
    /// `TextArea` and bare text use it unless they set their own. Inherited.
    /// When nothing sets a color, text is drawn in `#111111`.
    ///
    /// A `Color` [`transition`](Self::transition) or a color keyframe in
    /// [`animator`](Self::animator) recolors the inheriting `Text` every
    /// frame, as CSS inherits the animated value. A `TextArea` does not
    /// follow the animation: it takes the new color when the style changes.
    pub color: Option<crate::style::StyleColor>,
    /// Border widths and colors per side; see [`Border`](crate::style::Border).
    /// Default: no border.
    ///
    /// A border takes room: it adds to an auto size and shrinks the content
    /// box. A percent width resolves against the parent's content box: left
    /// and right against its width, top and bottom against its height.
    /// Where the left and right sides are wider than the element together, or
    /// the top and bottom sides higher, those two shrink in proportion to fit.
    /// [`border_image`](Self::border_image), when set, replaces the colors.
    ///
    /// `TransitionProperty::BorderColor` animates the colors and
    /// `TransitionProperty::BorderWidth` the widths. Not inherited.
    pub border: Option<crate::style::Border>,
    /// Shorthand for [`background_color`](Self::background_color) (from a
    /// color) or [`background_image`](Self::background_image) (from a
    /// gradient). Each of those fields, when set, wins over the matching
    /// part of this one. Not inherited.
    pub background: Option<crate::style::Background>,
    /// Fill color of the area inside the border. Default transparent. Wins
    /// over a color from [`background`](Self::background).
    ///
    /// When a [`background_image`](Self::background_image) is set, the
    /// gradient is drawn instead and this color does not show. Animates with
    /// `TransitionProperty::BackgroundColor`. Not inherited.
    pub background_color: Option<crate::style::StyleColor>,
    /// Gradient fill of the area inside the border, laid out over the
    /// element's box. Wins over a gradient from
    /// [`background`](Self::background), and is drawn instead of
    /// [`background_color`](Self::background_color).
    ///
    /// An inline span (an `Inline` element without width or height in an
    /// `Inline` parent) does not draw it. Does not animate. Not inherited.
    pub background_image: Option<crate::style::Gradient>,
    /// Gradient that paints the border instead of the border colors. It
    /// shows only where [`border`](Self::border) gives a side a width.
    ///
    /// An inline span (an `Inline` element without width or height in an
    /// `Inline` parent) does not draw it. Does not animate. Not inherited.
    pub border_image: Option<crate::style::Gradient>,
    /// Font families for descendant text, in order of preference; see
    /// [`FontFamily`]. Default: none, which uses the default font.
    /// Inherited.
    pub font: Option<FontFamily>,
    /// Text size for descendant text. A number is pixels; see [`FontSize`]
    /// for the other units. `em` and percent are relative to the inherited
    /// size, `rem` to the root size (the viewport style's font size, 16 px
    /// unless set), and `vw` and `vh` to the viewport. Negative sizes count
    /// as 0.
    ///
    /// Default 16 px. Inherited. No transition property animates it.
    pub font_size: Option<FontSize>,
    /// Weight for descendant text, from 100 to 900 (400 normal, 700 bold).
    /// Values outside that range are clamped. Default 400. Inherited.
    pub font_weight: Option<FontWeight>,
    /// Italic, underline, strikethrough, letter spacing and ellipsis for
    /// descendant text; see [`FontVariant`]. A value replaces the inherited
    /// one as a whole: text in an italic element that sets only an underline
    /// is not italic. Default [`FontVariant::NORMAL`]. Inherited.
    ///
    /// The ellipsis needs [`text_wrap`](Self::text_wrap) to be
    /// [`TextWrap::NoWrap`]. On an element with [`Layout::Inline`], this
    /// element's own value decides whether its lines end in one.
    pub font_variant: Option<FontVariant>,
    /// Whether text breaks into lines at the available width
    /// ([`TextWrap::Wrap`], the default) or stays on one line
    /// ([`TextWrap::NoWrap`]). On an element with [`Layout::Inline`], this
    /// element's own value decides whether its inline content wraps.
    /// Inherited.
    pub text_wrap: Option<TextWrap>,
    /// Line height as a multiplier of the font size, not a length: `1.5`
    /// makes each line 1.5 times the font size tall. Negative values count
    /// as 0.
    ///
    /// Default 1.2; a `Text` that gets no line height from anywhere uses
    /// 1.25. Inherited. Does not animate.
    pub line_height: Option<f64>,
    /// Where an item sits vertically in its line: on the baseline (the
    /// default) or at the top, middle or bottom of the line box; see
    /// [`VerticalAlign`].
    ///
    /// Only items on the lines of a [`Layout::Inline`] element read it, such
    /// as text and inline child elements. Other layouts ignore it.
    /// Inherited.
    pub vertical_align: Option<VerticalAlign>,
    /// Corner radii; see [`BorderRadius`]. Default 0. A percent resolves
    /// against the element's own shorter side.
    ///
    /// Rounds the background, the border and the shadows, and clips
    /// children to the rounded content box. Pointer hit testing still uses
    /// the full rectangle. Does not change layout. Animates with
    /// `TransitionProperty::BorderRadius`. Not inherited.
    pub border_radius: Option<BorderRadius>,
    /// Overrides applied while the pointer is over this element or one of
    /// its descendants; see [`HoverElementStylePropSchema`].
    pub hover: Option<HoverElementStylePropSchema>,
    /// Text selection style; see [`SelectionStylePropSchema`]. Only a
    /// `TextArea` draws a selection, using the highlight color from its own
    /// style or else from the nearest ancestor that sets one, and its
    /// default color when none does. Inherited.
    pub selection: Option<SelectionStylePropSchema>,
    /// Opacity from 0 (invisible) to 1 (opaque). Values outside are
    /// clamped. Default 1.
    ///
    /// It fades the element and all of its descendants as one group, like
    /// CSS `opacity`. Paint only: layout does not change, and a fully
    /// transparent element still receives pointer events, unless
    /// [`ignore_pointer`](Self::ignore_pointer) is set. Animates with
    /// `TransitionProperty::Opacity`. Not inherited.
    pub opacity: Option<Opacity>,
    /// Shadows drawn around the element, or inside it for an `inset`
    /// shadow; see [`BoxShadow`]. Default none.
    ///
    /// Paint only: shadows do not change layout size or position. They
    /// follow [`border_radius`](Self::border_radius). Animates with
    /// `TransitionProperty::BoxShadow`. Not inherited.
    pub box_shadow: Option<Vec<BoxShadow>>,
    /// Effects on what is already drawn behind the element, in order; see
    /// [`Backdrop`]. Default none.
    ///
    /// Takes one effect or a list: `Backdrop::blur(Length::px(10.0))` or
    /// `[Backdrop::blur(Length::px(10.0)), Backdrop::contrast(0.5)]`. The
    /// result is drawn below the element's own shadows, background and
    /// contents, inside its [`border_radius`](Self::border_radius), so it
    /// shows only where the background is not opaque.
    ///
    /// The element sees everything drawn before it, up to the nearest
    /// ancestor with a [`transform`](Self::transform) or an
    /// [`opacity`](Self::opacity) below 1, and only what is inside that one.
    /// Its own do not matter: the result moves and fades with the element,
    /// and a blur grows with its scale. Neither do ancestors that scroll or
    /// clip.
    ///
    /// Paint only: layout does not change. Animates with
    /// `TransitionProperty::Backdrop`: effects at the same place in both lists
    /// change bit by bit, and one that only one list has comes or goes. Lists
    /// with different effects at the same place change at once. A `TextArea`
    /// ignores it. Not inherited.
    pub backdrop: Option<Vec<Backdrop>>,
    /// Space between the border and the content, per side; see [`Padding`].
    /// Default 0.
    ///
    /// Padding adds to an auto size and shrinks the content box, and
    /// children that overflow into it are clipped, see
    /// [`overflow`](Self::overflow).
    ///
    /// `TransitionProperty::Padding` animates it. Not inherited.
    pub padding: Option<Padding>,
    /// Translates, scales, rotates or projects the element and its
    /// descendants as drawn; see [`Transform`]. Entries combine in order, as
    /// in CSS. A percent translation resolves against the element's own
    /// size, and [`transform_origin`](Self::transform_origin) sets the
    /// pivot.
    ///
    /// Layout does not change: the parent and siblings still see the
    /// untransformed box. Pointer hit testing follows the transform.
    /// Animates with `TransitionProperty::Transform`. Not inherited.
    pub transform: Option<Transform>,
    /// The point that [`transform`](Self::transform) scales and rotates
    /// around; see [`TransformOrigin`]. Default the center (50%, 50%).
    /// Percents resolve against the element's own size. Animates with
    /// `TransitionProperty::TransformOrigin`. Not inherited.
    pub transform_origin: Option<TransformOrigin>,
    /// Whether the element stays visible when its own transform turns its
    /// back to the viewer; see [`BackfaceVisibility`]. Default visible. A
    /// hidden, back-facing element and its subtree are neither drawn nor
    /// hit-tested. Does not animate. Not inherited.
    pub backface_visibility: Option<BackfaceVisibility>,
    /// Whether the mouse and touches pass through the element and all of its
    /// descendants to what is below, like CSS `pointer-events: none`. Default
    /// false.
    ///
    /// Clicks, drags, the wheel, hover and the cursor then act as if they
    /// were not there. A descendant cannot turn it off for itself. Drawing,
    /// layout, keyboard focus and screen readers do not change. A press that
    /// is captured goes on until its release. There is no hover version.
    pub ignore_pointer: Option<bool>,
    /// Animations for changes to this element's style and layout. Each
    /// [`Transition`](crate::style::Transition) names a
    /// [`TransitionProperty`](crate::style::TransitionProperty), a duration
    /// and a delay in milliseconds, and a timing curve (linear by default).
    ///
    /// - `Opacity`, `Color`, `BackgroundColor`, `BorderColor` (all four
    ///   sides), `BorderRadius`, `BoxShadow`, `Transform` and
    ///   `TransformOrigin` animate when the computed value changes, for
    ///   example when [`hover`](Self::hover) starts or after a re-render.
    /// - `Padding`, `BorderWidth` (both all four sides) and `Gap` animate
    ///   the same way. A change between a pixel and a percent value stays
    ///   correct while the percent base changes, as in CSS. The element
    ///   lays out again every frame of the animation, and so do its
    ///   children.
    /// - `Width` and `Height` animate the laid-out size, whatever changed
    ///   it: this element's style, its content or its parent's layout.
    /// - `Position`, `X` (or `PositionX`) and `Y` (or `PositionY`) animate a
    ///   change in where the element sits relative to its parent.
    /// - `All` covers the style values above plus `Width` and `Height`, but
    ///   not the position.
    ///
    /// An auto-sized element whose padding, border width or gap animates
    /// changes size every frame. With a `Width` or `Height` transition (or
    /// `All`) on it or on an auto-sized ancestor, that size transition
    /// restarts toward each new size, so the size trails the padding.
    ///
    /// The style an element is first built with does not animate. Not
    /// inherited.
    pub transition: Option<Transitions>,
    /// Keyframe animations that run on this element; see [`Animator`] and
    /// [`Animation`](crate::style::Animation). Keyframes animate opacity,
    /// color, background color, border colors, border radius, box shadow,
    /// transform, transform origin, and pixel widths and heights.
    ///
    /// The animator starts when it is first set or when its value changes.
    /// Setting an equal value again does not restart it, and removing it
    /// stops it. Durations default to 0, so give the animator or each
    /// animation a duration. Not inherited.
    pub animator: Option<Animator>,
}

/// Style overrides for [`ElementStylePropSchema::hover`], applied while the
/// element is hovered: while the pointer is over the element or over one of
/// its descendants.
///
/// While hovered, each field set here replaces the same field of the base
/// style; unset fields keep the base value. When the pointer leaves, the
/// base style returns. Both changes animate like any other style change,
/// using the [`transition`](Self::transition) list of the state being
/// entered: this one when hover starts, the base one when it ends.
///
/// - `<Element>`, `<Image>` and `<Svg>` apply hover. `<TextArea>` does not.
/// - The inherited fields (`color`, `cursor`, `font`, `font_size`,
///   `font_weight`, `font_variant`, `line_height`, `text_wrap` and
///   `vertical_align`) pass
///   down while hovered, as the base values do: a hover `color` recolors
///   child text that does not set its own, and a hover `cursor` also shows
///   over such a child. When hover ends, the descendants take the base
///   values again.
/// - A hover `background` color cannot hide a base `background_image`,
///   because a gradient is drawn instead of the color.
#[derive(Clone)]
#[props]
pub struct HoverElementStylePropSchema {
    /// While hovered, replaces [`ElementStylePropSchema::position`].
    pub position: Option<Position>,
    /// While hovered, replaces [`ElementStylePropSchema::width`].
    pub width: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::height`].
    pub height: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::min_width`].
    pub min_width: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::max_width`].
    pub max_width: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::min_height`].
    pub min_height: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::max_height`].
    pub max_height: Option<Length>,
    /// While hovered, replaces [`ElementStylePropSchema::layout`].
    pub layout: Option<Layout>,
    /// While hovered, replaces [`ElementStylePropSchema::flex`].
    pub flex: Option<Flex>,
    /// While hovered, replaces [`ElementStylePropSchema::gap`].
    pub gap: Option<Length<NoPercent>>,
    /// While hovered, replaces [`ElementStylePropSchema::scroll_direction`].
    pub scroll_direction: Option<ScrollDirection>,
    /// While hovered, replaces [`ElementStylePropSchema::overflow`].
    pub overflow: Option<Overflow>,
    /// While hovered, replaces [`ElementStylePropSchema::scrollbar_theme`],
    /// also for descendants that do not set their own.
    pub scrollbar_theme: Option<ScrollbarTheme>,
    /// While hovered, replaces [`ElementStylePropSchema::cursor`], also for
    /// descendants that do not set their own.
    pub cursor: Option<Cursor>,
    /// While hovered, replaces [`ElementStylePropSchema::color`], also for
    /// descendant text that does not set its own.
    pub color: Option<crate::style::StyleColor>,
    /// While hovered, replaces [`ElementStylePropSchema::border`], all four
    /// sides.
    pub border: Option<crate::style::Border>,
    /// While hovered, replaces the matching part of
    /// [`ElementStylePropSchema::background`]: a color replaces the
    /// background color and a gradient replaces the background image.
    pub background: Option<crate::style::Background>,
    /// While hovered, replaces [`ElementStylePropSchema::background_color`].
    pub background_color: Option<crate::style::StyleColor>,
    /// While hovered, replaces [`ElementStylePropSchema::background_image`].
    pub background_image: Option<crate::style::Gradient>,
    /// While hovered, replaces [`ElementStylePropSchema::border_image`].
    pub border_image: Option<crate::style::Gradient>,
    /// While hovered, replaces [`ElementStylePropSchema::font`], also for
    /// descendant text that does not set its own.
    pub font: Option<FontFamily>,
    /// While hovered, replaces [`ElementStylePropSchema::font_size`], also
    /// for descendant text that does not set its own.
    pub font_size: Option<FontSize>,
    /// While hovered, replaces [`ElementStylePropSchema::font_weight`], also
    /// for descendant text that does not set its own.
    pub font_weight: Option<FontWeight>,
    /// While hovered, replaces [`ElementStylePropSchema::font_variant`] as a
    /// whole, also for descendant text that does not set its own.
    pub font_variant: Option<FontVariant>,
    /// While hovered, replaces [`ElementStylePropSchema::text_wrap`], also
    /// for descendants that do not set their own.
    pub text_wrap: Option<TextWrap>,
    /// While hovered, replaces [`ElementStylePropSchema::line_height`], also
    /// for descendants that do not set their own.
    pub line_height: Option<f64>,
    /// While hovered, replaces [`ElementStylePropSchema::vertical_align`],
    /// also for descendants that do not set their own.
    pub vertical_align: Option<VerticalAlign>,
    /// While hovered, replaces [`ElementStylePropSchema::border_radius`], all
    /// four corners.
    pub border_radius: Option<BorderRadius>,
    /// Has no effect: hover overrides do not reach a `TextArea`, the only
    /// host that draws a selection.
    pub selection: Option<SelectionStylePropSchema>,
    /// While hovered, replaces [`ElementStylePropSchema::opacity`].
    pub opacity: Option<Opacity>,
    /// While hovered, replaces [`ElementStylePropSchema::box_shadow`], the
    /// whole list.
    pub box_shadow: Option<Vec<BoxShadow>>,
    /// While hovered, replaces [`ElementStylePropSchema::backdrop`], the
    /// whole list.
    pub backdrop: Option<Vec<Backdrop>>,
    /// While hovered, replaces [`ElementStylePropSchema::padding`], all four
    /// sides.
    pub padding: Option<Padding>,
    /// While hovered, replaces [`ElementStylePropSchema::transform`], the
    /// whole list.
    pub transform: Option<Transform>,
    /// While hovered, replaces [`ElementStylePropSchema::transform_origin`].
    pub transform_origin: Option<TransformOrigin>,
    /// While hovered, replaces
    /// [`ElementStylePropSchema::backface_visibility`].
    pub backface_visibility: Option<BackfaceVisibility>,
    /// While hovered, replaces [`ElementStylePropSchema::transition`], the
    /// whole list. This list animates the change into the hovered state.
    pub transition: Option<Transitions>,
    /// While hovered, replaces [`ElementStylePropSchema::animator`].
    pub animator: Option<Animator>,
}

/// The `style` prop of `<Text>`, which sets everything about the text.
///
/// `<Text>` applies every field. It takes no hover style and no event
/// handlers; wrap it in an `<Element>` for those.
///
/// An unset `color`, `cursor`, `font`, `font_size`, `font_weight`,
/// `font_variant`, `line_height` or `text_wrap` takes the value of the nearest ancestor that
/// sets it, as does the vertical alignment, or else the default. Removing a
/// field from the style on a later update does the same.
///
/// A Text box is sized by its text: it wraps at the width its parent gives
/// it and is as tall as its lines. To give text a size, set it on a
/// wrapping `<Element>`.
///
/// In a parent with [`Layout::Inline`] (the default), the parent lays the
/// text out in its own lines. There `text_wrap` and
/// [`text_align`](Self::text_align) have no effect.
#[derive(Clone)]
#[props]
pub struct TextStylePropSchema {
    /// Text color. Default: the inherited color, or `#111111` when no
    /// ancestor sets one.
    pub color: Option<crate::style::StyleColor>,
    /// Font families in order of preference; see [`FontFamily`]. Default:
    /// inherited.
    pub font: Option<FontFamily>,
    /// Text size; see [`ElementStylePropSchema::font_size`] for the units.
    /// `em` and percent are relative to the inherited size. Default:
    /// inherited, 16 px at the root.
    pub font_size: Option<FontSize>,
    /// Weight from 100 to 900 (400 normal, 700 bold); values outside are
    /// clamped. Default: inherited, else 400.
    pub font_weight: Option<FontWeight>,
    /// Italic, underline, strikethrough, letter spacing and ellipsis; see
    /// [`FontVariant`]. A value replaces the inherited one as a whole.
    /// Default: inherited, else [`FontVariant::NORMAL`].
    ///
    /// The ellipsis needs [`text_wrap`](Self::text_wrap) to be
    /// [`TextWrap::NoWrap`]. It has no effect in a [`Layout::Inline`]
    /// parent: the `font_variant` of the element that lays out those lines
    /// decides whether they end in one.
    pub font_variant: Option<FontVariant>,
    /// Whether the text wraps at the box width ([`TextWrap::Wrap`]) or stays
    /// on one line ([`TextWrap::NoWrap`]). Default: inherited, else `Wrap`.
    ///
    /// No effect in a [`Layout::Inline`] parent: the `text_wrap` of the
    /// element that lays out those lines decides.
    pub text_wrap: Option<TextWrap>,
    /// Line height as a multiplier of the font size, not a length: `1.5`
    /// makes each line 1.5 times the font size tall. Negative values count
    /// as 0. Default: inherited, else 1.25.
    pub line_height: Option<f64>,
    /// Horizontal alignment of each line inside the text box: left (the
    /// default), center or right. Not inherited.
    ///
    /// No effect in a [`Layout::Inline`] parent (the default layout): its
    /// lines always start at the left. It applies when the parent lays the
    /// `Text` out as a box, as [`Layout::Flow`] does.
    pub text_align: Option<TextAlign>,
    /// The mouse cursor while the pointer is over this text. Default:
    /// inherited, else [`Cursor::Default`].
    pub cursor: Option<Cursor>,
    /// Opacity from 0 (invisible) to 1 (opaque). Values outside are
    /// clamped. Default 1. Paint only.
    pub opacity: Option<Opacity>,
    /// Translates, scales or rotates the drawn text without changing its
    /// layout; see [`ElementStylePropSchema::transform`]. A percent
    /// translation resolves against the text box size.
    pub transform: Option<Transform>,
    /// The point that [`transform`](Self::transform) scales and rotates
    /// around. Default the center of the text box. Percents resolve against
    /// the text box size.
    pub transform_origin: Option<TransformOrigin>,
    /// Whether the text stays visible when its transform turns its back to
    /// the viewer; see [`BackfaceVisibility`]. Default visible.
    pub backface_visibility: Option<BackfaceVisibility>,
    /// Whether the mouse and touches pass through the text to what is below;
    /// see [`ElementStylePropSchema::ignore_pointer`]. Default false.
    pub ignore_pointer: Option<bool>,
    /// Animations for changes to this text's style, as
    /// [`ElementStylePropSchema::transition`] runs them for an element:
    /// `Color`, `Opacity`, `Transform`, `TransformOrigin` and `All` animate
    /// when this style changes their value. The other properties do not
    /// apply to text. The style the text is first built with does not
    /// animate, and a color it inherits follows the animating ancestor
    /// instead; see [`ElementStylePropSchema::color`].
    pub transition: Option<Transitions>,
}

/// Text selection style, used by [`ElementStylePropSchema::selection`] and
/// [`HoverElementStylePropSchema::selection`]. Only a `TextArea` draws a
/// selection.
#[derive(Clone)]
#[props]
pub struct SelectionStylePropSchema {
    /// Highlight color for selected text. Only a color is kept; a gradient
    /// is ignored.
    pub background: Option<crate::style::Background>,
}

/// Props of the `<Text>` host tag.
#[props]
pub struct TextPropSchema {
    /// Binds this element's node to the ref; see [`crate::ui::NodeRef`].
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    /// The text's style; see [`TextStylePropSchema`].
    pub style: Option<TextStylePropSchema>,
}

#[props]
pub struct TextAreaProjectionSegmentPropSchema {
    pub char_range_start: Option<i64>,
    pub char_range_end: Option<i64>,
}

/// Tab handling for an editable TextArea. Defaults to navigation on a
/// single line and indentation on multiple lines. Read-only fields navigate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBehavior {
    /// Leave Tab and Shift+Tab for the viewport.
    Navigate,
    /// Insert four spaces or remove indentation with Shift+Tab.
    /// Escape followed by Tab or Shift+Tab leaves the editor.
    Indent,
}

#[props]
pub struct TextAreaPropSchema {
    pub on_adjust: Option<crate::ui::AdjustHandler>,
    /// Binds this element's node to the ref; see [`crate::ui::NodeRef`].
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub content: Option<String>,
    pub binding: Option<crate::ui::Binding<String>>,
    /// The text's style, and the `flex` that says how the box shares the
    /// space of a flex container. Anything else of the box, such as its size,
    /// background and padding, belongs to the element around it.
    pub style: Option<ElementStylePropSchema>,
    /// Runs before built-in editing commands, outside IME composition.
    pub on_key_down: Option<KeyDownHandlerProp>,
    /// Told where the text is after it scrolled, at most once a frame.
    pub on_scroll: Option<crate::ui::ScrollHandler>,
    pub on_focus: Option<TextAreaFocusHandlerProp>,
    /// Tells how parts of the text are shown: `TextAreaRenderString::range`
    /// gives the text a look, and `TextAreaRenderString::atom` shows a node
    /// built from host tags in place of it.
    pub on_render: Option<TextAreaRenderHandlerProp>,
    pub on_blur: Option<BlurHandlerProp>,
    pub on_change: Option<TextChangeHandlerProp>,
    pub placeholder: Option<String>,
    pub multiline: Option<bool>,
    pub tab_behavior: Option<TabBehavior>,
    pub auto_wrap: Option<bool>,
    pub read_only: Option<bool>,
    /// Most characters the content may hold: longer content is cut, and
    /// typing stops at the limit. `0` allows none. Default: no limit.
    pub max_length: Option<i64>,
}

#[props]
pub struct ImagePropSchema {
    pub source: ImageSource,
    /// Binds this element's node to the ref; see [`crate::ui::NodeRef`].
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub style: Option<ElementStylePropSchema>,
    pub fit: Option<ImageFit>,
    pub sampling: Option<ImageSampling>,
    /// Which of its colors the image shows. All, unless this says otherwise.
    pub colors: Option<ImageColors>,
    /// Shown until the image is ready. A component in here exists only while
    /// this shows, so its state starts anew each time.
    pub loading: Option<RsxNode>,
    /// Shown when the image cannot be loaded; otherwise like `loading`.
    pub error: Option<RsxNode>,
}

#[props]
pub struct SvgPropSchema {
    pub source: SvgSource,
    /// Binds this element's node to the ref; see [`crate::ui::NodeRef`].
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub style: Option<ElementStylePropSchema>,
    pub fit: Option<ImageFit>,
    pub sampling: Option<ImageSampling>,
    /// Shown until the image is ready. A component in here exists only while
    /// this shows, so its state starts anew each time.
    pub loading: Option<RsxNode>,
    /// Shown when the image cannot be loaded; otherwise like `loading`.
    pub error: Option<RsxNode>,
}

// Use the same prop encoding on every built-in host, including the
// required-source image and SVG tags. Only consume the shared fields.
macro_rules! with_engine_props {
    ($node:ident, $props:ident) => {{
        if let Some(node_ref) = $props.node_ref.take() {
            $node = $node.with_prop(
                crate::view::node_arena::NODE_REF_PROP,
                crate::ui::IntoPropValue::into_prop_value(node_ref),
            );
        }
        if let Some(semantics) = $props.semantics.take() {
            $node = $node.with_prop("semantics", semantics.into_prop_value());
        }
        if let Some(focusable) = $props.focusable {
            $node = $node.with_prop("focusable", focusable);
        }
        if let Some(index) = $props.tab_index {
            $node = $node.with_prop("tab_index", index);
        }
        for (name, ring) in [
            ("focus_ring", $props.focus_ring),
            ("focus_within_ring", $props.focus_within_ring),
        ] {
            if let Some(ring) = ring {
                $node = $node.with_prop(name, ring);
            }
        }
        for (name, flag) in [
            ("disabled", $props.disabled),
            ("inert", $props.inert),
            ("auto_focus", $props.auto_focus),
        ] {
            if flag == Some(true) {
                $node = $node.with_prop(name, true);
            }
        }
    }};
}

impl Element {
    #[cfg(test)]
    pub(crate) fn host_node(mut props: ElementPropSchema, children: Vec<RsxNode>) -> RsxNode {
        Self::host_node_in_place(&mut props, children)
    }

    /// Host tags are not components, so nothing keeps the props for a later
    /// render. Each prop is taken from where the props were built, and the
    /// style is lowered without being moved.
    pub(crate) fn host_node_in_place(
        props: &mut ElementPropSchema,
        children: Vec<RsxNode>,
    ) -> RsxNode {
        let mut node =
            RsxNode::tagged("Element", crate::ui::RsxTagDescriptor::for_tag::<Element>());
        if let Some(shortcuts) = props.shortcuts.take() {
            node = node.with_prop("shortcuts", Rc::new(shortcuts).into_prop_value());
        }
        if let Some(handler) = props.on_gesture.take() {
            node = node.with_prop("on_gesture", Rc::new(handler).into_prop_value());
        }
        if let Some(handler) = props.on_pointer_cancel.take() {
            node = node.with_prop("on_pointer_cancel", Rc::new(handler).into_prop_value());
        }
        if let Some(handler) = props.on_scroll.take() {
            node = node.with_prop("on_scroll", Rc::new(handler).into_prop_value());
        }
        if let Some(handler) = props.on_wheel.take() {
            node = node.with_prop("on_wheel", handler);
        }
        if let Some(handler) = props.on_contact.take() {
            node = node.with_prop("on_contact", Rc::new(handler).into_prop_value());
        }
        if let Some(window) = props.scroll_window.take() {
            node = node.with_prop("scroll_window", window.into_prop_value());
        }
        if let Some(layout) = props.custom_layout.take() {
            node = node.with_prop("custom_layout", layout.into_prop_value());
        }
        if let Some(data) = props.layout_data.take() {
            node = node.with_prop("layout_data", data.into_prop_value());
        }
        if let Some(adjust) = props.on_adjust.take() {
            node = node.with_prop("on_adjust", std::rc::Rc::new(adjust).into_prop_value());
        }
        with_engine_props!(node, props);
        if props.modal == Some(true) {
            node = node.with_prop("modal", true);
        }
        if props.active_descendant == Some(true) {
            node = node.with_prop("active_descendant", true);
        }
        if let Some(role) = props.roving.take() {
            node = node.with_prop("roving", role.into_prop_value());
        }
        if let Some(policy) = props.keyboard_activation.take() {
            node = node.with_prop("keyboard_activation", policy.into_prop_value());
        }
        if let Some(owner) = props.scope_owner.take() {
            node = node.with_prop("scope_owner", owner.into_prop_value());
        }
        if let Some(anchor) = props.anchor.take() {
            node = node.with_prop("anchor", anchor);
        }
        if let Some(debug_type) = props.debug_type.take() {
            node = node.with_prop(
                "debug_type",
                crate::ui::IntoPropValue::into_prop_value(debug_type),
            );
        }
        if let Some(style) = &mut props.style {
            node = node.with_prop("style", lowered_style_prop_value(style));
        }
        if let Some(handler) = props.on_pointer_down.take() {
            node = node.with_prop("on_pointer_down", handler);
        }
        if let Some(handler) = props.on_pointer_up.take() {
            node = node.with_prop("on_pointer_up", handler);
        }
        if let Some(handler) = props.on_pointer_move.take() {
            node = node.with_prop("on_pointer_move", handler);
        }
        if let Some(handler) = props.on_pointer_enter.take() {
            node = node.with_prop("on_pointer_enter", handler);
        }
        if let Some(handler) = props.on_pointer_leave.take() {
            node = node.with_prop("on_pointer_leave", handler);
        }
        if let Some(handler) = props.on_click.take() {
            node = node.with_prop("on_click", handler);
        }
        if let Some(handler) = props.on_context_menu.take() {
            node = node.with_prop("on_context_menu", handler);
        }
        if let Some(handler) = props.on_drag_start.take() {
            node = node.with_prop("on_drag_start", handler);
        }
        if let Some(handler) = props.on_drag_over.take() {
            node = node.with_prop("on_drag_over", handler);
        }
        if let Some(handler) = props.on_drag_leave.take() {
            node = node.with_prop("on_drag_leave", handler);
        }
        if let Some(handler) = props.on_drop.take() {
            node = node.with_prop("on_drop", handler);
        }
        if let Some(handler) = props.on_drag_end.take() {
            node = node.with_prop("on_drag_end", handler);
        }
        if let Some(handler) = props.on_copy.take() {
            node = node.with_prop("on_copy", handler);
        }
        if let Some(handler) = props.on_cut.take() {
            node = node.with_prop("on_cut", handler);
        }
        if let Some(handler) = props.on_paste.take() {
            node = node.with_prop("on_paste", handler);
        }
        if let Some(handler) = props.on_key_down.take() {
            node = node.with_prop("on_key_down", handler);
        }
        if let Some(handler) = props.on_key_up.take() {
            node = node.with_prop("on_key_up", handler);
        }
        if let Some(handler) = props.on_focus.take() {
            node = node.with_prop("on_focus", handler);
        }
        if let Some(handler) = props.on_blur.take() {
            node = node.with_prop("on_blur", handler);
        }
        node.with_children(children)
    }
}

impl Text {
    /// Host tags are not components, so nothing keeps the props for a later
    /// render. Each prop is taken from where the props were built, and the
    /// style is lowered without being moved.
    pub(crate) fn host_node_in_place(
        props: &mut TextPropSchema,
        children: Vec<RsxNode>,
    ) -> RsxNode {
        let mut node = RsxNode::tagged("Text", crate::ui::RsxTagDescriptor::for_tag::<Text>());
        with_engine_props!(node, props);
        if let Some(style) = &mut props.style {
            node = node.with_prop("style", lowered_style_prop_value(style));
        }
        node.with_children(children)
    }
}

impl TextAreaProjectionSegment {
    /// Host tags are not components, so nothing keeps the props for a
    /// later render.
    pub(crate) fn host_node_in_place(
        props: &mut TextAreaProjectionSegmentPropSchema,
        children: Vec<RsxNode>,
    ) -> RsxNode {
        let mut node = RsxNode::tagged(
            "TextAreaProjectionSegment",
            crate::ui::RsxTagDescriptor::for_tag::<TextAreaProjectionSegment>(),
        );
        if let Some(v) = props.char_range_start {
            node = node.with_prop("char_range_start", v);
        }
        if let Some(v) = props.char_range_end {
            node = node.with_prop("char_range_end", v);
        }
        node.with_children(children)
    }
}

impl TextArea {
    /// Host tags build their node from owned props; they are not
    /// components, so nothing keeps the props for a later render.
    pub(crate) fn host_node_in_place(
        props: &mut TextAreaPropSchema,
        children: Vec<RsxNode>,
    ) -> RsxNode {
        Self::host_node(std::mem::take(props), children)
    }

    pub(crate) fn host_node(mut props: TextAreaPropSchema, children: Vec<RsxNode>) -> RsxNode {
        props.binding = props.binding.map(|binding| binding.snapshot());
        let mut resolved_content = props
            .binding
            .as_ref()
            .map(crate::ui::Binding::get)
            .or(props.content.clone());
        if resolved_content.is_none() {
            let mut content = String::new();
            for child in &children {
                append_text_area_content_child(&mut content, child);
            }
            resolved_content = Some(content);
        }

        let mut node = RsxNode::tagged(
            "TextArea",
            crate::ui::RsxTagDescriptor::for_tag::<TextArea>(),
        );
        if let Some(adjust) = props.on_adjust {
            node = node.with_prop("on_adjust", std::rc::Rc::new(adjust).into_prop_value());
        }
        if let Some(handler) = props.on_scroll {
            node = node.with_prop("on_scroll", Rc::new(handler).into_prop_value());
        }
        with_engine_props!(node, props);
        if let Some(content) = resolved_content
            && !content.is_empty()
        {
            node = node.with_prop("content", content);
        }
        if let Some(binding) = props.binding {
            node = node.with_prop(
                "binding",
                crate::ui::IntoPropValue::into_prop_value(binding),
            );
        }
        if let Some(style) = props.style {
            node = node.with_prop("style", style);
        }
        if let Some(handler) = props.on_focus {
            node = node.with_prop("on_focus", handler);
        }
        if let Some(handler) = props.on_blur {
            node = node.with_prop("on_blur", handler);
        }
        if let Some(handler) = props.on_key_down {
            node = node.with_prop("on_key_down", handler);
        }
        if let Some(handler) = props.on_change {
            node = node.with_prop("on_change", handler);
        }
        if let Some(placeholder) = props.placeholder
            && !placeholder.is_empty()
        {
            node = node.with_prop("placeholder", placeholder);
        }
        if let Some(behavior) = props.tab_behavior {
            node = node.with_prop("tab_behavior", behavior == TabBehavior::Indent);
        }
        if let Some(multiline) = props.multiline {
            node = node.with_prop("multiline", multiline);
        }
        if let Some(auto_wrap) = props.auto_wrap {
            node = node.with_prop("auto_wrap", auto_wrap);
        }
        if let Some(read_only) = props.read_only {
            node = node.with_prop("read_only", read_only);
        }
        if let Some(max_length) = props.max_length {
            node = node.with_prop("max_length", max_length);
        }
        if let Some(handler) = props.on_render {
            node = node.with_prop("on_render", handler);
        }
        node
    }
}

fn append_text_area_content_child(out: &mut String, node: &RsxNode) {
    match node {
        RsxNode::Text(content) => out.push_str(&content.content),
        RsxNode::Fragment(fragment) => {
            for child in &fragment.children {
                append_text_area_content_child(out, child);
            }
        }
        RsxNode::Element(_) => {}
        RsxNode::Component(_) => {}
        RsxNode::Provider(_) => {}
        RsxNode::ErrorBoundary(_) => {}
    }
}

impl Image {
    /// Host tags build their node from owned props; they are not
    /// components, so nothing keeps the props for a later render.
    pub(crate) fn host_node(mut props: ImagePropSchema, _children: Vec<RsxNode>) -> RsxNode {
        let mut node = RsxNode::tagged("Image", crate::ui::RsxTagDescriptor::for_tag::<Image>())
            .with_prop(
                "source",
                crate::ui::IntoPropValue::into_prop_value(props.source),
            );
        with_engine_props!(node, props);
        if let Some(style) = props.style {
            node = node.with_prop("style", style);
        }
        if let Some(fit) = props.fit {
            node = node.with_prop("fit", crate::ui::IntoPropValue::into_prop_value(fit));
        }
        if let Some(sampling) = props.sampling {
            node = node.with_prop(
                "sampling",
                crate::ui::IntoPropValue::into_prop_value(sampling),
            );
        }
        if let Some(colors) = props.colors {
            node = node.with_prop("colors", crate::ui::IntoPropValue::into_prop_value(colors));
        }
        if let Some(loading) = props.loading {
            node = node.with_prop(
                "loading",
                crate::ui::IntoPropValue::into_prop_value(loading),
            );
        }
        if let Some(error) = props.error {
            node = node.with_prop("error", crate::ui::IntoPropValue::into_prop_value(error));
        }
        node
    }
}

impl Svg {
    /// Host tags build their node from owned props; they are not
    /// components, so nothing keeps the props for a later render.
    pub(crate) fn host_node(mut props: SvgPropSchema, _children: Vec<RsxNode>) -> RsxNode {
        let mut node = RsxNode::tagged("Svg", crate::ui::RsxTagDescriptor::for_tag::<Svg>())
            .with_prop(
                "source",
                crate::ui::IntoPropValue::into_prop_value(props.source),
            );
        with_engine_props!(node, props);
        if let Some(style) = props.style {
            node = node.with_prop("style", style);
        }
        if let Some(fit) = props.fit {
            node = node.with_prop("fit", crate::ui::IntoPropValue::into_prop_value(fit));
        }
        if let Some(sampling) = props.sampling {
            node = node.with_prop(
                "sampling",
                crate::ui::IntoPropValue::into_prop_value(sampling),
            );
        }
        if let Some(loading) = props.loading {
            node = node.with_prop(
                "loading",
                crate::ui::IntoPropValue::into_prop_value(loading),
            );
        }
        if let Some(error) = props.error {
            node = node.with_prop("error", crate::ui::IntoPropValue::into_prop_value(error));
        }
        node
    }
}

#[cfg(test)]
mod v2_poc_tests;

// ---------- v2 path: trivial RsxTag for all-Option schemas ----------
macro_rules! impl_rsx_tag_v2_trivial {
    ($tag:ty, $props:ty, $style_prop:ty, $accepts:expr) => {
        impl crate::ui::RsxTag for $tag {
            type Props = $props;
            type StrictProps = $props;
            const ACCEPTS_CHILDREN: bool = $accepts;
            const IS_HOST_TAG: bool = true;
            const HOST_BUILDER: Option<crate::ui::ErasedHostBuilder> =
                Some(crate::view::host_element::erased_host_builder::<$tag>);

            fn into_strict(props: Self::Props) -> Self::StrictProps {
                props
            }

            fn create_node(
                mut props: Self::StrictProps,
                children: Vec<RsxNode>,
                _key: Option<crate::ui::RsxKey>,
            ) -> RsxNode {
                <$tag>::host_node_in_place(&mut props, children)
            }

            fn create_node_in_place(
                props: &mut Self::Props,
                children: Vec<RsxNode>,
                _key: Option<crate::ui::RsxKey>,
            ) -> RsxNode {
                <$tag>::host_node_in_place(props, children)
            }
        }

        impl crate::ui::component::sealed::Sealed for $tag {}
        impl crate::ui::HostTag for $tag {}
        impl crate::ui::HostStyleTag for $tag {
            type StyleProp = $style_prop;
        }
    };
}

impl_rsx_tag_v2_trivial!(Element, ElementPropSchema, ElementStylePropSchema, true);
impl_rsx_tag_v2_trivial!(Text, TextPropSchema, TextStylePropSchema, true);
impl_rsx_tag_v2_trivial!(TextArea, TextAreaPropSchema, ElementStylePropSchema, true);
impl_rsx_tag_v2_trivial!(
    TextAreaProjectionSegment,
    TextAreaProjectionSegmentPropSchema,
    NoStylePropSchema,
    true
);

// ---------- HostBuilder impls for built-in host tags ----------
//
// Host-builder dispatch is now the conversion path for built-in
// descriptors. The descriptor bodies still delegate to
// `view::renderer_adapter`; moving those bodies into the relevant
// `base_component/*` modules remains pending cleanup.

macro_rules! impl_host_builder_via_adapter {
    ($tag:ty, $delegate:path) => {
        impl crate::view::host_element::HostBuilder for $tag {
            fn build_descriptor(
                node: &crate::ui::RsxElementNode,
                path: &[u64],
                ctx: &crate::view::host_element::BuildCtx,
            ) -> Result<crate::view::renderer_adapter::ElementDescriptor, String> {
                $delegate(node, path, ctx.global_path.clone(), &ctx.inherited)
            }
        }
    };
}

impl crate::view::host_element::HostBuilder for Element {
    fn build_descriptor(
        node: &crate::ui::RsxElementNode,
        path: &[u64],
        ctx: &crate::view::host_element::BuildCtx,
    ) -> Result<crate::view::renderer_adapter::ElementDescriptor, String> {
        crate::view::renderer_adapter::convert_container_element_desc(
            node,
            path,
            ctx.global_path.clone(),
            &ctx.inherited,
        )
    }
}

impl crate::view::host_element::HostBuilder for Text {
    fn build_descriptor(
        node: &crate::ui::RsxElementNode,
        path: &[u64],
        ctx: &crate::view::host_element::BuildCtx,
    ) -> Result<crate::view::renderer_adapter::ElementDescriptor, String> {
        crate::view::renderer_adapter::convert_text_element(
            node,
            path,
            ctx.global_path.clone(),
            &ctx.inherited,
        )
        .map(crate::view::renderer_adapter::ElementDescriptor::leaf)
    }
}

impl_host_builder_via_adapter!(
    TextArea,
    crate::view::renderer_adapter::convert_text_area_element_desc
);
impl_host_builder_via_adapter!(
    TextAreaProjectionSegment,
    crate::view::renderer_adapter::convert_text_area_projection_segment_element_desc
);
impl_host_builder_via_adapter!(
    Image,
    crate::view::renderer_adapter::convert_image_element_desc
);
impl_host_builder_via_adapter!(Svg, crate::view::renderer_adapter::convert_svg_element_desc);

// ---------- v2 path: Init struct pattern for tags with required props ----------
#[doc(hidden)]
pub struct __ImagePropsInit {
    pub source: Option<ImageSource>,
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub style: Option<ElementStylePropSchema>,
    pub fit: Option<ImageFit>,
    pub sampling: Option<ImageSampling>,
    pub colors: Option<ImageColors>,
    pub loading: Option<RsxNode>,
    pub error: Option<RsxNode>,
}

impl Default for __ImagePropsInit {
    fn default() -> Self {
        Self {
            source: None,
            node_ref: None,
            semantics: None,
            focusable: None,
            tab_index: None,
            disabled: None,
            inert: None,
            auto_focus: None,
            focus_ring: None,
            focus_within_ring: None,
            style: None,
            fit: None,
            sampling: None,
            colors: None,
            loading: None,
            error: None,
        }
    }
}

impl From<__ImagePropsInit> for ImagePropSchema {
    fn from(i: __ImagePropsInit) -> Self {
        Self {
            source: i.source.expect("missing required prop `source` on <Image>"),
            node_ref: i.node_ref,
            semantics: i.semantics,
            focusable: i.focusable,
            tab_index: i.tab_index,
            disabled: i.disabled,
            inert: i.inert,
            auto_focus: i.auto_focus,
            focus_ring: i.focus_ring,
            focus_within_ring: i.focus_within_ring,
            style: i.style,
            fit: i.fit,
            sampling: i.sampling,
            colors: i.colors,
            loading: i.loading,
            error: i.error,
        }
    }
}

impl crate::ui::RsxTag for Image {
    type Props = __ImagePropsInit;
    type StrictProps = ImagePropSchema;
    const ACCEPTS_CHILDREN: bool = false;
    const IS_HOST_TAG: bool = true;
    const HOST_BUILDER: Option<crate::ui::ErasedHostBuilder> =
        Some(crate::view::host_element::erased_host_builder::<Image>);

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<crate::ui::RsxKey>,
    ) -> RsxNode {
        <Image>::host_node(props, children)
    }
}

impl crate::ui::component::sealed::Sealed for Image {}
impl crate::ui::HostTag for Image {}
impl crate::ui::HostStyleTag for Image {
    type StyleProp = ElementStylePropSchema;
}

#[doc(hidden)]
pub struct __SvgPropsInit {
    pub source: Option<SvgSource>,
    pub node_ref: Option<crate::ui::NodeRef>,
    pub semantics: Option<crate::ui::Semantics>,
    pub focusable: Option<bool>,
    pub tab_index: Option<i32>,
    pub disabled: Option<bool>,
    pub inert: Option<bool>,
    pub auto_focus: Option<bool>,
    /// Focus indicator. Defaults to a two-pixel blue outline.
    pub focus_ring: Option<crate::ui::FocusRing>,
    /// Optional indicator for focus anywhere in this subtree.
    pub focus_within_ring: Option<crate::ui::FocusRing>,
    pub style: Option<ElementStylePropSchema>,
    pub fit: Option<ImageFit>,
    pub sampling: Option<ImageSampling>,
    pub loading: Option<RsxNode>,
    pub error: Option<RsxNode>,
}

impl Default for __SvgPropsInit {
    fn default() -> Self {
        Self {
            source: None,
            node_ref: None,
            semantics: None,
            focusable: None,
            tab_index: None,
            disabled: None,
            inert: None,
            auto_focus: None,
            focus_ring: None,
            focus_within_ring: None,
            style: None,
            fit: None,
            sampling: None,
            loading: None,
            error: None,
        }
    }
}

impl From<__SvgPropsInit> for SvgPropSchema {
    fn from(i: __SvgPropsInit) -> Self {
        Self {
            source: i.source.expect("missing required prop `source` on <Svg>"),
            node_ref: i.node_ref,
            semantics: i.semantics,
            focusable: i.focusable,
            tab_index: i.tab_index,
            disabled: i.disabled,
            inert: i.inert,
            auto_focus: i.auto_focus,
            focus_ring: i.focus_ring,
            focus_within_ring: i.focus_within_ring,
            style: i.style,
            fit: i.fit,
            sampling: i.sampling,
            loading: i.loading,
            error: i.error,
        }
    }
}

impl crate::ui::RsxTag for Svg {
    type Props = __SvgPropsInit;
    type StrictProps = SvgPropSchema;
    const ACCEPTS_CHILDREN: bool = false;
    const IS_HOST_TAG: bool = true;
    const HOST_BUILDER: Option<crate::ui::ErasedHostBuilder> =
        Some(crate::view::host_element::erased_host_builder::<Svg>);

    fn into_strict(props: Self::Props) -> Self::StrictProps {
        props.into()
    }

    fn create_node(
        props: Self::StrictProps,
        children: Vec<RsxNode>,
        _key: Option<crate::ui::RsxKey>,
    ) -> RsxNode {
        <Svg>::host_node(props, children)
    }
}

impl crate::ui::component::sealed::Sealed for Svg {}
impl crate::ui::HostTag for Svg {}
impl crate::ui::HostStyleTag for Svg {
    type StyleProp = ElementStylePropSchema;
}

fn into_shared_prop_value<T: 'static>(value: T) -> crate::ui::PropValue {
    crate::ui::PropValue::Shared(SharedPropValue::new(Rc::new(value)))
}

/// The prop value of a host `style` schema, whose fields are moved out.
fn lowered_style_prop_value<T: StylePropTrait + 'static>(schema: &mut T) -> crate::ui::PropValue {
    crate::ui::PropValue::Style(crate::ui::HostStyleProp {
        schema: std::any::TypeId::of::<T>(),
        lowered: Rc::new(schema.take_style()),
    })
}

/// The lowered style of a host `style` prop built from schema `T`.
pub(crate) fn lowered_host_style<T: StylePropTrait + 'static>(
    value: &crate::ui::PropValue,
) -> Option<&Rc<Style>> {
    match value {
        crate::ui::PropValue::Style(prop) if prop.schema == std::any::TypeId::of::<T>() => {
            Some(&prop.lowered)
        }
        _ => None,
    }
}

/// Decodes a host `style` prop to the style its host applies.
impl FromPropValue for Style {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Style(prop) => Ok(Rc::unwrap_or_clone(prop.lowered)),
            _ => Err("expected host style value".to_string()),
        }
    }
}

fn from_shared_prop_value<T: Clone + 'static>(
    value: crate::ui::PropValue,
    expected: &str,
) -> Result<T, String> {
    match value {
        crate::ui::PropValue::Shared(shared) => shared
            .into_inner()
            .downcast::<T>()
            .map(|rc| Rc::try_unwrap(rc).unwrap_or_else(|rc| (*rc).clone()))
            .map_err(|_| format!("expected {expected} value")),
        _ => Err(format!("expected {expected} value")),
    }
}

macro_rules! impl_shared_style_prop_value {
    ($ty:ty, $label:literal) => {
        impl IntoPropValue for $ty {
            fn into_prop_value(self) -> crate::ui::PropValue {
                into_shared_prop_value(self)
            }
        }

        impl From<$ty> for crate::ui::PropValue {
            fn from(value: $ty) -> Self {
                into_shared_prop_value(value)
            }
        }

        impl FromPropValue for $ty {
            fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
                from_shared_prop_value(value, $label)
            }
        }
    };
}

/// A host `style` schema: its prop value is the lowered style.
macro_rules! impl_lowered_style_prop_value {
    ($ty:ty) => {
        impl IntoPropValue for $ty {
            fn into_prop_value(mut self) -> crate::ui::PropValue {
                lowered_style_prop_value(&mut self)
            }
        }

        impl From<$ty> for crate::ui::PropValue {
            fn from(value: $ty) -> Self {
                value.into_prop_value()
            }
        }
    };
}

impl FromPropValue for crate::ui::RovingFocus {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        from_shared_prop_value(value, "RovingFocus")
    }
}

impl FromPropValue for crate::ui::KeyboardActivation {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        from_shared_prop_value(value, "KeyboardActivation")
    }
}

impl FromPropValue for crate::ui::FocusRing {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        from_shared_prop_value(value, "FocusRing")
    }
}

impl_lowered_style_prop_value!(ElementStylePropSchema);
impl_shared_style_prop_value!(HoverElementStylePropSchema, "HoverElementStylePropSchema");
impl_lowered_style_prop_value!(TextStylePropSchema);
impl_shared_style_prop_value!(SelectionStylePropSchema, "SelectionStylePropSchema");

fn insert_color(
    style: &mut Style,
    property: crate::style::PropertyId,
    color: Option<crate::style::StyleColor>,
) {
    if let Some(color) = color {
        style.insert(property, crate::style::ParsedValue::Color(color));
    }
}

fn insert_gradient(
    style: &mut Style,
    property: crate::style::PropertyId,
    gradient: Option<crate::style::Gradient>,
) {
    if let Some(gradient) = gradient {
        style.insert(
            property,
            crate::style::ParsedValue::Gradient(Box::new(gradient)),
        );
    }
}

fn insert_length(style: &mut Style, property: crate::style::PropertyId, length: Option<Length>) {
    if let Some(length) = length {
        crate::style::insert_style_length(style, property, length);
    }
}

fn insert_background(style: &mut Style, background: Option<crate::style::Background>) {
    match background {
        Some(crate::style::Background::Color(color)) => {
            insert_color(
                style,
                crate::style::PropertyId::BackgroundColor,
                Some(color),
            );
        }
        Some(crate::style::Background::Gradient(gradient)) => {
            insert_gradient(
                style,
                crate::style::PropertyId::BackgroundImage,
                Some(gradient),
            );
        }
        None => {}
    }
}

fn insert_ignore_pointer(style: &mut Style, ignore_pointer: Option<bool>) {
    if let Some(ignore_pointer) = ignore_pointer {
        style.insert(
            crate::style::PropertyId::IgnorePointer,
            crate::style::ParsedValue::IgnorePointer(ignore_pointer),
        );
    }
}

fn selection_style(selection: &SelectionStylePropSchema) -> SelectionStyle {
    let mut output = SelectionStyle::new();
    // Selection highlight only supports solid colors; gradients are ignored.
    if let Some(crate::style::Background::Color(color)) = &selection.background {
        output.set_background(color.clone());
    }
    output
}

/// Moves the style fields every schema has from `$schema` to `$style`.
macro_rules! take_shared_fields {
    ($style:ident, $schema:ident) => {{
        insert_color(
            &mut $style,
            crate::style::PropertyId::Color,
            $schema.color.take(),
        );
        if let Some(font) = $schema.font.take() {
            $style.insert(
                crate::style::PropertyId::FontFamily,
                crate::style::ParsedValue::FontFamily(font),
            );
        }
        if let Some(font_size) = $schema.font_size {
            crate::style::insert_style_font_size(
                &mut $style,
                crate::style::PropertyId::FontSize,
                font_size,
            );
        }
        if let Some(font_weight) = $schema.font_weight {
            crate::style::insert_style_font_weight(
                &mut $style,
                crate::style::PropertyId::FontWeight,
                font_weight,
            );
        }
        if let Some(font_variant) = $schema.font_variant {
            $style.set_font_variant(font_variant);
        }
        if let Some(text_wrap) = $schema.text_wrap {
            crate::style::insert_style_text_wrap(
                &mut $style,
                crate::style::PropertyId::TextWrap,
                text_wrap,
            );
        }
        if let Some(cursor) = $schema.cursor {
            $style.insert(
                crate::style::PropertyId::Cursor,
                crate::style::ParsedValue::Cursor(cursor),
            );
        }
        if let Some(opacity) = $schema.opacity {
            $style.insert(
                crate::style::PropertyId::Opacity,
                crate::style::ParsedValue::Opacity(opacity),
            );
        }
        if let Some(transition) = $schema.transition.take() {
            $style.insert(
                crate::style::PropertyId::Transition,
                crate::style::ParsedValue::Transition(transition),
            );
        }
        if let Some(line_height) = $schema.line_height {
            $style.set_line_height(line_height as f32);
        }
        if let Some(transform) = $schema.transform.take() {
            $style.set_transform(transform);
        }
        if let Some(transform_origin) = $schema.transform_origin {
            $style.set_transform_origin(transform_origin);
        }
        if let Some(backface_visibility) = $schema.backface_visibility {
            $style.insert(
                crate::style::PropertyId::BackfaceVisibility,
                crate::style::ParsedValue::BackfaceVisibility(backface_visibility),
            );
        }
    }};
}

/// How many of the given options are set.
macro_rules! count_set {
    ($schema:ident: $($field:ident)*) => {
        0 $(+ usize::from($schema.$field.is_some()))*
    };
}

/// Lowering of the fields a style and its hover style both have.
macro_rules! impl_take_element_fields {
    ($ty:ty) => {
        impl $ty {
            /// The style the fields set, moved out of them.
            fn take_fields(&mut self) -> Style {
                // One for each edge or corner, and a border has widths and
                // colors.
                let edges = count_set!(self: padding border_radius border border);
                let single = count_set!(self:
                    width height color font font_size font_weight font_variant text_wrap cursor opacity
                    transition position min_width max_width min_height max_height layout flex gap
                    scroll_direction overflow scrollbar_theme background background_color background_image border_image
                    line_height vertical_align box_shadow backdrop transform transform_origin
                    backface_visibility animator);
                let mut style = Style::new();
                style.reserve(single + 4 * edges);

                if let Some(position) = self.position.take() {
                    style.insert(
                        crate::style::PropertyId::Position,
                        crate::style::ParsedValue::position(position),
                    );
                }
                insert_length(&mut style, crate::style::PropertyId::Width, self.width);
                insert_length(&mut style, crate::style::PropertyId::Height, self.height);
                insert_length(&mut style, crate::style::PropertyId::MinWidth, self.min_width);
                insert_length(&mut style, crate::style::PropertyId::MaxWidth, self.max_width);
                insert_length(&mut style, crate::style::PropertyId::MinHeight, self.min_height);
                insert_length(&mut style, crate::style::PropertyId::MaxHeight, self.max_height);
                if let Some(layout) = self.layout {
                    style.insert(
                        crate::style::PropertyId::Layout,
                        crate::style::ParsedValue::Layout(layout),
                    );
                }
                if let Some(flex) = self.flex {
                    crate::style::insert_style_flex(
                        &mut style,
                        crate::style::PropertyId::Flex,
                        flex,
                    );
                }
                insert_length(&mut style, crate::style::PropertyId::Gap, self.gap.map(Into::into));
                if let Some(scroll_direction) = self.scroll_direction {
                    style.insert(
                        crate::style::PropertyId::ScrollDirection,
                        crate::style::ParsedValue::ScrollDirection(scroll_direction),
                    );
                }
                if let Some(overflow) = self.overflow {
                    style.insert(
                        crate::style::PropertyId::Overflow,
                        crate::style::ParsedValue::Overflow(overflow),
                    );
                }
                if let Some(scrollbar_theme) = self.scrollbar_theme {
                    style.insert(
                        crate::style::PropertyId::ScrollbarTheme,
                        crate::style::ParsedValue::ScrollbarTheme(scrollbar_theme),
                    );
                }
                take_shared_fields!(style, self);
                insert_background(&mut style, self.background.take());
                insert_color(
                    &mut style,
                    crate::style::PropertyId::BackgroundColor,
                    self.background_color.take(),
                );
                insert_gradient(
                    &mut style,
                    crate::style::PropertyId::BackgroundImage,
                    self.background_image.take(),
                );
                insert_gradient(
                    &mut style,
                    crate::style::PropertyId::BorderImage,
                    self.border_image.take(),
                );
                if let Some(border) = self.border.take() {
                    style.set_border(border);
                }
                if let Some(vertical_align) = self.vertical_align {
                    style.set_vertical_align(vertical_align);
                }
                if let Some(border_radius) = self.border_radius {
                    style.set_border_radius(border_radius);
                }
                if let Some(box_shadow) = self.box_shadow.take() {
                    style.insert(
                        crate::style::PropertyId::BoxShadow,
                        crate::style::ParsedValue::BoxShadow(box_shadow),
                    );
                }
                if let Some(backdrop) = self.backdrop.take() {
                    style.insert(
                        crate::style::PropertyId::Backdrop,
                        crate::style::ParsedValue::Backdrop(backdrop),
                    );
                }
                if let Some(padding) = self.padding {
                    style.set_padding(padding);
                }
                if let Some(animator) = self.animator.take() {
                    style.insert(
                        crate::style::PropertyId::Animator,
                        crate::style::ParsedValue::Animator(Box::new(animator)),
                    );
                }
                if let Some(selection) = &self.selection {
                    style.set_selection(selection_style(selection));
                }
                style
            }
        }
    };
}

impl_take_element_fields!(ElementStylePropSchema);
impl_take_element_fields!(HoverElementStylePropSchema);

impl IntoAnimationStyle for ElementStylePropSchema {
    fn into_animation_style(mut self) -> Style {
        self.take_style()
    }
}

impl HoverElementStylePropSchema {
    pub fn to_style(&self) -> Style {
        self.clone().take_fields()
    }
}

impl ElementStylePropSchema {
    pub fn to_style(&self) -> Style {
        self.clone().take_style()
    }
}

impl StylePropTrait for ElementStylePropSchema {
    type Accepted = AllStyleSet;

    fn take_style(&mut self) -> Style {
        let mut style = self.take_fields();
        insert_ignore_pointer(&mut style, self.ignore_pointer);
        if let Some(hover) = &mut self.hover {
            style.set_hover(hover.take_fields());
        }
        style
    }
}

impl TextStylePropSchema {
    pub fn to_style(&self) -> Style {
        self.clone().take_style()
    }
}

impl StylePropTrait for TextStylePropSchema {
    type Accepted = TextStyleSet;

    fn take_style(&mut self) -> Style {
        let mut style = Style::new();
        style.reserve(count_set!(self:
            color font font_size font_weight font_variant text_wrap cursor opacity transition transform
            transform_origin backface_visibility ignore_pointer line_height text_align));
        take_shared_fields!(style, self);
        insert_ignore_pointer(&mut style, self.ignore_pointer);
        if let Some(text_align) = self.text_align {
            style.set_text_align(text_align);
        }
        style
    }
}

#[cfg(test)]
mod style_lowering_tests;

#[cfg(test)]
mod style_prop_identity_tests;

impl crate::ui::IntoPropValue for ImageFit {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Shared(crate::ui::SharedPropValue::new(Rc::new(self)))
    }
}

impl crate::ui::IntoPropValue for ImageSampling {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Shared(crate::ui::SharedPropValue::new(Rc::new(self)))
    }
}

impl crate::ui::FromPropValue for ImageSampling {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Shared(shared) => shared
                .value()
                .downcast::<ImageSampling>()
                .map(|value| *value)
                .map_err(|_| "expected ImageSampling value".to_string()),
            _ => Err("expected ImageSampling value".to_string()),
        }
    }
}

impl crate::ui::IntoPropValue for ImageColors {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Shared(crate::ui::SharedPropValue::new(Rc::new(self)))
    }
}

impl crate::ui::FromPropValue for ImageColors {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Shared(shared) => shared
                .value()
                .downcast::<ImageColors>()
                .map(|value| *value)
                .map_err(|_| "expected ImageColors value".to_string()),
            _ => Err("expected ImageColors value".to_string()),
        }
    }
}

impl crate::ui::FromPropValue for ImageFit {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Shared(shared) => shared
                .value()
                .downcast::<ImageFit>()
                .map(|value| *value)
                .map_err(|_| "expected ImageFit value".to_string()),
            _ => Err("expected ImageFit value".to_string()),
        }
    }
}

impl crate::ui::IntoPropValue for ImageSource {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Shared(crate::ui::SharedPropValue::new(Rc::new(self)))
    }
}

impl crate::ui::IntoPropValue for SvgSource {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Shared(crate::ui::SharedPropValue::new(Rc::new(self)))
    }
}

impl From<SvgSource> for crate::ui::PropValue {
    fn from(value: SvgSource) -> Self {
        crate::ui::IntoPropValue::into_prop_value(value)
    }
}

impl crate::ui::FromPropValue for ImageSource {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Shared(shared) => shared
                .value()
                .downcast::<ImageSource>()
                .map(|value| (*value).clone())
                .map_err(|_| "expected ImageSource value".to_string()),
            _ => Err("expected ImageSource value".to_string()),
        }
    }
}

impl crate::ui::FromPropValue for SvgSource {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Shared(shared) => shared
                .value()
                .downcast::<SvgSource>()
                .map(|value| (*value).clone())
                .map_err(|_| "expected SvgSource value".to_string()),
            _ => Err("expected SvgSource value".to_string()),
        }
    }
}

impl crate::ui::IntoPropValue for RsxNode {
    fn into_prop_value(self) -> crate::ui::PropValue {
        crate::ui::PropValue::Node(self)
    }
}

impl crate::ui::FromPropValue for RsxNode {
    fn from_prop_value(value: crate::ui::PropValue) -> Result<Self, String> {
        match value {
            crate::ui::PropValue::Node(node) => Ok(node),
            _ => Err("expected RsxNode value".to_string()),
        }
    }
}
