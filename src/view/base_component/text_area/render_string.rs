//! `TextAreaRenderString` — the argument of a TextArea's `on_render` handler,
//! which tells how parts of the text are shown.
//!
//! There are two kinds of parts. A projection is the text itself with a look
//! of its own: the handler never gets the text to put in, so what is shown is
//! always all of it, char by char. An atom is one object in place of the text.

use std::cell::Cell;
use std::ops::{Bound, Range, RangeBounds};
use std::rc::Rc;

use crate::style::Style;
use crate::ui::{
    ClickHandlerProp, ContextMenuHandlerProp, HostStyleProp, PointerDownHandlerProp,
    PointerEnterHandlerProp, PointerLeaveHandlerProp, PointerMoveHandlerProp, PointerUpHandlerProp,
    PropValue, RsxNode, RsxTagDescriptor,
};

/// A part of the text that is not shown plain.
#[derive(Clone, Debug)]
pub(super) struct RenderPart {
    pub(super) range: Range<usize>,
    pub(super) kind: RenderPartKind,
}

#[derive(Clone, Debug)]
pub(super) enum RenderPartKind {
    /// The text, in an element with these props.
    Projection(Vec<(&'static str, PropValue)>),
    /// This node instead of the text.
    Atom(RsxNode),
}

#[derive(Clone, Debug)]
pub struct TextAreaRenderString {
    content: String,
    char_count: usize,
    /// The char indices of the line breaks.
    line_breaks: Vec<usize>,
    /// In order, and none over another.
    parts: Vec<RenderPart>,
}

impl TextAreaRenderString {
    pub fn new(content: impl Into<String>) -> Self {
        let content = content.into();
        // Counted once: a handler may add a part for every word.
        let mut char_count = 0;
        let mut line_breaks = Vec::new();
        for ch in content.chars() {
            if ch == '\n' {
                line_breaks.push(char_count);
            }
            char_count += 1;
        }
        Self {
            content,
            char_count,
            line_breaks,
            parts: Vec::new(),
        }
    }

    pub fn content(&self) -> &str {
        self.content.as_str()
    }

    pub(super) fn into_parts(self) -> Vec<RenderPart> {
        self.parts
    }

    /// Gives the text of `range` (char indices) a look of its own. It stays
    /// text: the caret goes through it, it is edited as any other, and it
    /// breaks across lines with the text around it, also at the line breaks in
    /// it. Its box then goes on from line to line, as that of one element. As
    /// with any inline element, a width, a height or a layout in its style
    /// makes it one box on a line, with all of its lines in it, and padding
    /// above and below it does not move the lines.
    ///
    /// ```ignore
    /// text.range(0..5).style(style! { background: Color::hex("#ffe08a") });
    /// ```
    ///
    /// A range that is over an earlier range or atom stays plain, with a
    /// warning, and so does one that holds nothing but line breaks. For
    /// something else in place of the text, see [`Self::atom`].
    pub fn range<R>(&mut self, range: R) -> TextAreaProjection<'_>
    where
        R: RangeBounds<usize>,
    {
        let props = self
            .add(range, RenderPartKind::Projection(Vec::new()))
            .and_then(|part| match &mut part.kind {
                RenderPartKind::Projection(props) => Some(props),
                RenderPartKind::Atom(_) => None,
            });
        TextAreaProjection { props }
    }

    /// Shows `node` in place of `range` (char indices), which then counts as
    /// one character: the caret stops before and after it and never inside,
    /// and deleting takes all of it. Copying still gives the text. The range
    /// may hold line breaks: what is before and after it is then on one line.
    ///
    /// `node` may hold host tags only (`Element`, `Text`, ...). The handler
    /// runs during layout, outside any root render, so a user component
    /// (`#[component]`) would never render; the text stays plain then, with a
    /// warning, and also where it is over an earlier range or atom.
    pub fn atom<R>(&mut self, range: R, node: RsxNode)
    where
        R: RangeBounds<usize>,
    {
        self.add(range, RenderPartKind::Atom(node));
    }

    fn add<R>(&mut self, range: R, kind: RenderPartKind) -> Option<&mut RenderPart>
    where
        R: RangeBounds<usize>,
    {
        let range = clamp_char_range(self.char_count, range)?;
        if matches!(kind, RenderPartKind::Projection(_)) {
            let breaks_before = |at: usize| self.line_breaks.partition_point(|&other| other < at);
            if breaks_before(range.end) - breaks_before(range.start) == range.len() {
                return None;
            }
        }
        let index = self
            .parts
            .partition_point(|part| part.range.end <= range.start);
        if let Some(next) = self.parts.get(index)
            && next.range.start < range.end
        {
            warn_overlap(&range, &next.range);
            return None;
        }
        self.parts.insert(index, RenderPart { range, kind });
        self.parts.get_mut(index)
    }
}

/// The look of a part of the text: see [`TextAreaRenderString::range`]. The
/// pointer events are those of the box around it.
pub struct TextAreaProjection<'a> {
    /// `None` when the range stays plain.
    props: Option<&'a mut Vec<(&'static str, PropValue)>>,
}

impl TextAreaProjection<'_> {
    /// The style of the box around the text, which takes over its color and
    /// font. See the `style!` macro.
    pub fn style(self, style: Style) -> Self {
        self.set("style", PropValue::Style(HostStyleProp::element(style)))
    }

    pub fn on_click(self, handler: impl Into<ClickHandlerProp>) -> Self {
        self.set("on_click", PropValue::OnClick(handler.into()))
    }

    pub fn on_context_menu(self, handler: impl Into<ContextMenuHandlerProp>) -> Self {
        self.set("on_context_menu", PropValue::OnContextMenu(handler.into()))
    }

    pub fn on_pointer_down(self, handler: impl Into<PointerDownHandlerProp>) -> Self {
        self.set("on_pointer_down", PropValue::OnPointerDown(handler.into()))
    }

    pub fn on_pointer_up(self, handler: impl Into<PointerUpHandlerProp>) -> Self {
        self.set("on_pointer_up", PropValue::OnPointerUp(handler.into()))
    }

    pub fn on_pointer_move(self, handler: impl Into<PointerMoveHandlerProp>) -> Self {
        self.set("on_pointer_move", PropValue::OnPointerMove(handler.into()))
    }

    pub fn on_pointer_enter(self, handler: impl Into<PointerEnterHandlerProp>) -> Self {
        self.set(
            "on_pointer_enter",
            PropValue::OnPointerEnter(handler.into()),
        )
    }

    pub fn on_pointer_leave(self, handler: impl Into<PointerLeaveHandlerProp>) -> Self {
        self.set(
            "on_pointer_leave",
            PropValue::OnPointerLeave(handler.into()),
        )
    }

    fn set(mut self, key: &'static str, value: PropValue) -> Self {
        if let Some(props) = self.props.as_deref_mut() {
            props.retain(|(set, _)| *set != key);
            props.push((key, value));
        }
        self
    }
}

/// The box of a projection with `text` in it, and nothing else.
pub(super) fn projection_node(props: Vec<(&'static str, PropValue)>, text: String) -> RsxNode {
    let frame = RsxNode::tagged(
        "Element",
        RsxTagDescriptor::for_tag::<crate::view::tags::Element>(),
    );
    props
        .into_iter()
        .fold(frame, |frame, (key, value)| frame.with_prop(key, value))
        .with_child(RsxNode::text(text))
}

impl HostStyleProp {
    fn element(style: Style) -> Self {
        Self {
            schema: std::any::TypeId::of::<crate::view::ElementStylePropSchema>(),
            lowered: Rc::new(style),
        }
    }
}

/// Once, as the handler runs again on every edit.
fn warn_overlap(range: &Range<usize>, earlier: &Range<usize>) {
    thread_local! {
        static WARNED: Cell<bool> = const { Cell::new(false) };
    }
    if !WARNED.replace(true) {
        eprintln!(
            "[warn] TextArea `on_render` left {range:?} plain: it is over {earlier:?}, which \
             was added before it"
        );
    }
}

fn clamp_char_range<R>(len: usize, range: R) -> Option<Range<usize>>
where
    R: RangeBounds<usize>,
{
    let start = match range.start_bound() {
        Bound::Included(value) => *value,
        Bound::Excluded(value) => value.saturating_add(1),
        Bound::Unbounded => 0,
    }
    .min(len);
    let end = match range.end_bound() {
        Bound::Included(value) => value.saturating_add(1),
        Bound::Excluded(value) => *value,
        Bound::Unbounded => len,
    }
    .min(len);
    if start >= end {
        return None;
    }
    Some(start..end)
}
