#![allow(missing_docs)]

//! Computed style data used by layout, rendering, and interaction passes.

use crate::rare::{Rare, initial_value};
use crate::style::color::Color;
use crate::style::gradient::Gradient;
use crate::style::parsed_style::{
    Align, Animator, BackfaceVisibility, BoxShadow, CrossSize, Cursor, FontSize, FontVariant,
    Layout, Length, ParsedValue, Position, PropertyId, ScrollDirection, ScrollbarTheme, Style,
    TextAlign, TextWrap, Transform, TransformOrigin, Transitions, VerticalAlign,
};
use crate::style::style_props::apply_inherited_properties;
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

/// A resolved size value used by computed style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeValue {
    Auto,
    Length(Length),
}

/// A generic top-right-bottom-left edge container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeInsets<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

/// A generic per-corner radii container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerRadii<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_right: T,
    pub bottom_left: T,
}

/// Every computed value of a node: the ones that often change on their own,
/// and the rest, reached through `Deref`.
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    pub position: Arc<Position>,
    pub transform: Transform,
    pub transform_origin: TransformOrigin,
    pub opacity: f32,
    pub rest: SharedStyle,
}

pub(crate) const DEFAULT_LINE_HEIGHT: f32 = 1.2;

/// The computed values that most elements have in common with others, which
/// [`ElementStyle`] therefore shares.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedStyle {
    pub layout: Layout,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: SizeValue,
    pub width: SizeValue,
    pub height: SizeValue,
    pub min_width: SizeValue,
    pub min_height: SizeValue,
    pub max_width: SizeValue,
    pub max_height: SizeValue,
    pub margin: EdgeInsets<Length>,
    pub padding: EdgeInsets<Length>,
    pub gap: Length,
    pub scroll_direction: ScrollDirection,
    pub scrollbar_theme: ScrollbarTheme,
    pub cursor: Cursor,
    pub color: Color,
    /// The text selection highlight, inherited like `color`. `None` when no
    /// ancestor sets one, so a text host keeps its own default.
    pub selection_background_color: Option<Color>,
    pub background_color: Color,
    pub background_image: Option<Gradient>,
    pub border_image: Option<Gradient>,
    pub font_families: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_variant: FontVariant,
    pub line_height: f32,
    pub text_wrap: TextWrap,
    /// Cross-axis alignment within the inline line box. Initial
    /// `Baseline`; inherited (see `docs/design/inline-baseline.md` D5).
    /// Non-inline containers don't read this — they only pass it down
    /// the cascade.
    pub vertical_align: VerticalAlign,
    /// Line alignment inside a `Text` box. Not inherited.
    pub text_align: TextAlign,
    pub border_radius: f32,
    pub border_radii: CornerRadii<Length>,
    pub border_width: f32,
    pub border_color: Color,
    pub border_widths: EdgeInsets<Length>,
    pub border_colors: EdgeInsets<Color>,
    pub box_shadow: Vec<BoxShadow>,
    pub backface_visibility: BackfaceVisibility,
    pub transition: Transitions,
    pub animator: Option<Animator>,
}

impl Deref for ComputedStyle {
    type Target = SharedStyle;

    fn deref(&self) -> &SharedStyle {
        &self.rest
    }
}

impl DerefMut for ComputedStyle {
    fn deref_mut(&mut self) -> &mut SharedStyle {
        &mut self.rest
    }
}

/// How many recently used [`SharedStyle`]s a new one is compared with.
const RECENT_STYLES: usize = 32;

thread_local! {
    static STATIC_POSITION: Arc<Position> = Arc::new(Position::static_());
    static INITIAL_STYLE: Rc<SharedStyle> = Rc::new(SharedStyle::default());
    /// The most recently used comes first.
    static RECENT: RefCell<Vec<(u64, Rc<SharedStyle>)>> = const { RefCell::new(Vec::new()) };
}

impl SharedStyle {
    /// The recently used style equal to `self`, or `self` as a new one.
    fn share(self) -> Rc<Self> {
        let fingerprint = self.fingerprint();
        self.recent(fingerprint)
            .unwrap_or_else(|| self.remember(fingerprint))
    }

    /// The recently used style equal to `self`.
    fn recent(&self, fingerprint: u64) -> Option<Rc<Self>> {
        RECENT.with_borrow_mut(|recent| {
            let index = recent
                .iter()
                .position(|(other, style)| *other == fingerprint && **style == *self)?;
            recent[..=index].rotate_right(1);
            Some(Rc::clone(&recent[0].1))
        })
    }

    fn remember(self, fingerprint: u64) -> Rc<Self> {
        RECENT.with_borrow_mut(|recent| {
            let style = Rc::new(self);
            recent.truncate(RECENT_STYLES - 1);
            recent.insert(0, (fingerprint, Rc::clone(&style)));
            style
        })
    }

    /// A number that equal styles have in common and different ones rarely
    /// do, from the values that tell styles apart most often.
    fn fingerprint(&self) -> u64 {
        // `+ 0.0` turns -0.0, which equals 0.0, into it.
        let size = |value: SizeValue| match value {
            SizeValue::Length(Length::Px(px)) => (px + 0.0).to_bits(),
            _ => 1,
        };
        let length = |value: Length| size(SizeValue::Length(value));
        let color = |value: Color| u32::from_le_bytes(value.to_rgba_u8());
        [
            color(self.background_color),
            color(self.color),
            color(self.border_color),
            size(self.width),
            size(self.height),
            length(self.padding.left),
            length(self.padding.top),
            length(self.gap),
            (self.flex_grow + 0.0).to_bits(),
            (self.border_radius + 0.0).to_bits(),
        ]
        .into_iter()
        .fold(0, |hash: u64, bits| {
            (hash.rotate_left(5) ^ u64::from(bits)).wrapping_mul(0x517c_c1b7_2722_0a95)
        })
    }
}

/// The [`ComputedStyle`] an element keeps. Elements with equal values share
/// all but the ones that placement changes on its own.
#[derive(Debug, Clone)]
pub(crate) struct ElementStyle {
    pub(crate) position: Arc<Position>,
    pub(crate) transform: Rare<TransformStyle>,
    pub(crate) opacity: f32,
    shared: Rc<SharedStyle>,
}

/// How an element is transformed. Few are, so its owners keep it in a
/// [`Rare`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TransformStyle {
    pub(crate) list: Transform,
    pub(crate) origin: TransformOrigin,
}

initial_value!(
    TransformStyle,
    TransformStyle {
        list: Transform::from_vec(Vec::new()),
        origin: TransformOrigin::center(),
    }
);

impl Default for ElementStyle {
    fn default() -> Self {
        Self {
            position: STATIC_POSITION.with(Arc::clone),
            transform: Rare::default(),
            opacity: 1.0,
            shared: INITIAL_STYLE.with(Rc::clone),
        }
    }
}

impl Deref for ElementStyle {
    type Target = SharedStyle;

    fn deref(&self) -> &SharedStyle {
        &self.shared
    }
}

impl PartialEq for ElementStyle {
    fn eq(&self, other: &Self) -> bool {
        self.placement_eq(other) && (self.shares_with(other) || self.shared == other.shared)
    }
}

impl ElementStyle {
    /// `computed` for an element that had `previous`.
    pub(crate) fn new(computed: ComputedStyle, previous: &Self) -> Self {
        let ComputedStyle {
            position,
            transform,
            transform_origin,
            opacity,
            rest,
        } = computed;
        let shared = if *previous.shared == rest {
            Rc::clone(&previous.shared)
        } else {
            rest.share()
        };
        let transform = TransformStyle {
            list: transform,
            origin: transform_origin,
        };
        Self {
            position,
            transform: transform.into(),
            opacity,
            shared,
        }
    }

    pub(crate) fn shares_with(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.shared, &other.shared)
    }

    pub(crate) fn placement_eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.transform == other.transform
            && self.opacity == other.opacity
    }

    /// Returns `true` when all layout-affecting (measure-pass) values match.
    pub(crate) fn layout_eq(&self, other: &Self) -> bool {
        self.position.mode() == other.position.mode()
            && (self.shares_with(other) || self.shared.layout_eq(&other.shared))
    }
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self {
            position: STATIC_POSITION.with(Arc::clone),
            transform: Transform::default(),
            transform_origin: TransformOrigin::center(),
            opacity: 1.0,
            rest: SharedStyle::default(),
        }
    }
}

impl Default for SharedStyle {
    fn default() -> Self {
        Self {
            layout: Layout::Inline,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: SizeValue::Auto,
            width: SizeValue::Auto,
            height: SizeValue::Auto,
            min_width: SizeValue::Length(Length::Px(0.0)),
            min_height: SizeValue::Length(Length::Px(0.0)),
            max_width: SizeValue::Auto,
            max_height: SizeValue::Auto,
            margin: EdgeInsets {
                top: Length::Px(0.0),
                right: Length::Px(0.0),
                bottom: Length::Px(0.0),
                left: Length::Px(0.0),
            },
            padding: EdgeInsets {
                top: Length::Px(0.0),
                right: Length::Px(0.0),
                bottom: Length::Px(0.0),
                left: Length::Px(0.0),
            },
            gap: Length::Px(0.0),
            scroll_direction: ScrollDirection::None,
            scrollbar_theme: ScrollbarTheme::Auto,
            cursor: Cursor::Default,
            color: Color::rgb(0, 0, 0),
            selection_background_color: None,
            background_color: Color::rgba(0, 0, 0, 0),
            background_image: None,
            border_image: None,
            font_families: Vec::new(),
            font_size: 16.0,
            font_weight: 400,
            font_variant: FontVariant::NORMAL,
            line_height: DEFAULT_LINE_HEIGHT,
            text_wrap: TextWrap::Wrap,
            vertical_align: VerticalAlign::Baseline,
            text_align: TextAlign::Left,
            border_radius: 0.0,
            border_radii: CornerRadii {
                top_left: Length::Px(0.0),
                top_right: Length::Px(0.0),
                bottom_right: Length::Px(0.0),
                bottom_left: Length::Px(0.0),
            },
            border_width: 0.0,
            border_color: Color::rgb(0, 0, 0),
            border_widths: EdgeInsets {
                top: Length::Px(0.0),
                right: Length::Px(0.0),
                bottom: Length::Px(0.0),
                left: Length::Px(0.0),
            },
            border_colors: EdgeInsets {
                top: Color::rgb(0, 0, 0),
                right: Color::rgb(0, 0, 0),
                bottom: Color::rgb(0, 0, 0),
                left: Color::rgb(0, 0, 0),
            },
            box_shadow: Vec::new(),
            backface_visibility: BackfaceVisibility::Visible,
            transition: Transitions::default(),
            animator: None,
        }
    }
}

impl SharedStyle {
    /// Returns `true` when all layout-affecting (measure-pass) fields match.
    ///
    /// Position insets (left/top/right/bottom), colors, opacity, transform,
    /// border-radius, cursor, box-shadow, transition, and animator are excluded
    /// because they only affect the place or paint passes.
    pub fn layout_eq(&self, other: &Self) -> bool {
        self.layout == other.layout
            && self.flex_grow == other.flex_grow
            && self.flex_shrink == other.flex_shrink
            && self.flex_basis == other.flex_basis
            && self.width == other.width
            && self.height == other.height
            && self.min_width == other.min_width
            && self.min_height == other.min_height
            && self.max_width == other.max_width
            && self.max_height == other.max_height
            && self.margin == other.margin
            && self.padding == other.padding
            && self.gap == other.gap
            && self.scroll_direction == other.scroll_direction
            && self.font_families == other.font_families
            && self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.font_variant == other.font_variant
            && self.line_height == other.line_height
            && self.text_wrap == other.text_wrap
            && self.vertical_align == other.vertical_align
            && self.border_widths == other.border_widths
    }

    pub const fn layout_axis_direction(&self) -> crate::style::FlowDirection {
        match self.layout {
            Layout::Flex { direction, .. } | Layout::Flow { direction, .. } => direction,
            Layout::Inline => crate::style::FlowDirection::Row,
        }
    }

    pub const fn layout_flow_direction(&self) -> crate::style::FlowDirection {
        match self.layout {
            Layout::Flow { direction, .. } => direction,
            _ => crate::style::FlowDirection::Row,
        }
    }

    pub const fn layout_flow_wrap(&self) -> crate::style::FlowWrap {
        match self.layout {
            Layout::Flow { wrap, .. } => wrap,
            Layout::Inline => crate::style::FlowWrap::Wrap,
            _ => crate::style::FlowWrap::NoWrap,
        }
    }

    pub const fn layout_axis_justify_content(&self) -> crate::style::JustifyContent {
        match self.layout {
            Layout::Flex {
                justify_content, ..
            }
            | Layout::Flow {
                justify_content, ..
            } => justify_content,
            Layout::Inline => crate::style::JustifyContent::Start,
        }
    }

    pub const fn layout_flow_justify_content(&self) -> crate::style::JustifyContent {
        match self.layout {
            Layout::Flow {
                justify_content, ..
            } => justify_content,
            _ => crate::style::JustifyContent::Start,
        }
    }

    pub const fn layout_axis_cross_size(&self) -> CrossSize {
        match self.layout {
            Layout::Flex { cross_axis, .. } | Layout::Flow { cross_axis, .. } => cross_axis.size,
            Layout::Inline => CrossSize::Fit,
        }
    }

    pub const fn layout_axis_align(&self) -> Align {
        match self.layout {
            Layout::Flex { cross_axis, .. } | Layout::Flow { cross_axis, .. } => cross_axis.align,
            Layout::Inline => Align::Start,
        }
    }
}

pub fn compute_style(parsed: &Style, parent: Option<&ComputedStyle>) -> ComputedStyle {
    compute_style_with_context(
        parsed,
        StyleComputeContext {
            parent,
            viewport_width: 0.0,
            viewport_height: 0.0,
            root_font_size: 16.0,
            hovered: false,
        },
    )
}

/// Runtime context for style computation.
///
/// Font-size relative units are resolved from this context. Hovered state
/// selects the authored hover style before declarations are computed.
#[derive(Debug, Clone, Copy)]
pub struct StyleComputeContext<'a> {
    pub parent: Option<&'a ComputedStyle>,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub root_font_size: f32,
    pub hovered: bool,
}

pub fn compute_style_with_context(parsed: &Style, ctx: StyleComputeContext<'_>) -> ComputedStyle {
    let mut computed = ComputedStyle::default();

    if let Some(parent) = ctx.parent {
        apply_inherited_properties(parent, &mut computed);
        computed.selection_background_color = parent.selection_background_color;
    }
    compute_style_over(&mut computed, parsed, ctx);
    computed
}

/// What an Element takes from its ancestors where its own style sets none:
/// each field an ancestor sets, or what counts without one. Every Element
/// holds this, so it is kept small.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InheritedElementStyle {
    pub(crate) line_height: f32,
    pub(crate) vertical_align: Option<VerticalAlign>,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) text_wrap: Option<TextWrap>,
    pub(crate) font_variant: FontVariant,
    pub(crate) scrollbar_theme: Option<ScrollbarTheme>,
    /// Whether the text color is light. An Element has no use for the color
    /// itself, and most changes of it leave this as it was.
    pub(crate) has_light_text: bool,
}

impl Default for InheritedElementStyle {
    fn default() -> Self {
        Self {
            line_height: DEFAULT_LINE_HEIGHT,
            vertical_align: None,
            cursor: None,
            text_wrap: None,
            font_variant: FontVariant::NORMAL,
            scrollbar_theme: None,
            has_light_text: false,
        }
    }
}

/// The computed style of an Element declaring `parsed`.
pub(crate) fn compute_element_style(
    inherited: &InheritedElementStyle,
    parsed: &Style,
    hovered: bool,
) -> ComputedStyle {
    let mut computed = ComputedStyle::default();
    computed.line_height = inherited.line_height.max(0.0);
    if let Some(vertical_align) = inherited.vertical_align {
        computed.vertical_align = vertical_align;
    }
    if let Some(cursor) = inherited.cursor {
        computed.cursor = cursor;
    }
    if let Some(text_wrap) = inherited.text_wrap {
        computed.text_wrap = text_wrap;
    }
    computed.font_variant = inherited.font_variant;
    if let Some(scrollbar_theme) = inherited.scrollbar_theme {
        computed.scrollbar_theme = scrollbar_theme;
    }
    compute_style_over(
        &mut computed,
        parsed,
        StyleComputeContext {
            parent: None,
            viewport_width: 0.0,
            viewport_height: 0.0,
            root_font_size: 16.0,
            hovered,
        },
    );
    computed
}

/// Applies what `parsed` declares to `computed`.
fn compute_style_over(computed: &mut ComputedStyle, parsed: &Style, ctx: StyleComputeContext<'_>) {
    let effective_style = ctx
        .hovered
        .then(|| parsed.hover().map(|hover| parsed.clone() + hover.clone()))
        .flatten();
    let parsed = effective_style.as_ref().unwrap_or(parsed);

    if let Some(selection) = parsed.selection()
        && let Some(background) = selection.background_color()
    {
        computed.selection_background_color = Some(background.to_color());
    }

    for declaration in parsed.declarations() {
        match declaration.property {
            PropertyId::Layout => {
                if let ParsedValue::Layout(value) = &declaration.value {
                    computed.layout = *value;
                }
            }
            PropertyId::Flex => {
                if let ParsedValue::Flex(value) = &declaration.value {
                    computed.flex_grow = value.grow_value().max(0.0);
                    computed.flex_shrink = value.shrink_value().max(0.0);
                    computed.flex_basis = value
                        .basis_value()
                        .map(SizeValue::Length)
                        .unwrap_or(SizeValue::Auto);
                }
            }
            PropertyId::Position => {
                if let ParsedValue::Position(value) = &declaration.value {
                    computed.position = Arc::clone(value);
                }
            }
            PropertyId::Width => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.width = value;
                }
            }
            PropertyId::Height => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.height = value;
                }
            }
            PropertyId::MinWidth => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.min_width = value;
                }
            }
            PropertyId::MinHeight => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.min_height = value;
                }
            }
            PropertyId::MaxWidth => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.max_width = value;
                }
            }
            PropertyId::MaxHeight => {
                if let Some(value) = parse_size_value(&declaration.value) {
                    computed.max_height = value;
                }
            }
            PropertyId::MarginTop => {
                computed.margin.top = parse_length(&declaration.value, computed.margin.top)
            }
            PropertyId::MarginRight => {
                computed.margin.right = parse_length(&declaration.value, computed.margin.right)
            }
            PropertyId::MarginBottom => {
                computed.margin.bottom = parse_length(&declaration.value, computed.margin.bottom)
            }
            PropertyId::MarginLeft => {
                computed.margin.left = parse_length(&declaration.value, computed.margin.left)
            }
            PropertyId::PaddingTop => {
                computed.padding.top = parse_length(&declaration.value, computed.padding.top)
            }
            PropertyId::PaddingRight => {
                computed.padding.right = parse_length(&declaration.value, computed.padding.right)
            }
            PropertyId::PaddingBottom => {
                computed.padding.bottom = parse_length(&declaration.value, computed.padding.bottom)
            }
            PropertyId::PaddingLeft => {
                computed.padding.left = parse_length(&declaration.value, computed.padding.left)
            }
            PropertyId::Gap => computed.gap = parse_length(&declaration.value, computed.gap),
            PropertyId::ScrollDirection => {
                if let ParsedValue::ScrollDirection(value) = &declaration.value {
                    computed.scroll_direction = *value;
                }
            }
            PropertyId::ScrollbarTheme => {
                if let ParsedValue::ScrollbarTheme(value) = &declaration.value {
                    computed.scrollbar_theme = *value;
                }
            }
            PropertyId::Cursor => {
                if let ParsedValue::Cursor(value) = &declaration.value {
                    computed.cursor = *value;
                }
            }
            PropertyId::Color => {
                computed.color = parse_color(&declaration.value).unwrap_or(computed.color)
            }
            PropertyId::BackgroundColor => {
                computed.background_color =
                    parse_color(&declaration.value).unwrap_or(computed.background_color)
            }
            PropertyId::BackgroundImage => {
                if let ParsedValue::Gradient(value) = &declaration.value {
                    computed.background_image = Some((**value).clone());
                }
            }
            PropertyId::BorderImage => {
                if let ParsedValue::Gradient(value) = &declaration.value {
                    computed.border_image = Some((**value).clone());
                }
            }
            PropertyId::FontFamily => {
                if let ParsedValue::FontFamily(value) = &declaration.value {
                    computed.font_families = value.as_slice().to_vec();
                }
            }
            PropertyId::FontSize => {
                if let ParsedValue::FontSize(value) = &declaration.value {
                    computed.font_size = resolve_font_size_px(*value, computed.font_size, ctx);
                }
            }
            PropertyId::FontWeight => {
                if let ParsedValue::FontWeight(value) = &declaration.value {
                    computed.font_weight = value.value().clamp(100, 900);
                }
            }
            PropertyId::FontVariant => {
                if let ParsedValue::FontVariant(value) = &declaration.value {
                    computed.font_variant = *value;
                }
            }
            PropertyId::LineHeight => {
                if let ParsedValue::LineHeight(value) = &declaration.value {
                    computed.line_height = value.value().max(0.0);
                }
            }
            PropertyId::TextWrap => {
                if let ParsedValue::TextWrap(value) = &declaration.value {
                    computed.text_wrap = *value;
                }
            }
            PropertyId::VerticalAlign => {
                if let ParsedValue::VerticalAlign(value) = &declaration.value {
                    computed.vertical_align = *value;
                }
            }
            PropertyId::TextAlign => {
                if let ParsedValue::TextAlign(value) = &declaration.value {
                    computed.text_align = *value;
                }
            }
            PropertyId::BorderRadius => {
                let length = parse_length(&declaration.value, Length::Px(computed.border_radius));
                computed.border_radii.top_left = length;
                computed.border_radii.top_right = length;
                computed.border_radii.bottom_right = length;
                computed.border_radii.bottom_left = length;
            }
            PropertyId::BorderTopLeftRadius => {
                computed.border_radii.top_left =
                    parse_length(&declaration.value, computed.border_radii.top_left)
            }
            PropertyId::BorderTopRightRadius => {
                computed.border_radii.top_right =
                    parse_length(&declaration.value, computed.border_radii.top_right)
            }
            PropertyId::BorderBottomRightRadius => {
                computed.border_radii.bottom_right =
                    parse_length(&declaration.value, computed.border_radii.bottom_right)
            }
            PropertyId::BorderBottomLeftRadius => {
                computed.border_radii.bottom_left =
                    parse_length(&declaration.value, computed.border_radii.bottom_left)
            }
            PropertyId::BorderWidth => {
                let length = parse_length(&declaration.value, Length::Px(computed.border_width));
                computed.border_width = resolve_length_px(length).max(0.0);
                computed.border_widths.top = length;
                computed.border_widths.right = length;
                computed.border_widths.bottom = length;
                computed.border_widths.left = length;
            }
            PropertyId::BorderColor => {
                let color = parse_color(&declaration.value).unwrap_or(computed.border_color);
                computed.border_color = color;
                computed.border_colors.top = color;
                computed.border_colors.right = color;
                computed.border_colors.bottom = color;
                computed.border_colors.left = color;
            }
            PropertyId::BorderTopWidth => {
                computed.border_widths.top =
                    parse_length(&declaration.value, computed.border_widths.top)
            }
            PropertyId::BorderRightWidth => {
                computed.border_widths.right =
                    parse_length(&declaration.value, computed.border_widths.right)
            }
            PropertyId::BorderBottomWidth => {
                computed.border_widths.bottom =
                    parse_length(&declaration.value, computed.border_widths.bottom)
            }
            PropertyId::BorderLeftWidth => {
                computed.border_widths.left =
                    parse_length(&declaration.value, computed.border_widths.left)
            }
            PropertyId::BorderTopColor => {
                computed.border_colors.top =
                    parse_color(&declaration.value).unwrap_or(computed.border_colors.top)
            }
            PropertyId::BorderRightColor => {
                computed.border_colors.right =
                    parse_color(&declaration.value).unwrap_or(computed.border_colors.right)
            }
            PropertyId::BorderBottomColor => {
                computed.border_colors.bottom =
                    parse_color(&declaration.value).unwrap_or(computed.border_colors.bottom)
            }
            PropertyId::BorderLeftColor => {
                computed.border_colors.left =
                    parse_color(&declaration.value).unwrap_or(computed.border_colors.left)
            }
            PropertyId::Opacity => {
                if let ParsedValue::Opacity(value) = &declaration.value {
                    computed.opacity = value.value().clamp(0.0, 1.0);
                }
            }
            PropertyId::BoxShadow => {
                if let ParsedValue::BoxShadow(value) = &declaration.value {
                    computed.box_shadow = value.clone();
                }
            }
            PropertyId::Transform => {
                if let ParsedValue::Transform(value) = &declaration.value {
                    computed.transform = value.clone();
                }
            }
            PropertyId::TransformOrigin => {
                if let ParsedValue::TransformOrigin(value) = &declaration.value {
                    computed.transform_origin = *value;
                }
            }
            PropertyId::BackfaceVisibility => {
                if let ParsedValue::BackfaceVisibility(value) = &declaration.value {
                    computed.backface_visibility = *value;
                }
            }
            PropertyId::Transition => {
                if let ParsedValue::Transition(value) = &declaration.value {
                    computed.transition = value.clone();
                }
            }
            PropertyId::Animator => {
                if let ParsedValue::Animator(value) = &declaration.value {
                    computed.animator = Some((**value).clone());
                }
            }
        }
    }

    computed.border_width = max4(
        resolve_length_px(computed.border_widths.top),
        resolve_length_px(computed.border_widths.right),
        resolve_length_px(computed.border_widths.bottom),
        resolve_length_px(computed.border_widths.left),
    );
    computed.border_color = computed.border_colors.top;
    computed.border_radius = max4(
        resolve_length_px(computed.border_radii.top_left),
        resolve_length_px(computed.border_radii.top_right),
        resolve_length_px(computed.border_radii.bottom_right),
        resolve_length_px(computed.border_radii.bottom_left),
    )
    .max(0.0);
}

fn parse_size_value(input: &ParsedValue) -> Option<SizeValue> {
    if let ParsedValue::Auto = input {
        return Some(SizeValue::Auto);
    }
    match input {
        ParsedValue::Length(value) => Some(SizeValue::Length(*value)),
        _ => None,
    }
}

fn parse_length(input: &ParsedValue, fallback: Length) -> Length {
    match input {
        ParsedValue::Length(value) => *value,
        _ => fallback,
    }
}

fn parse_color(input: &ParsedValue) -> Option<Color> {
    let ParsedValue::Color(raw) = input else {
        return None;
    };
    Some(raw.to_color())
}

fn resolve_length_px(length: Length) -> f32 {
    length.resolve_without_percent_base(0.0, 0.0)
}

fn resolve_font_size_px(
    font_size: FontSize,
    parent_font_size: f32,
    ctx: StyleComputeContext<'_>,
) -> f32 {
    font_size.resolve_px(
        parent_font_size,
        ctx.root_font_size,
        ctx.viewport_width,
        ctx.viewport_height,
    )
}

fn max4(a: f32, b: f32, c: f32, d: f32) -> f32 {
    a.max(b).max(c).max(d)
}

#[cfg(test)]
mod tests;
