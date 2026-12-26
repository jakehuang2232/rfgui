#![allow(missing_docs)]

//! Adapters that convert RSX trees into low-level retained host elements.
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::style::style_props::{StylePropTrait, property_is_inherited, validate_style};
use crate::style::{
    Color, Cursor, FontVariant, Length, ParsedValue, Position, PropertyId, ScrollbarTheme, TextWrap,
};
use crate::style::{
    ComputedStyle, DEFAULT_LINE_HEIGHT, InheritedElementStyle, Style, StyleComputeContext,
    compute_style_with_context,
};
use crate::ui::{FromPropValue, PropValue, RsxElementNode, RsxNode, RsxTextNode, use_context};
use crate::view::base_component::text_area::TextAreaProjectionSegment;
use crate::view::base_component::{
    Element, ElementTrait, Image, Svg, Text, TextArea, TextAreaImeContext,
};
use crate::view::node_arena::{Node, NodeArena, NodeKey};
use crate::view::{ElementStylePropSchema, ImageSource, SvgSource, TextStylePropSchema};
// 軌 1 #14 Phase 7: identity / global-path / stable-id machinery
// moved to `ui::rsx_tree`. Re-exported here so existing
// `renderer_adapter::*` paths keep working.
pub(crate) use crate::ui::{
    GlobalNodePath, child_global_node_path, child_identity_token, current_global_node_path,
    element_runtime_name, global_node_path_of, next_identity_ordinal, stable_node_id_from_parts,
};

/// What a node takes from the styles of its ancestors. Most elements set
/// nothing their descendants inherit and pass on the one they were given, so
/// a copy is cheap.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleCascadeContext {
    /// Only its inherited fields and the selection color are meaningful.
    parent: Rc<ComputedStyle>,
    active_inherited_properties: PropertySet,
    pub(crate) root_font_size: f32,
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PropertySet(u64);

impl PropertySet {
    fn insert(&mut self, property: PropertyId) {
        self.0 |= 1 << property as u32;
    }

    fn contains(self, property: PropertyId) -> bool {
        self.0 & (1 << property as u32) != 0
    }

    /// The properties `style` sets for its descendants.
    fn inherited_from(style: &Style) -> Self {
        let mut set = Self::default();
        for declaration in style.declarations() {
            if property_is_inherited(declaration.property) {
                set.insert(declaration.property);
            }
        }
        set
    }
}

impl Default for StyleCascadeContext {
    fn default() -> Self {
        let mut active = PropertySet::default();
        active.insert(PropertyId::FontSize);
        Self {
            parent: Rc::new(ComputedStyle::default()),
            active_inherited_properties: active,
            root_font_size: 16.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
        }
    }
}

impl StyleCascadeContext {
    pub(crate) fn from_viewport_style(
        style: &Style,
        viewport_width: f32,
        viewport_height: f32,
    ) -> Self {
        let parent = compute_style_with_context(
            style,
            StyleComputeContext {
                parent: None,
                viewport_width,
                viewport_height,
                root_font_size: 16.0,
                hovered: false,
            },
        );
        let root_font_size = parent.font_size;
        let mut active = PropertySet::inherited_from(style);
        active.insert(PropertyId::FontSize);
        Self {
            parent: Rc::new(parent),
            active_inherited_properties: active,
            root_font_size,
            viewport_width,
            viewport_height,
        }
    }

    /// Mutate this runtime cascade with declarations authored in an
    /// ancestor style. The registry decides which authored properties
    /// become active inherited values; `compute_style_with_context`
    /// produces the next computed parent snapshot.
    /// Merges the inherited fields an element passes to its descendants:
    /// those of `style`, and of its hover style while `hovered`.
    pub(crate) fn merge_style(&mut self, style: &Style, hovered: bool) {
        let hover = style.hover().filter(|_| hovered);
        let set = [Some(style), hover]
            .into_iter()
            .flatten()
            .fold(0, |set, style| set | PropertySet::inherited_from(style).0);
        if set == 0
            && style.selection().is_none()
            && hover.is_none_or(|hover| hover.selection().is_none())
        {
            return;
        }
        self.parent = Rc::new(compute_style_with_context(
            style,
            StyleComputeContext {
                parent: Some(&self.parent),
                viewport_width: self.viewport_width,
                viewport_height: self.viewport_height,
                root_font_size: self.root_font_size,
                hovered,
            },
        ));
        self.active_inherited_properties.0 |= set;
    }

    pub(crate) fn has_inherited(&self, property: PropertyId) -> bool {
        self.active_inherited_properties.contains(property)
    }

    pub(crate) fn inherited_font_families(&self) -> Option<&[String]> {
        self.has_inherited(PropertyId::FontFamily)
            .then_some(self.parent.font_families.as_slice())
    }

    pub(crate) fn inherited_font_size(&self) -> Option<f32> {
        self.has_inherited(PropertyId::FontSize)
            .then_some(self.parent.font_size)
    }

    pub(crate) fn inherited_font_weight(&self) -> Option<u16> {
        self.has_inherited(PropertyId::FontWeight)
            .then_some(self.parent.font_weight)
    }

    pub(crate) fn inherited_font_variant(&self) -> Option<FontVariant> {
        self.has_inherited(PropertyId::FontVariant)
            .then_some(self.parent.font_variant)
    }

    pub(crate) fn inherited_color(&self) -> Option<Color> {
        self.has_inherited(PropertyId::Color)
            .then_some(self.parent.color)
    }

    pub(crate) fn inherited_cursor(&self) -> Option<Cursor> {
        self.has_inherited(PropertyId::Cursor)
            .then_some(self.parent.cursor)
    }

    pub(crate) fn inherited_text_wrap(&self) -> Option<TextWrap> {
        self.has_inherited(PropertyId::TextWrap)
            .then_some(self.parent.text_wrap)
    }

    pub(crate) fn inherited_scrollbar_theme(&self) -> Option<ScrollbarTheme> {
        self.has_inherited(PropertyId::ScrollbarTheme)
            .then_some(self.parent.scrollbar_theme)
    }

    pub(crate) fn inherited_line_height(&self) -> Option<f32> {
        self.has_inherited(PropertyId::LineHeight)
            .then_some(self.parent.line_height)
    }

    pub(crate) fn inherited_vertical_align(&self) -> Option<crate::style::VerticalAlign> {
        self.has_inherited(PropertyId::VerticalAlign)
            .then_some(self.parent.vertical_align)
    }

    /// What an Element below takes where its style sets none.
    pub(crate) fn inherited_element_style(&self) -> InheritedElementStyle {
        InheritedElementStyle {
            line_height: self.inherited_line_height().unwrap_or(DEFAULT_LINE_HEIGHT),
            vertical_align: self.inherited_vertical_align(),
            cursor: self.inherited_cursor(),
            text_wrap: self.inherited_text_wrap(),
            font_variant: self.inherited_font_variant().unwrap_or_default(),
            scrollbar_theme: self.inherited_scrollbar_theme(),
            has_light_text: self.inherited_color().is_some_and(is_light),
        }
    }

    pub(crate) fn inherited_selection_background_color(&self) -> Option<Color> {
        self.parent.selection_background_color
    }
}

/// Whether text of this color is meant for a dark background.
pub(crate) fn is_light(color: Color) -> bool {
    let [red, green, blue, _] = color.to_rgba_u8().map(f32::from);
    red * 0.299 + green * 0.587 + blue * 0.114 > 127.5
}

pub(crate) fn computed_parent_from_style_cascade(cascade: &StyleCascadeContext) -> &ComputedStyle {
    &cascade.parent
}

/// Build a `Box<dyn ElementTrait>` for a bare `RsxNode::Text` leaf — i.e.
/// raw text content sitting inside a parent container. Distinct from
/// [`convert_text_element`], which builds the `<Text>` host tag from an
/// `RsxNode::Element` (props + concatenated child content).
///
/// 軌 A #7: a bare text leaf has no explicit style. All inherited props go
/// through `apply_inherited` so per-prop explicit flags stay `false` —
/// future ancestor style changes re-cascade into this node.
fn convert_text_leaf(
    text: &RsxTextNode,
    path: &[u64],
    global_path: Option<&GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Box<dyn ElementTrait> {
    let content = text_with_text_area_ime_preedit(text.content.clone());
    let mut text_node = Text::from_content_with_id(
        stable_node_id_from_parts("TextNode", path, global_path),
        content,
    );
    text_node.apply_inherited(style_cascade);
    Box::new(text_node)
}

/// Build the container Element plus child-inherited text style without
/// walking children. Used by the descriptor path
/// ([`convert_container_element_desc`]).
fn build_container_element_shell(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<&GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<(Box<Element>, StyleCascadeContext), String> {
    let initial_size = if path.is_empty() { 10_000.0 } else { 0.0 };
    let mut user_style: Option<Rc<Style>> = None;
    for (key, value) in node.props.iter() {
        if *key == "style" {
            let style = as_element_style(value, key)?;
            user_style = Some(match user_style {
                Some(earlier) => Rc::new(Rc::unwrap_or_clone(earlier).merge_borrowed(&style)),
                None => style,
            });
        }
    }
    let mut element = Element::with_layered_style(
        stable_node_id_from_parts(element_runtime_name(node), path, global_path),
        initial_size,
        style_cascade.inherited_element_style(),
        user_style.unwrap_or_else(Style::shared_empty),
    );
    // 軌 1 #14 Phase 1: cold-path prop dispatch lives on the host
    // (`Element::ingest_props`), the same code path the incremental
    // commit reaches via `apply_prop`. The shell here only owns
    // identity, layered style, and child cascade — anchor / padding /
    // opacity / event handlers all flow through the host.
    element.ingest_props(node)?;
    // Phase 3: child cascade goes through the host. Element merges
    // its authored style onto `parent`.
    let child_style_cascade = element.child_style_cascade(style_cascade);

    Ok((element, child_style_cascade))
}

pub(crate) fn convert_text_element(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<Box<dyn ElementTrait>, String> {
    let mut text_content = String::new();
    let mut text = Text::from_content_with_id(
        stable_node_id_from_parts("Text", path, global_path.as_ref()),
        "",
    );
    let mut style: Option<Rc<Style>> = None;

    // The local style is decoded once and then applied by
    // `TextComputedStyleBridge`; `Text::ingest_props` rejects other props.
    for (key, value) in node.props.iter() {
        if *key == "style" {
            style = Some(as_text_style(value, key)?);
        }
    }
    text.ingest_props(node)?;

    text.apply_style_cold(style.as_deref(), style_cascade);

    for child in &node.children {
        append_text_children(&mut text_content, child)?;
    }

    text.set_text(text_with_text_area_ime_preedit(text_content));
    Ok(Box::new(text))
}

pub(crate) fn text_with_text_area_ime_preedit(mut content: String) -> String {
    let Some(ctx) = use_context::<TextAreaImeContext>() else {
        return content;
    };
    if ctx.preedit.is_empty() {
        return content;
    }
    let char_len = content.chars().count();
    let insert_at = ctx.local_cursor_in_projection.min(char_len);
    let byte = content
        .char_indices()
        .nth(insert_at)
        .map(|(byte, _)| byte)
        .unwrap_or(content.len());
    content.insert_str(byte, ctx.preedit.as_str());
    content
}

fn append_text_children(out: &mut String, node: &RsxNode) -> Result<(), String> {
    match node {
        RsxNode::Text(content) => {
            out.push_str(&content.content);
            Ok(())
        }
        RsxNode::Fragment(fragment) => {
            for child in &fragment.children {
                append_text_children(out, child)?;
            }
            Ok(())
        }
        _ => Err("<Text> children must be string".to_string()),
    }
}
/// `<TextArea>` descriptor builder.
///
/// Spawns a single `TextAreaTextRun` child at descriptor-build time for
/// the no-`on_render` case (and the placeholder fallback when content is
/// empty). Wires text-side style sources:
/// - the text fields of `style` (font, font size, color, ...), cascaded
///   to the Run
/// - inherited font-family / font-size / font-weight / color
///
/// Box-model props (`background` / `border` / `border_radius` / `padding`
/// / `width` / `height`) deliberately do *not* apply to TextArea — per
/// design A1 the user wraps `<TextArea>` in an `<Element>` for those.
/// See `docs/design/textarea-v2.md`.
pub(crate) fn convert_text_area_element_desc(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    let stable_id = stable_node_id_from_parts("TextArea", path, global_path.as_ref());
    let mut text_area = TextArea::with_stable_id(stable_id);
    let mut style: Option<Rc<Style>> = None;

    // The local style is decoded once and then applied by
    // `TextAreaComputedStyleBridge`. The rest of the schema flows through
    // `TextArea::ingest_props`.
    for (key, value) in node.props.iter() {
        if *key == "style" {
            style = Some(as_element_style(value, key)?);
        }
    }
    text_area.ingest_props(node)?;

    text_area.normalize_content();
    text_area.apply_style_cold(style.as_deref(), style_cascade);

    let child_descriptors =
        text_area.build_children(node, path, global_path.as_ref(), style_cascade)?;

    Ok(ElementDescriptor {
        element: Box::new(text_area) as Box<dyn ElementTrait>,
        children: child_descriptors,
        side_slots: Vec::new(),
        node_ref: None,
        interaction: Default::default(),
    })
}

/// `<TextAreaProjectionSegment>` descriptor builder.
///
/// Internal host emitted only by `<TextArea>` schema render to wrap a
/// single user projection in the inline child list. Carries the source
/// `char_range`; payload is the user RSX subtree which is converted
/// using the same inherited text style as TextArea's other inline
/// children (M3 will narrow this to a TextArea-resolved cascade).
pub(crate) fn convert_text_area_projection_segment_element_desc(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    let stable_id =
        stable_node_id_from_parts("TextAreaProjectionSegment", path, global_path.as_ref());
    let mut segment = TextAreaProjectionSegment::with_stable_id(stable_id);
    let mut range_start: usize = 0;
    let mut range_end: usize = 0;
    for (key, value) in node.props.iter() {
        if *key == "key" {
            continue;
        }
        match *key {
            "char_range_start" => range_start = as_usize(value, key)?.unwrap_or(0),
            "char_range_end" => range_end = as_usize(value, key)?.unwrap_or(0),
            _ => {
                return Err(format!(
                    "unknown prop `{}` on <TextAreaProjectionSegment>",
                    key
                ));
            }
        }
    }
    if range_end < range_start {
        range_end = range_start;
    }
    segment.set_char_range(range_start..range_end);

    let child_descriptors =
        segment.build_children(node, path, global_path.as_ref(), style_cascade)?;

    Ok(ElementDescriptor {
        element: Box::new(segment) as Box<dyn ElementTrait>,
        children: child_descriptors,
        side_slots: Vec::new(),
        node_ref: None,
        interaction: Default::default(),
    })
}

pub(crate) fn convert_image_slot_desc(
    value: &PropValue,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
    slot_name: &str,
) -> Result<Vec<ElementDescriptor>, String> {
    let slot_node = RsxNode::from_prop_value(value.clone())?;
    let mut wrapper = Element::new_with_id(
        stable_node_id_from_parts(slot_name, path, global_path.as_ref()),
        0.0,
        0.0,
        0.0,
        0.0,
    );
    let mut wrapper_style = Style::new();
    wrapper_style.insert(
        PropertyId::Position,
        ParsedValue::position(
            Position::absolute()
                .left(Length::px(0.0))
                .right(Length::px(0.0))
                .top(Length::px(0.0))
                .bottom(Length::px(0.0)),
        ),
    );
    wrapper.apply_style(wrapper_style);

    let mut slot_path = Vec::with_capacity(path.len() + 1);
    slot_path.extend_from_slice(path);
    slot_path.push(stable_node_id_from_parts(slot_name, path, None));
    let slot_global_path = child_global_node_path(
        global_path.as_ref(),
        &slot_node,
        slot_path[slot_path.len() - 1],
    );
    let mut wrapper_children: Vec<ElementDescriptor> = Vec::new();
    append_child_nodes_flattening_fragments_desc(
        &slot_node,
        &slot_path,
        slot_global_path,
        style_cascade,
        &mut wrapper_children,
    )?;

    Ok(vec![ElementDescriptor {
        element: Box::new(wrapper) as Box<dyn ElementTrait>,
        children: wrapper_children,
        side_slots: Vec::new(),
        node_ref: None,
        interaction: Default::default(),
    }])
}

pub(crate) fn convert_image_element_desc(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    let mut source: Option<ImageSource> = None;
    let mut style: Option<Rc<Style>> = None;
    let mut loading_descs: Vec<ElementDescriptor> = Vec::new();
    let mut error_descs: Vec<ElementDescriptor> = Vec::new();

    // Cold-path-owned props: required `source` constructor arg,
    // layered style, and slot subtrees (need cold path / global_path).
    for (key, value) in node.props.iter() {
        match *key {
            "source" => source = Some(ImageSource::from_prop_value(value.clone())?),
            "style" => style = Some(as_element_style(value, key)?),
            "loading" => {
                loading_descs = convert_image_slot_desc(
                    value,
                    path,
                    global_path.clone(),
                    style_cascade,
                    "loading",
                )?;
            }
            "error" => {
                error_descs = convert_image_slot_desc(
                    value,
                    path,
                    global_path.clone(),
                    style_cascade,
                    "error",
                )?;
            }
            _ => {}
        }
    }

    let mut image = Image::new_with_id(
        stable_node_id_from_parts("Image", path, global_path.as_ref()),
        source.ok_or_else(|| "<Image> requires `source`".to_string())?,
    );
    image.set_slot_inputs_cold(node, path, global_path.clone(), style_cascade);
    image.ingest_props(node)?;
    image.apply_style(style.map(Rc::unwrap_or_clone).unwrap_or_default());

    let mut side_slots: Vec<SideSlot> = Vec::new();
    if !loading_descs.is_empty() {
        side_slots.push(SideSlot {
            name: "loading",
            descriptors: loading_descs,
        });
    }
    if !error_descs.is_empty() {
        side_slots.push(SideSlot {
            name: "error",
            descriptors: error_descs,
        });
    }

    let children = image.build_children(node, path, global_path.as_ref(), style_cascade)?;

    Ok(ElementDescriptor {
        element: Box::new(image) as Box<dyn ElementTrait>,
        children,
        side_slots,
        node_ref: None,
        interaction: Default::default(),
    })
}

pub(crate) fn convert_svg_element_desc(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    let mut source: Option<SvgSource> = None;
    let mut style: Option<Rc<Style>> = None;
    let mut loading_descs: Vec<ElementDescriptor> = Vec::new();
    let mut error_descs: Vec<ElementDescriptor> = Vec::new();

    // Cold-path-owned props: required `source` constructor arg,
    // layered style, and slot subtrees (need cold path / global_path).
    for (key, value) in node.props.iter() {
        match *key {
            "source" => source = Some(SvgSource::from_prop_value(value.clone())?),
            "style" => style = Some(as_element_style(value, key)?),
            "loading" => {
                loading_descs = convert_image_slot_desc(
                    value,
                    path,
                    global_path.clone(),
                    style_cascade,
                    "loading",
                )?;
            }
            "error" => {
                error_descs = convert_image_slot_desc(
                    value,
                    path,
                    global_path.clone(),
                    style_cascade,
                    "error",
                )?;
            }
            _ => {}
        }
    }

    let mut svg = Svg::new_with_id(
        stable_node_id_from_parts("Svg", path, global_path.as_ref()),
        source.ok_or_else(|| "<Svg> requires `source`".to_string())?,
    );
    svg.set_slot_inputs_cold(node, path, global_path.clone(), style_cascade);
    svg.ingest_props(node)?;
    svg.apply_style(style.map(Rc::unwrap_or_clone).unwrap_or_default());

    let mut side_slots: Vec<SideSlot> = Vec::new();
    if !loading_descs.is_empty() {
        side_slots.push(SideSlot {
            name: "loading",
            descriptors: loading_descs,
        });
    }
    if !error_descs.is_empty() {
        side_slots.push(SideSlot {
            name: "error",
            descriptors: error_descs,
        });
    }

    let children = svg.build_children(node, path, global_path.as_ref(), style_cascade)?;

    Ok(ElementDescriptor {
        element: Box::new(svg) as Box<dyn ElementTrait>,
        children,
        side_slots,
        node_ref: None,
        interaction: Default::default(),
    })
}

// 軌 1 #14 Phase 7: PropValue→typed-value decoders moved to
// `ui::rsx_tree`. Re-exported here so existing
// `renderer_adapter::as_*` paths keep working.
pub(crate) use crate::ui::{as_binding_string, as_bool, as_f32, as_owned_string, as_usize};

pub(crate) fn as_element_style(value: &PropValue, key: &str) -> Result<Rc<Style>, String> {
    style_from_prop_value::<ElementStylePropSchema>(value, key, "ElementStylePropSchema")
}

pub(crate) fn as_text_style(value: &PropValue, key: &str) -> Result<Rc<Style>, String> {
    style_from_prop_value::<TextStylePropSchema>(value, key, "TextStylePropSchema")
}

fn style_from_prop_value<P>(
    value: &PropValue,
    key: &str,
    expected: &str,
) -> Result<Rc<Style>, String>
where
    P: StylePropTrait + 'static,
{
    let style = crate::view::tags::lowered_host_style::<P>(value)
        .ok_or_else(|| format!("prop `{key}` expects {expected} value"))?;
    validate_style::<P::Accepted>(style).map_err(|err| format!("prop `{key}` contains {err}"))?;
    Ok(Rc::clone(style))
}

// -----------------------------------------------------------------------------
// Approach-C descriptor pipeline.
//
// The legacy `rsx_to_elements_*` functions above return boxed element
// trees whose `Element.children` field (now `Vec<NodeKey>`) cannot be
// populated outside an arena. The two-phase pipeline below builds an
// arena-independent `ElementDescriptor` tree from an `RsxNode`, then
// commits it into a `NodeArena` depth-first, setting parent/children
// wiring and mirroring the child-key list onto `Element.children` so the
// `ElementTrait::children()` API stays in sync.
//
// Callers (`render_rsx`, reconcile patch paths) hold the arena and use
// `commit_descriptor_tree` / `arena_insert_child` / `arena_remove_child`
// / `arena_replace_child` to apply full subtrees or individual edits.

/// Arena-independent tree node produced during RSX → element conversion.
///
/// Holds a fully-populated element plus its child descriptors. Committed
/// into a `NodeArena` by [`commit_descriptor_tree`], which inserts nodes
/// depth-first and wires parent/child links.
///
/// Exposed for downstream test fixtures only; not part of the stable API.
#[doc(hidden)]
pub struct ElementDescriptor {
    pub element: Box<dyn ElementTrait>,
    pub children: Vec<ElementDescriptor>,
    /// Side-channel subtrees: in the arena their parent is this node,
    /// but they stay outside `Node.children` so they don't enter
    /// layout / paint flow until the host activates them. Image / Svg
    /// use this for `loading` / `error` slots. After commit, the host
    /// receives the freshly allocated keys via
    /// [`ElementTrait::attach_side_slot`].
    pub side_slots: Vec<SideSlot>,
    /// The element's `node_ref` prop, taken out before the host built it.
    /// [`commit_descriptor_tree`] binds it to the committed node.
    pub node_ref: Option<crate::ui::NodeRef>,
    pub interaction: crate::view::node_arena::InteractionProperties,
}

/// Named side-channel subtree on an [`ElementDescriptor`].
#[doc(hidden)]
pub struct SideSlot {
    pub name: &'static str,
    pub descriptors: Vec<ElementDescriptor>,
}

impl ElementDescriptor {
    pub fn leaf(element: Box<dyn ElementTrait>) -> Self {
        Self {
            element,
            children: Vec::new(),
            side_slots: Vec::new(),
            node_ref: None,
            interaction: Default::default(),
        }
    }
}

/// Commit a descriptor tree into the arena under the given parent.
///
/// Depth-first: inserts each element into a fresh slot, sets its
/// `Node.parent`, recurses for children, then records the full child-key
/// list on both `Node.children` and the parent element's
/// `Element.children` mirror (when the element is an `Element`). Returns
/// the freshly allocated root key.
///
/// Exposed for downstream test fixtures only; not part of the stable API.
#[doc(hidden)]
pub fn commit_descriptor_tree(
    arena: &mut NodeArena,
    parent: Option<NodeKey>,
    desc: ElementDescriptor,
) -> NodeKey {
    let ElementDescriptor {
        element,
        children,
        side_slots,
        node_ref,
        interaction,
    } = desc;
    let mut node = Node::with_parent(element, parent);
    node.interaction = interaction.into();
    let key = arena.insert(node);
    if node_ref.is_some() {
        arena.bind_node_ref(key, node_ref);
    }
    let mut child_keys = Vec::with_capacity(children.len());
    for child in children {
        let child_key = commit_descriptor_tree(arena, Some(key), child);
        child_keys.push(child_key);
    }
    // Source of truth: Node.children in the arena wrapper.
    arena.set_children(key, child_keys.clone());
    // Mirror into Element.children so `ElementTrait::children()` works.
    // Use a take/replace dance so `replace_children` can inspect
    // child elements in the arena to recompute the absolute-descendant
    // flag without double-borrowing the current slot.
    arena.with_element_taken(key, |element, arena_ref| {
        if let Some(el) = element.as_any_mut().downcast_mut::<Element>() {
            let _previous = el.replace_children(arena_ref, child_keys);
        } else {
            element.sync_children_mirror(&child_keys);
        }
    });
    // Phase 4: side-channel subtrees commit under the same parent
    // but bypass `Node.children`. Each slot's NodeKeys go back to the
    // host via `attach_side_slot`.
    for slot in side_slots {
        let SideSlot { name, descriptors } = slot;
        let slot_keys: Vec<NodeKey> = descriptors
            .into_iter()
            .map(|d| commit_descriptor_tree(arena, Some(key), d))
            .collect();
        arena.with_element_taken(key, |element, _arena_ref| {
            element.attach_side_slot(name, slot_keys);
        });
    }
    arena.with_element_taken(key, |element, arena_ref| {
        element.after_commit(arena_ref, key);
    });
    key
}

/// Follow one child per path step without copying the sibling list.
pub(crate) fn resolve_path(arena: &NodeArena, root: NodeKey, path: &[usize]) -> Option<NodeKey> {
    path.iter()
        .try_fold(root, |parent, &index| arena.child_key_at(parent, index))
}

/// Commit `desc` as a new child of `parent` at `index`, keeping both
/// `Node.children` and the parent element's `Element.children` mirror in
/// sync.
pub(crate) fn arena_insert_child(
    arena: &mut NodeArena,
    parent: NodeKey,
    index: usize,
    desc: ElementDescriptor,
) -> NodeKey {
    let key = commit_descriptor_tree(arena, Some(parent), desc);
    let mut children = arena.children_of(parent);
    children.insert(index.min(children.len()), key);
    arena_replace_children(arena, parent, children);
    key
}

/// Commit each descriptor as a new child of `parent`, at the index it has
/// once all of them are in. The indices ascend.
pub(crate) fn arena_insert_children(
    arena: &mut NodeArena,
    parent: NodeKey,
    inserted: impl IntoIterator<Item = (usize, ElementDescriptor)>,
) {
    let mut kept = arena.children_of(parent).into_iter();
    let mut children = Vec::with_capacity(kept.len());
    for (index, desc) in inserted {
        debug_assert!(index >= children.len());
        children.extend(kept.by_ref().take(index.saturating_sub(children.len())));
        children.push(commit_descriptor_tree(arena, Some(parent), desc));
    }
    children.extend(kept);
    arena_replace_children(arena, parent, children);
}

/// Apply `moves` of a child of `parent` from one index to another, in turn:
/// each names the indices the earlier ones leave. A key that is not where its
/// move says is looked up, and one that is no longer a child is left out.
pub(crate) fn arena_move_children(
    arena: &mut NodeArena,
    parent: NodeKey,
    moves: impl IntoIterator<Item = (NodeKey, usize, usize)>,
) {
    let mut children = arena.children_of(parent);
    for (key, from, to) in moves {
        let from = if children.get(from) == Some(&key) {
            from
        } else if let Some(from) = children.iter().position(|&child| child == key) {
            from
        } else {
            continue;
        };
        children.remove(from);
        children.insert(to.min(children.len()), key);
    }
    arena_replace_children(arena, parent, children);
}

/// Sets the child list of `parent` in both places that hold it.
fn arena_replace_children(arena: &mut NodeArena, parent: NodeKey, children: Vec<NodeKey>) {
    arena.set_children(parent, children.clone());
    arena.mutate_element_with_invalidation(parent, |element, cx| {
        if let Some(el) = element.as_any_mut().downcast_mut::<Element>() {
            let _previous = el.replace_children(cx.arena(), children);
            cx.invalidate(crate::view::base_component::DirtyFlags::ALL);
        }
    });
}

/// Remove the child of `parent` at `index` (and its whole subtree),
/// keeping both child-list stores in sync.
pub(crate) fn arena_remove_child(arena: &mut NodeArena, parent: NodeKey, index: usize) {
    if let Some(child) = arena.child_key_at(parent, index) {
        arena_remove_children(arena, parent, &[child]);
    }
}

/// Remove `removed` (and their whole subtrees) from `parent`, keeping both
/// child-list stores in sync. A key that is no longer a child still has its
/// subtree dropped, so no slot leaks.
pub(crate) fn arena_remove_children(arena: &mut NodeArena, parent: NodeKey, removed: &[NodeKey]) {
    let mut children = arena.children_of(parent);
    let count = children.len();
    match removed {
        [key] => children.retain(|child| child != key),
        _ => {
            let removed: rustc_hash::FxHashSet<NodeKey> = removed.iter().copied().collect();
            children.retain(|child| !removed.contains(child));
        }
    }
    if children.len() != count {
        arena_replace_children(arena, parent, children);
    }
    arena.remove_subtrees(removed);
}

// --- RSX → ElementDescriptor conversion -------------------------------------

/// Top-level: convert an `RsxNode` tree into a list of root descriptors
/// (fragments flattened). Inherited text style derived from the provided
/// viewport style.
///
/// Exposed for downstream test fixtures only; not part of the stable API.
#[doc(hidden)]
pub fn rsx_to_descriptors_with_context(
    root: &RsxNode,
    viewport_style: &Style,
    viewport_width: f32,
    viewport_height: f32,
) -> (Vec<ElementDescriptor>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let mut path = Vec::new();
    let inherited =
        StyleCascadeContext::from_viewport_style(viewport_style, viewport_width, viewport_height);
    let global_path = current_global_node_path(root, None);
    append_nodes_with_path_desc(
        root,
        &mut out,
        &mut path,
        global_path,
        &inherited,
        &mut errors,
    );
    (out, errors)
}

/// Like `rsx_to_descriptors_with_context` but seeded with an explicit
/// path scope + inherited style (not a viewport style). Used by
/// TextArea projection rebuilding to emit descriptor trees that
/// commit into an existing arena under the owning TextArea.
pub(crate) fn rsx_to_descriptors_scoped_with_context(
    root: &RsxNode,
    scope: &[u64],
    inherited_style: &Style,
    viewport_width: f32,
    viewport_height: f32,
) -> Result<Vec<ElementDescriptor>, String> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let mut path: Vec<u64> = scope.to_vec();
    let inherited =
        StyleCascadeContext::from_viewport_style(inherited_style, viewport_width, viewport_height);
    let global_path = current_global_node_path(root, None);
    append_nodes_with_path_desc(
        root,
        &mut out,
        &mut path,
        global_path,
        &inherited,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(out)
}

/// Convert one subtree while preserving the identity context it has in
/// `full_root`. Incremental Fiber patches carry index paths relative to
/// the authored RSX tree; restarting conversion from the detached subtree
/// would restart sibling ordinals and mint duplicate stable ids.
pub(crate) fn rsx_subtree_to_descriptors_with_inherited(
    full_root: &RsxNode,
    index_path: &[usize],
    inherited: &StyleCascadeContext,
) -> Result<Vec<ElementDescriptor>, String> {
    let (root, path, global_path) =
        crate::ui::node_with_identity_context_by_index_path(full_root, index_path)?;
    rsx_to_descriptors_with_identity_context(root, path, global_path, inherited)
}

/// Convert `root`, which sits at `path` and `global_path` in its tree.
pub(crate) fn rsx_to_descriptors_with_identity_context(
    root: &RsxNode,
    mut path: Vec<u64>,
    global_path: Option<GlobalNodePath>,
    inherited: &StyleCascadeContext,
) -> Result<Vec<ElementDescriptor>, String> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    append_nodes_with_path_desc(
        root,
        &mut out,
        &mut path,
        global_path,
        inherited,
        &mut errors,
    );
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(out)
}

/// M6 cascade: rebuild the `StyleCascadeContext` that the cold-path
/// converter would see at `parent_key`. Walks the arena parent chain
/// root→parent and replays each Element ancestor's user-authored text
/// cascade style through `StyleCascadeContext::merge_style`, matching
/// exactly what `build_container_element_shell` does during cold
/// convert.
///
/// Non-Element ancestors (Text, TextArea, user hosts) contribute no
/// cascading style — the cold path treats them as leaves in the
/// cascade accumulation loop — so they're skipped here.
pub(crate) fn style_cascade_at_parent(
    arena: &NodeArena,
    parent_key: NodeKey,
    viewport_style: &Style,
    viewport_width: f32,
    viewport_height: f32,
) -> StyleCascadeContext {
    // Collect ancestor chain parent→root, then reverse to walk root→parent.
    let mut chain: Vec<NodeKey> = Vec::new();
    let mut cursor = Some(parent_key);
    while let Some(k) = cursor {
        chain.push(k);
        cursor = arena.get(k).and_then(|node| node.parent);
    }
    chain.reverse();

    let mut inherited =
        StyleCascadeContext::from_viewport_style(viewport_style, viewport_width, viewport_height);
    for key in chain {
        let Some(node) = arena.get(key) else { continue };
        if let Some(el) = node.element.as_any().downcast_ref::<Element>() {
            el.merge_text_cascade_into(&mut inherited);
        }
    }
    inherited
}

fn append_nodes_with_path_desc(
    node: &RsxNode,
    out: &mut Vec<ElementDescriptor>,
    path: &mut Vec<u64>,
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
    errors: &mut Vec<String>,
) {
    match node {
        RsxNode::Fragment(fragment) => {
            let current_global_path = current_global_node_path(node, global_path.as_ref());
            let mut ordinals = FxHashMap::<&'static str, usize>::default();
            for child in &fragment.children {
                let ordinal = next_identity_ordinal(&mut ordinals, child.identity());
                let token = child_identity_token(child, ordinal);
                path.push(token);
                let child_global_path =
                    child_global_node_path(current_global_path.as_ref(), child, token);
                append_nodes_with_path_desc(
                    child,
                    out,
                    path,
                    child_global_path,
                    style_cascade,
                    errors,
                );
                path.pop();
            }
        }
        _ => {
            let current_global_path = current_global_node_path(node, global_path.as_ref());
            match convert_node_desc(node, path, current_global_path, style_cascade) {
                Ok(desc) => out.push(desc),
                Err(err) => errors.push(format!("node_path={path:?}: {err}")),
            }
        }
    }
}

fn convert_node_desc(
    node: &RsxNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    match node {
        RsxNode::Component(_) => {
            Err("Component node must be resolved by `render_root` before conversion".to_string())
        }
        RsxNode::Provider(_) => {
            Err("Provider node must be unwrapped before conversion".to_string())
        }
        RsxNode::ErrorBoundary(_) => {
            Err("ErrorBoundary node must be unwrapped before conversion".to_string())
        }
        RsxNode::Text(text) => Ok(ElementDescriptor::leaf(convert_text_leaf(
            text,
            path,
            global_path.as_ref(),
            style_cascade,
        ))),
        RsxNode::Fragment(_) => Err("fragment must be flattened before conversion".to_string()),
        RsxNode::Element(el) => {
            // Phase 6b: host-owned dispatch. Each tag's
            // `host_builder` fn pointer (carried by the descriptor)
            // builds the full ElementDescriptor — children, side
            // slots, the lot. Adapter no longer enumerates host types.
            let descriptor = el
                .tag_descriptor
                .ok_or_else(|| format!("element `{}` missing tag descriptor", el.tag))?;
            let builder = descriptor
                .host_builder
                .ok_or_else(|| format!("tag `{}` missing host_builder", descriptor.type_name))?;
            let ctx = crate::view::host_element::BuildCtx {
                global_path,
                inherited: style_cascade.clone(),
            };
            let (node_ref, interaction, stripped) = split_engine_props(el)?;
            let host_node = stripped.as_ref().unwrap_or(el);
            let any = builder(host_node, path, &ctx as &dyn std::any::Any)?;
            let boxed: Box<crate::view::host_element::HostElementDescBox> =
                any.downcast().map_err(|_| {
                    format!(
                        "host builder for `{}` returned wrong type",
                        descriptor.type_name
                    )
                })?;
            let mut desc = boxed.0;
            desc.node_ref = node_ref;
            desc.interaction = interaction;
            Ok(desc)
        }
    }
}

/// Decode engine properties once and keep host builders unaware of them.
fn split_engine_props(
    el: &RsxElementNode,
) -> Result<
    (
        Option<crate::ui::NodeRef>,
        crate::view::node_arena::InteractionProperties,
        Option<RsxElementNode>,
    ),
    String,
> {
    use crate::view::node_arena::{
        InteractionProperties, NODE_REF_PROP, is_interaction_prop, node_ref_from_prop,
    };
    let mut node_ref = None;
    let mut interaction = InteractionProperties::default();
    let mut has_engine_props = false;
    for (name, value) in el.props.iter() {
        if *name == NODE_REF_PROP {
            node_ref = Some(node_ref_from_prop(value)?);
        } else if is_interaction_prop(name) {
            interaction.apply(name, Some(value))?;
        } else {
            continue;
        }
        has_engine_props = true;
    }
    let stripped = has_engine_props.then(|| {
        let mut stripped = el.clone();
        stripped
            .props
            .retain(|(name, _)| *name != NODE_REF_PROP && !is_interaction_prop(name));
        stripped
    });
    Ok((node_ref, interaction, stripped))
}

pub(crate) fn convert_container_element_desc(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<ElementDescriptor, String> {
    let (element, child_style_cascade) =
        build_container_element_shell(node, path, global_path.as_ref(), style_cascade)?;
    let children =
        element.build_children(node, path, global_path.as_ref(), &child_style_cascade)?;
    Ok(ElementDescriptor {
        element,
        children,
        side_slots: Vec::new(),
        node_ref: None,
        interaction: Default::default(),
    })
}

/// 軌 1 #14 Phase 5: standard "walk `node.children`, flatten fragments,
/// recurse via `convert_node_desc`" loop. The default
/// `ElementTrait::build_children` calls this; hosts whose child shape
/// matches the standard pattern (Element, TextAreaProjectionSegment)
/// don't override.
pub(crate) fn walk_children_descriptors(
    node: &RsxElementNode,
    path: &[u64],
    global_path: Option<&GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
) -> Result<Vec<ElementDescriptor>, String> {
    let mut children: Vec<ElementDescriptor> = Vec::new();
    let mut child_path = Vec::with_capacity(path.len().saturating_add(1));
    child_path.extend_from_slice(path);
    let current_global_path = global_node_path_of(&node.identity, global_path);
    let mut ordinals = FxHashMap::<&'static str, usize>::default();
    for child in &node.children {
        let ordinal = next_identity_ordinal(&mut ordinals, child.identity());
        let token = child_identity_token(child, ordinal);
        child_path.push(token);
        let child_global_path = child_global_node_path(current_global_path.as_ref(), child, token);
        append_child_nodes_flattening_fragments_desc(
            child,
            &child_path,
            child_global_path,
            style_cascade,
            &mut children,
        )?;
        child_path.pop();
    }
    Ok(children)
}

fn append_child_nodes_flattening_fragments_desc(
    node: &RsxNode,
    path: &[u64],
    global_path: Option<GlobalNodePath>,
    style_cascade: &StyleCascadeContext,
    out: &mut Vec<ElementDescriptor>,
) -> Result<(), String> {
    match node {
        RsxNode::Fragment(fragment) => {
            let mut child_path = Vec::with_capacity(path.len().saturating_add(1));
            child_path.extend_from_slice(path);
            let current_global_path = current_global_node_path(node, global_path.as_ref());
            let mut ordinals = FxHashMap::<&'static str, usize>::default();
            for child in &fragment.children {
                let ordinal = next_identity_ordinal(&mut ordinals, child.identity());
                let token = child_identity_token(child, ordinal);
                child_path.push(token);
                let child_global_path =
                    child_global_node_path(current_global_path.as_ref(), child, token);
                append_child_nodes_flattening_fragments_desc(
                    child,
                    &child_path,
                    child_global_path,
                    style_cascade,
                    out,
                )?;
                child_path.pop();
            }
            Ok(())
        }
        _ => {
            out.push(convert_node_desc(node, path, global_path, style_cascade)?);
            Ok(())
        }
    }
}
