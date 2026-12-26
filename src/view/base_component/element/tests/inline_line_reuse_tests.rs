//! An auto-sized inline root is tried at one width and settled at another.
//! Keeping the line it was tried with must give what laying it out at the
//! final width gives.

use super::*;
use crate::view::base_component::{
    reset_layout_place_profile, set_layout_place_profile_enabled, take_layout_place_profile,
};
use crate::view::test_support::get_element_mut;

type Child = fn(&mut NodeArena, NodeKey);

fn text(arena: &mut NodeArena, parent: NodeKey, content: &str) {
    commit_child(arena, parent, Box::new(Text::from_content(content)));
}

fn boxed(arena: &mut NodeArena, parent: NodeKey) {
    commit_child(arena, parent, Box::new(Element::new(0.0, 0.0, 30.0, 12.0)));
}

/// A span with room around a text.
fn span(arena: &mut NodeArena, parent: NodeKey) {
    let mut span = Element::new(0.0, 0.0, 0.0, 0.0);
    let mut style = Style::new();
    style.insert(PropertyId::Layout, ParsedValue::Layout(Layout::Inline));
    style.insert(PropertyId::Width, ParsedValue::Auto);
    style.insert(PropertyId::Height, ParsedValue::Auto);
    style.insert(
        PropertyId::PaddingLeft,
        ParsedValue::Length(Length::px(6.0)),
    );
    span.apply_style(style);
    let span = commit_child(arena, parent, Box::new(span));
    text(arena, span, "in a span");
}

const CASES: [(&str, &[Child]); 10] = [
    ("nothing", &[]),
    ("text", &[|a, p| text(a, p, "Running")]),
    (
        "long text",
        &[|a, p| text(a, p, "words that wrap somewhere")],
    ),
    ("trailing space", &[|a, p| text(a, p, "ends in space  ")]),
    ("right to left", &[|a, p| text(a, p, "שלום עולם")]),
    ("line break", &[|a, p| text(a, p, "one\ntwo")]),
    ("empty text", &[|a, p| text(a, p, ""), boxed]),
    // As wide as the room of its line, for lack of a width of its own.
    ("no width", &[|a, p| text(a, p, "\u{200b}")]),
    ("box", &[boxed]),
    ("mixed", &[|a, p| text(a, p, "before "), boxed, span]),
];

fn commit(children: &[Child]) -> (NodeArena, NodeKey) {
    commit_styled(children, Style::new())
}

fn commit_styled(children: &[Child], mut style: Style) -> (NodeArena, NodeKey) {
    let mut arena = new_test_arena();
    let mut root = Element::new(0.0, 0.0, 0.0, 0.0);
    style.insert(PropertyId::Layout, ParsedValue::Layout(Layout::Inline));
    style.insert(PropertyId::Width, ParsedValue::Auto);
    style.insert(PropertyId::Height, ParsedValue::Auto);
    root.apply_style(style);
    let root = commit_element(&mut arena, Box::new(root));
    for child in children {
        child(&mut arena, root);
    }
    (arena, root)
}

fn constraints(width: f32) -> LayoutConstraints {
    LayoutConstraints {
        max_width: width,
        max_height: 200.0,
        viewport_width: 800.0,
        viewport_height: 600.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(200.0),
    }
}

fn one_line_with_ellipsis() -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::TextWrap,
        ParsedValue::TextWrap(crate::style::TextWrap::NoWrap),
    );
    style.set_font_variant(crate::style::FontVariant::new().ellipsis());
    style
}

/// Measures at `widths` in turn and places at the last.
fn lay_out(arena: &mut NodeArena, root: NodeKey, widths: &[f32]) {
    let (&last, tried) = widths.split_last().unwrap();
    for &width in tried {
        arena.refresh_subtree_dirty_cache(root);
        arena.with_element_taken(root, |root, arena| root.measure(constraints(width), arena));
    }
    let placement = LayoutPlacement {
        parent_x: 3.0,
        parent_y: 5.0,
        visual_offset_x: 0.0,
        visual_offset_y: 0.0,
        available_width: last,
        available_height: 200.0,
        viewport_width: 800.0,
        viewport_height: 600.0,
        percent_base_width: Some(400.0),
        percent_base_height: Some(200.0),
    };
    measure_and_place(arena, root, constraints(last), placement);
}

/// Where everything under `key` is, and the glyphs of its texts.
fn describe(arena: &NodeArena, key: NodeKey, out: &mut Vec<String>) {
    {
        let node = arena.get(key).unwrap();
        let shown = node.element.box_model_snapshot();
        out.push(format!(
            "{:?}",
            (shown.x, shown.y, shown.width, shown.height)
        ));
        if let Some(text) = node.element.as_any().downcast_ref::<Text>() {
            out.push(text.inline_ifc_owned_geometry_for_test());
        }
    }
    for child in arena.children_of(key) {
        describe(arena, child, out);
    }
}

fn described(arena: &NodeArena, root: NodeKey) -> Vec<String> {
    let mut out = Vec::new();
    describe(arena, root, &mut out);
    out
}

#[test]
fn a_kept_line_is_as_if_laid_out_at_the_final_width() {
    let widths = [400.0, 171.0, 110.0, 64.0, 57.0, 41.0, 31.0, 12.0];
    let mut kept = 0;
    let styles = [Style::new(), one_line_with_ellipsis()];
    let cases = (styles.iter()).flat_map(|style| CASES.map(|(name, it)| (name, it, style)));
    for (name, children, style) in cases {
        let commit = |children| commit_styled(children, style.clone());
        for tried in widths {
            for last in widths {
                let (mut fresh, fresh_root) = commit(children);
                lay_out(&mut fresh, fresh_root, &[last]);
                let (mut again, root) = commit(children);
                set_layout_place_profile_enabled(true);
                reset_layout_place_profile();
                lay_out(&mut again, root, &[tried, last]);
                let profile = take_layout_place_profile();
                set_layout_place_profile_enabled(false);
                kept += usize::from(tried != last && profile.ifc_candidate_calls == 1);
                let expected = described(&fresh, fresh_root);
                assert_eq!(
                    described(&again, root),
                    expected,
                    "{name}: {tried} then {last}"
                );
                // The next frame tries and settles an installed root.
                get_element_mut::<Element>(&again, root).mark_layout_dirty();
                lay_out(&mut again, root, &[tried, last]);
                assert_eq!(
                    described(&again, root),
                    expected,
                    "{name}: {tried} then {last}, again"
                );
            }
        }
    }
    assert!(kept > 0);
}

#[test]
fn a_kept_line_is_dropped_with_what_it_shows() {
    let (mut fresh, fresh_root) = commit(&[|a, p| text(a, p, "Stopped now")]);
    lay_out(&mut fresh, fresh_root, &[171.0]);
    for was_placed in [false, true] {
        let (mut arena, root) = commit(&[|a, p| text(a, p, "Running")]);
        if was_placed {
            lay_out(&mut arena, root, &[400.0, 171.0]);
        } else {
            arena.with_element_taken(root, |root, arena| root.measure(constraints(400.0), arena));
        }
        let child = arena.children_of(root)[0];
        get_element_mut::<Text>(&arena, child).set_text("Stopped now");
        lay_out(&mut arena, root, &[171.0]);
        assert_eq!(described(&arena, root), described(&fresh, fresh_root));
    }
}
