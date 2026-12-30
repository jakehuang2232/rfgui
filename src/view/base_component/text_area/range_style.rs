//! The ranges of `on_render` of which only the text has a look of its own. Such
//! a range is laid out and drawn as other text of the text area is.

use std::rc::Rc;

use crate::style::{PropertyId, Style};
use crate::ui::PropValue;
use crate::view::base_component::{Text, inline_ifc_style_from_text_metadata};
use crate::view::inline_formatting_context::InlineIfcStyle;
use crate::view::renderer_adapter::StyleCascadeContext;

pub(super) type TextStyle = Rc<InlineIfcStyle>;

/// Styles are looked up among as many. Most handlers use a few over and over,
/// and one that does not must not have each compared with all before it.
const RECENT: usize = 16;

pub(super) struct RangeStyles {
    inherited: StyleCascadeContext,
    recent: Vec<(Rc<Style>, TextStyle)>,
}

impl RangeStyles {
    pub(super) fn new(inherited: &Style, viewport_width: f32, viewport_height: f32) -> Self {
        Self {
            inherited: StyleCascadeContext::from_viewport_style(
                inherited,
                viewport_width,
                viewport_height,
            ),
            recent: Vec::new(),
        }
    }

    /// The style of the text in a range with `props`, or `None` if it needs a
    /// box: for a look or a size of that, to change by itself, or to tell the
    /// pointer from the text around it.
    pub(super) fn of_text(&mut self, props: &[(&'static str, PropValue)]) -> Option<TextStyle> {
        let [("style", PropValue::Style(style))] = props else {
            return None;
        };
        let style = &style.lowered;
        let known = self.recent.iter().rev().find(|(known, _)| known == style);
        if let Some((_, text)) = known {
            return Some(text.clone());
        }
        if !is_of_text_only(style) {
            return None;
        }
        // As the text in a box with this style has it.
        let mut inherited = self.inherited.clone();
        inherited.merge_style(style, false);
        let mut text = Text::from_content_with_id(0, "");
        text.apply_inherited(&inherited);
        let text = Rc::new(InlineIfcStyle {
            brush: text.drawn_color().to_rgba_u8(),
            ..inline_ifc_style_from_text_metadata(text.inline_ifc_text_style_metadata())
        });
        if self.recent.len() == RECENT {
            self.recent.remove(0);
        }
        self.recent.push((style.clone(), text.clone()));
        Some(text)
    }
}

fn is_of_text_only(style: &Style) -> bool {
    style.hover().is_none()
        && style.selection().is_none()
        && style.declarations().iter().all(|declaration| {
            matches!(
                declaration.property,
                PropertyId::Color
                    | PropertyId::FontFamily
                    | PropertyId::FontSize
                    | PropertyId::FontWeight
                    | PropertyId::FontVariant
                    | PropertyId::LineHeight
            )
        })
}
