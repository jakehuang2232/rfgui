use super::*;

/// A `style` update that changes a text-cascading decl (here
/// `font_size`) on an Element with a Text child must fall back to
/// the full-rebuild path — the incremental setter doesn't recascade
/// descendants, so letting it commit would diverge from cold-path
/// behaviour. We assert the boundary by checking the Text child's
/// resolved font_size after the re-render: only the full rebuild
/// path walks the convert pipeline, which re-resolves Text fonts
/// against the new inherited cascade.
/// 軌 A #7: a text-cascading style change on an Element ancestor
/// now commits incrementally — the apply side calls
/// `recascade_text_subtree`, which walks Text/TextArea descendants
/// and re-applies ancestor-derived props via `apply_inherited`
/// (explicit-flag gated). Parent NodeKey survives and the Text
/// child's `font_size` matches the cold-path cascade.
#[test]
fn incremental_commit_applies_text_cascading_style_change_recascades_descendants() {
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    let parent_20 = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 20.0f32,
        }}>
            <HostText>"hi"</HostText>
        </HostElement>
    };
    let parent_30 = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 30.0f32,
        }}>
            <HostText>"hi"</HostText>
        </HostElement>
    };

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport.render_rsx(&parent_20).expect("cold render");
    let original_parent_key = viewport.scene.ui_root_keys[0];
    let original_text_key = viewport.scene.node_arena.children_of(original_parent_key)[0];

    viewport
        .render_rsx(&parent_30)
        .expect("cascading style change must commit incrementally");

    // NodeKeys stable — no fallback full rebuild fired.
    assert_eq!(viewport.scene.ui_root_keys, vec![original_parent_key]);
    let arena = &viewport.scene.node_arena;
    let children = arena.children_of(original_parent_key);
    assert_eq!(children, vec![original_text_key]);
    let text = arena
        .get(original_text_key)
        .unwrap()
        .element
        .as_any()
        .downcast_ref::<TextHost>()
        .unwrap()
        .font_size();
    assert!(
        (text - 30.0).abs() < 1e-4,
        "recascade_text_subtree must flow new parent font_size into Text; got {}",
        text
    );
}

/// 軌 A #7: explicit-prop tracking preserves author overrides.
/// A Text child whose style sets `font_size: 14` must NOT be clobbered
/// when the ancestor's cascading font_size changes.
#[test]
fn incremental_commit_recascade_preserves_explicit_text_font_size() {
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    let parent_20_explicit_14 = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 20.0f32,
        }}>
            <HostText style={{ font_size: 14.0f32 }}>"hi"</HostText>
        </HostElement>
    };
    let parent_30_explicit_14 = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 30.0f32,
        }}>
            <HostText style={{ font_size: 14.0f32 }}>"hi"</HostText>
        </HostElement>
    };

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport
        .render_rsx(&parent_20_explicit_14)
        .expect("cold render");
    let parent_key = viewport.scene.ui_root_keys[0];
    let text_key = viewport.scene.node_arena.children_of(parent_key)[0];

    viewport
        .render_rsx(&parent_30_explicit_14)
        .expect("cascade change must commit incrementally");

    assert_eq!(viewport.scene.ui_root_keys, vec![parent_key]);
    let arena = &viewport.scene.node_arena;
    let text = arena
        .get(text_key)
        .unwrap()
        .element
        .as_any()
        .downcast_ref::<TextHost>()
        .unwrap()
        .font_size();
    assert!(
        (text - 14.0).abs() < 1e-4,
        "style font_size 14 must survive ancestor cascade change; got {}",
        text
    );
}

#[test]
fn incremental_commit_vertical_align_keeps_fragmentable_badge_text_aligned() {
    use crate::view::base_component::Text as TextHost;

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport
        .render_rsx(&inline_badge_vertical_align_tree(VerticalAlign::Baseline))
        .expect("cold render");
    run_layout_for_test(&mut viewport, 960.0, 240.0);

    let root_key = viewport.scene.ui_root_keys[0];
    let children = viewport.scene.node_arena.children_of(root_key);
    let lead_key = children[0];
    let badge_key = children[1];
    let badge_text_key = viewport.scene.node_arena.children_of(badge_key)[0];

    viewport
        .render_rsx(&inline_badge_vertical_align_tree(VerticalAlign::Middle))
        .expect("vertical-align change should render");
    run_layout_for_test(&mut viewport, 960.0, 240.0);

    assert_eq!(viewport.scene.ui_root_keys, vec![root_key]);
    assert_eq!(
        viewport.scene.node_arena.children_of(root_key)[1],
        badge_key
    );

    let lead_y = viewport
        .scene
        .node_arena
        .get(lead_key)
        .expect("lead text")
        .element
        .as_any()
        .downcast_ref::<TextHost>()
        .expect("lead text")
        .inline_fragment_positions()[0]
        .1
        .y;
    let badge_y = viewport
        .scene
        .node_arena
        .get(badge_text_key)
        .expect("badge text")
        .element
        .as_any()
        .downcast_ref::<TextHost>()
        .expect("badge text")
        .inline_fragment_positions()[0]
        .1
        .y;
    assert!(
        (lead_y - badge_y).abs() < 0.5,
        "fragmentable badge text must track sibling inline text after incremental vertical-align update: lead_y={lead_y}, badge_y={badge_y}"
    );
}

#[test]
fn incremental_commit_recascade_updates_text_area_inherited_vertical_align() {
    use crate::view::TextArea as HostTextArea;
    use crate::view::base_component::TextArea as TextAreaHost;

    fn tree(vertical_align: VerticalAlign) -> RsxNode {
        rsx! {
            <HostElement style={{
                width: Length::px(240.0),
                height: Length::px(120.0),
                vertical_align: vertical_align,
            }}>
                <HostTextArea content={"abc".to_string()} />
            </HostElement>
        }
    }

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport
        .render_rsx(&tree(VerticalAlign::Middle))
        .expect("cold render");
    let root_key = viewport.scene.ui_root_keys[0];
    let text_area_key = viewport.scene.node_arena.children_of(root_key)[0];

    viewport
        .render_rsx(&tree(VerticalAlign::Bottom))
        .expect("parent vertical-align update should commit incrementally");

    assert_eq!(viewport.scene.ui_root_keys, vec![root_key]);
    let text_area_node = viewport
        .scene
        .node_arena
        .get(text_area_key)
        .expect("TextArea node");
    let text_area = text_area_node
        .element
        .as_any()
        .downcast_ref::<TextAreaHost>()
        .expect("TextArea host");
    assert_eq!(
        text_area.vertical_align,
        VerticalAlign::Bottom,
        "TextArea without its own style must follow parent inherited vertical_align updates",
    );
}

#[test]
fn incremental_commit_recascade_updates_text_area_inherited_line_height() {
    use crate::view::TextArea as HostTextArea;
    use crate::view::base_component::TextArea as TextAreaHost;

    fn tree(line_height: f32) -> RsxNode {
        rsx! {
            <HostElement style={{
                width: Length::px(240.0),
                height: Length::px(120.0),
                line_height: line_height,
            }}>
                <HostTextArea content={"abc".to_string()} />
            </HostElement>
        }
    }

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport.render_rsx(&tree(1.1)).expect("cold render");
    run_layout_for_test(&mut viewport, 240.0, 120.0);
    let root_key = viewport.scene.ui_root_keys[0];
    let text_area_key = viewport.scene.node_arena.children_of(root_key)[0];

    viewport
        .render_rsx(&tree(1.8))
        .expect("parent line-height update should commit incrementally");
    run_layout_for_test(&mut viewport, 240.0, 120.0);

    assert_eq!(viewport.scene.ui_root_keys, vec![root_key]);
    let text_area_node = viewport
        .scene
        .node_arena
        .get(text_area_key)
        .expect("TextArea node");
    let text_area = text_area_node
        .element
        .as_any()
        .downcast_ref::<TextAreaHost>()
        .expect("TextArea host");
    assert!(
        (text_area.line_height - 1.8).abs() < 1e-4,
        "TextArea without its own style must follow parent inherited line_height updates, got {}",
        text_area.line_height,
    );
    let line = text_area.rects_of_text(&viewport.scene.node_arena, "abc")[0];
    assert_eq!(
        line.height,
        text_area.font_size * 1.8,
        "the text must be laid out with the updated line_height"
    );
}

/// Conversely, a cascading style change on a *leaf* Element (no
/// descendants) has no one to recascade into, so it may commit
/// incrementally — NodeKey survives.
#[test]
fn incremental_commit_applies_text_cascading_style_change_on_leaf() {
    let first = rsx! {
        <HostElement style={{
            width: Length::px(120.0),
            height: Length::px(40.0),
            font_size: 20.0f32,
        }} />
    };
    let second = rsx! {
        <HostElement style={{
            width: Length::px(120.0),
            height: Length::px(40.0),
            font_size: 30.0f32,
        }} />
    };

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport.render_rsx(&first).expect("cold render");
    assert_eq!(viewport.scene.ui_root_keys.len(), 1);
    let original_key = viewport.scene.ui_root_keys[0];

    viewport
        .render_rsx(&second)
        .expect("cascading style change on leaf must commit incrementally");

    assert_eq!(
        viewport.scene.ui_root_keys,
        vec![original_key],
        "no descendants → no recascade risk → NodeKey preserved",
    );
}

// ---------------------------------------------------------------------------
// M6: cascade reconstruction for InsertChild
// ---------------------------------------------------------------------------

/// M6 cascade: an incremental InsertChild under a parent that
/// authored `style={{ font_size: 22 }}` must build the new Text child
/// with `font_size == 22`, matching what the cold-path converter
/// would do via `StyleCascadeContext::merge_style`. M5.0 previously
/// shipped with the viewport root style as the approximation, which
/// would have resolved to the default 16.0.
#[test]
fn incremental_commit_insert_child_inherits_parent_font_size_from_cascade() {
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    // Parent Element authors a font-cascading style. Children inherit
    // font_size 22 through the cascade.
    let parent_with_no_text = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 22.0f32,
        }} />
    };
    let parent_with_text = rsx! {
        <HostElement style={{
            width: Length::px(200.0),
            height: Length::px(80.0),
            font_size: 22.0f32,
        }}>
            <HostText>"hi"</HostText>
        </HostElement>
    };

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);

    viewport
        .render_rsx(&parent_with_no_text)
        .expect("cold render");
    assert_eq!(viewport.scene.ui_root_keys.len(), 1);
    let parent_key = viewport.scene.ui_root_keys[0];

    viewport
        .render_rsx(&parent_with_text)
        .expect("InsertChild with cascade must commit incrementally");

    // Parent identity survives and the Text child is parented to it.
    assert_eq!(viewport.scene.ui_root_keys, vec![parent_key]);
    let arena = &viewport.scene.node_arena;
    let children = arena.children_of(parent_key);
    assert_eq!(children.len(), 1, "Text child should be inserted");
    let text_node = arena.get(children[0]).expect("text child node");
    let text = text_node
        .element
        .as_any()
        .downcast_ref::<TextHost>()
        .expect("Text host");
    assert!(
        (text.font_size() - 22.0).abs() < 1e-4,
        "incremental InsertChild must inherit parent font_size 22.0 via cascade, got {}",
        text.font_size(),
    );
}

// ---------------------------------------------------------------------------
// 軌 1 #2 / #3 / #4: context-free setter surface, slot hot-swap, source
// ---------------------------------------------------------------------------

/// An `em` font size in an updated Text style resolves against the
/// parent's font size on the arena, as the first build does.
#[test]
fn incremental_commit_resolves_em_font_size_via_inherited_cascade() {
    use crate::style::FontSize;
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    let tree = |font_size: FontSize| {
        rsx! {
            <HostElement style={{
                width: Length::px(200.0),
                height: Length::px(80.0),
                font_size: 20.0f32,
            }}>
                <HostText style={{ font_size: font_size }}>"hi"</HostText>
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport
        .render_rsx(&tree(FontSize::px(14.0)))
        .expect("cold render");
    let parent_key = viewport.scene.ui_root_keys[0];
    let text_key = viewport.scene.node_arena.children_of(parent_key)[0];

    viewport
        .render_rsx(&tree(FontSize::em(2.0)))
        .expect("font-size update must commit incrementally");

    assert_eq!(
        viewport.scene.node_arena.children_of(parent_key),
        vec![text_key]
    );
    let text =
        crate::view::test_support::get_element::<TextHost>(&viewport.scene.node_arena, text_key);
    assert!(
        (text.font_size() - 40.0).abs() < 1e-4,
        "Em(2.0) × parent 20px = 40px; got {}",
        text.font_size(),
    );
}

/// A re-render rebuilds every `style` object, but an Element child whose
/// style value is unchanged receives no patch. Its inherited base layers
/// (cursor, text wrap, line height) must still follow the ancestor through
/// the recascade walk rather than through a redundant style re-application.
#[test]
fn incremental_commit_recascades_element_child_with_unchanged_style() {
    use crate::style::TextWrap;
    use crate::view::base_component::Element as ElementHost;

    fn tree(cursor: Cursor, text_wrap: TextWrap, line_height: f32) -> RsxNode {
        rsx! {
            <HostElement style={{
                width: Length::px(240.0),
                height: Length::px(120.0),
                cursor: cursor,
                text_wrap: text_wrap,
                line_height: line_height,
            }}>
                <HostElement style={{ width: Length::px(100.0), height: Length::px(20.0) }} />
            </HostElement>
        }
    }

    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport
        .render_rsx(&tree(Cursor::Default, TextWrap::Wrap, 1.1))
        .expect("cold render");
    let root_key = viewport.scene.ui_root_keys[0];
    let child_key = viewport.scene.node_arena.children_of(root_key)[0];

    viewport
        .render_rsx(&tree(Cursor::Pointer, TextWrap::NoWrap, 1.8))
        .expect("parent cascade update should commit incrementally");

    assert_eq!(viewport.scene.ui_root_keys, vec![root_key]);
    assert_eq!(
        viewport.scene.node_arena.children_of(root_key),
        vec![child_key]
    );
    let node = viewport.scene.node_arena.get(child_key).expect("child");
    let style = node
        .element
        .as_any()
        .downcast_ref::<ElementHost>()
        .expect("Element host")
        .computed_style();
    assert_eq!(style.cursor, Cursor::Pointer);
    assert_eq!(style.text_wrap, TextWrap::NoWrap);
    assert_eq!(style.line_height, 1.8);
}

/// Each Element on the way down adds its own values for its children only.
#[test]
fn incremental_commit_recascades_through_an_element_with_values_of_its_own() {
    use crate::style::{Color, ColorLike, FontSize};
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    let own = Color::rgb(10, 20, 30);
    let tree = |font_size: f32, color: Color| {
        rsx! {
            <HostElement style={{ font_size: font_size, color: color }}>
                <HostElement style={{ font_size: FontSize::em(2.0), color: own }}>
                    <HostText>"inside"</HostText>
                </HostElement>
                <HostText>"after"</HostText>
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport
        .render_rsx(&tree(10.0, Color::rgb(200, 0, 0)))
        .expect("cold render");
    let root_key = viewport.scene.ui_root_keys[0];
    let changed = Color::rgb(0, 200, 0);
    viewport
        .render_rsx(&tree(15.0, changed))
        .expect("cascade change must commit incrementally");
    run_layout_for_test(&mut viewport, 960.0, 240.0);

    assert_eq!(viewport.scene.ui_root_keys, vec![root_key]);
    let arena = &viewport.scene.node_arena;
    let children = arena.children_of(root_key);
    let inherited = |key| {
        let text = crate::view::test_support::get_element::<TextHost>(arena, key);
        let op = text.recorded_op_for_test().expect("placed text");
        (text.font_size(), op.params.fragments[0].color)
    };
    assert_eq!(
        inherited(arena.children_of(children[0])[0]),
        (30.0, own.to_rgba_f32())
    );
    assert_eq!(inherited(children[1]), (15.0, changed.to_rgba_f32()));
}

/// A hovered element passes on its hover style, so new values there reach
/// its descendants too.
#[test]
fn incremental_commit_recascades_the_hover_style_of_a_hovered_element() {
    use crate::style::{Color, ColorLike};
    use crate::view::Text as HostText;
    use crate::view::base_component::Text as TextHost;

    let tree = |hover_color: Color| {
        rsx! {
            <HostElement style={{ hover: { color: hover_color } }}>
                <HostText>"text"</HostText>
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    viewport
        .render_rsx(&tree(Color::rgb(200, 0, 0)))
        .expect("cold render");
    let root_key = viewport.scene.ui_root_keys[0];
    viewport
        .scene
        .node_arena
        .with_element_taken(root_key, |element, _| element.set_hovered(true));
    let changed = Color::rgb(0, 200, 0);
    viewport
        .render_rsx(&tree(changed))
        .expect("hover style change must commit incrementally");
    run_layout_for_test(&mut viewport, 960.0, 240.0);

    let arena = &viewport.scene.node_arena;
    let text_key = arena.children_of(root_key)[0];
    let text = crate::view::test_support::get_element::<TextHost>(arena, text_key);
    let op = text.recorded_op_for_test().expect("placed text");
    assert_eq!(op.params.fragments[0].color, changed.to_rgba_f32());
}

/// A scroll container has no text color of its own to draw with, yet its
/// scrollbars follow the one it would pass on, unless a theme is set.
#[test]
fn scrollbars_follow_the_text_color_unless_a_theme_is_set() {
    use crate::style::{ScrollDirection, ScrollbarTheme};
    use crate::view::base_component::{DirtyFlags, Element as ElementHost, ElementTrait};

    let tree = |color: &'static str, theme: ScrollbarTheme| {
        rsx! {
            <HostElement style={{ color: Color::hex(color), scrollbar_theme: theme }}>
                <HostElement style={{ scroll_direction: ScrollDirection::Vertical }} />
                <HostElement style={{
                    scroll_direction: ScrollDirection::Vertical,
                    color: Color::hex("#ffffff"),
                }} />
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    viewport.set_use_incremental_commit(true);
    let mut before = None;
    for (color, theme, is_light) in [
        ("#111111", ScrollbarTheme::Auto, [false, true]),
        ("#222222", ScrollbarTheme::Auto, [false, true]),
        ("#eeeeee", ScrollbarTheme::Auto, [true, true]),
        ("#eeeeee", ScrollbarTheme::Light, [false, false]),
        ("#111111", ScrollbarTheme::Dark, [true, true]),
        ("#111111", ScrollbarTheme::Auto, [false, true]),
    ] {
        viewport.render_rsx(&tree(color, theme)).expect("commit");
        let arena = &viewport.scene.node_arena;
        let children = arena.children_of(viewport.scene.ui_root_keys[0]);
        for (index, &child) in children.iter().enumerate() {
            let mut node = arena.get_mut(child).expect("child");
            let element = node.element.as_any_mut();
            let element = element.downcast_mut::<ElementHost>().expect("Element");
            let case = format!("child {index}, text {color}, {theme:?}");
            assert_eq!(element.has_light_scrollbar(), is_light[index], "{case}");
            if let Some(before) = before.replace(is_light).filter(|_| index == 0) {
                let repaints = element.local_dirty_flags().intersects(DirtyFlags::PAINT);
                assert_eq!(repaints, before[0] != is_light[0], "{case}");
            }
            element.clear_local_dirty_flags(DirtyFlags::ALL);
        }
    }
}

/// What every node in the tree draws text with, or passes on.
fn inherited_values(viewport: &Viewport) -> Vec<String> {
    use crate::view::base_component::{
        Element as ElementHost, EventTarget, Text as TextHost, TextArea as TextAreaHost,
    };

    fn collect(
        arena: &crate::view::node_arena::NodeArena,
        key: crate::view::node_arena::NodeKey,
        out: &mut Vec<String>,
    ) {
        let node = arena.get(key).expect("node");
        let host = node.element.as_any();
        if let Some(text) = host.downcast_ref::<TextHost>() {
            let color = text
                .recorded_op_for_test()
                .map(|op| op.params.fragments[0].color);
            let style = text.inline_ifc_text_style_metadata();
            out.push(format!(
                "{color:?} {style:?} {:?} {:?}",
                text.cursor(),
                text.text_wrap()
            ));
        } else if let Some(area) = host.downcast_ref::<TextAreaHost>() {
            out.push(format!(
                "{:?} {:?} {} {} {:?} {} {:?} {:?}",
                node.element.measured_size(),
                area.color,
                area.font_size,
                area.font_weight,
                area.font_variant,
                area.line_height,
                area.font_families,
                area.vertical_align,
            ));
        } else if let Some(element) = host.downcast_ref::<ElementHost>() {
            let style = element.computed_style();
            out.push(format!(
                "{:?} {} {:?} {:?} {:?} {:?}",
                style.cursor,
                style.line_height,
                style.vertical_align,
                style.text_wrap,
                style.font_variant,
                style.scrollbar_theme,
            ));
        }
        drop(node);
        for child in arena.children_of(key) {
            collect(arena, child, out);
        }
    }

    let mut out = Vec::new();
    for &root in &viewport.scene.ui_root_keys {
        collect(&viewport.scene.node_arena, root, &mut out);
    }
    out
}

/// Nodes inherit what an update gives to their ancestors, as if everything were
/// built anew: those that come with the same update, and those that stay, also
/// with a font size of their own that counts from the inherited one.
#[test]
fn new_and_old_nodes_inherit_the_style_their_ancestors_get() {
    use crate::style::{FontFamily, FontSize, FontVariant, FontWeight, ScrollbarTheme, TextWrap};
    use crate::view::{Text as HostText, TextArea as HostTextArea};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Owner {
        Unstyled,
        Plain,
        Set,
        SetAgain,
    }
    let style = |owner| {
        let (size, color) = match owner {
            Owner::Unstyled => return None,
            Owner::Plain => {
                return Some(crate::view::ElementStylePropSchema {
                    width: Some(Length::px(200.0)),
                    ..Default::default()
                });
            }
            Owner::Set => (20.0, Color::rgb(230, 230, 230)),
            Owner::SetAgain => (30.0, Color::rgb(200, 0, 0)),
        };
        Some(crate::view::ElementStylePropSchema {
            width: Some(Length::px(200.0)),
            color: Some(color.into()),
            font: Some(FontFamily::new([format!("Font {size}")])),
            font_size: Some(FontSize::px(size)),
            font_weight: Some(FontWeight::new(size as u16 * 20)),
            font_variant: Some(FontVariant::new().letter_spacing(size / 10.0)),
            line_height: Some(f64::from(size) / 10.0),
            text_wrap: Some(if size == 20.0 {
                TextWrap::NoWrap
            } else {
                TextWrap::Wrap
            }),
            vertical_align: Some(if size == 20.0 {
                VerticalAlign::Top
            } else {
                VerticalAlign::Bottom
            }),
            cursor: Some(if size == 20.0 {
                Cursor::Pointer
            } else {
                Cursor::Grab
            }),
            scrollbar_theme: Some(if size == 20.0 {
                ScrollbarTheme::Light
            } else {
                ScrollbarTheme::Dark
            }),
            ..Default::default()
        })
    };
    // How many of the children there are, and whether the last is another tag.
    let tree = |owner, shown: usize, replaced: bool| {
        let children = (0..shown)
            .map(|index| match index {
                0 => rsx! { <HostText>"first"</HostText> },
                1 => rsx! { <HostElement><HostText style={{ font_size: FontSize::em(2.0) }}>"nested"</HostText></HostElement> },
                _ if replaced => rsx! { <HostText style={{ font_size: FontSize::em(2.0) }}>"replaced"</HostText> },
                _ => rsx! { <HostTextArea content="area" style={{ font_size: FontSize::percent(150.0) }} /> },
            })
            .collect::<Vec<_>>();
        let inner = rsx! { <HostElement>{children}</HostElement> };
        let owner = style(owner).map_or_else(
            || rsx! { <HostElement /> },
            |style| rsx! { <HostElement style={style} /> },
        );
        owner.with_child(inner)
    };
    let render = |viewport: &mut Viewport, tree: &RsxNode| {
        viewport.render_rsx(tree).expect("render");
        run_layout_for_test(viewport, 300.0, 200.0);
        inherited_values(viewport)
    };

    use Owner::*;
    for (from, to) in [
        (Unstyled, Set),
        (Plain, Set),
        (Set, SetAgain),
        (Set, Plain),
        (Set, Unstyled),
    ] {
        for (before, after, replaced) in [(0, 3, false), (1, 3, false), (3, 3, true), (3, 3, false)]
        {
            let mut viewport = Viewport::without_frames_for_test();
            viewport.set_use_incremental_commit(true);
            render(&mut viewport, &tree(from, before, false));
            let root = viewport.scene.ui_root_keys[0];
            let updated = render(&mut viewport, &tree(to, after, replaced));
            assert_eq!(viewport.scene.ui_root_keys, [root]);

            let mut cold = Viewport::without_frames_for_test();
            let expected = render(&mut cold, &tree(to, after, replaced));
            let case = format!("{from:?} to {to:?}, {before} to {after} children, {replaced}");
            assert_eq!(updated, expected, "{case}");
        }
    }
}

/// What a text area draws in itself inherits from the text area, not from what
/// the text area is in, also once an ancestor changes.
#[test]
fn the_content_of_a_text_area_keeps_the_style_of_the_text_area() {
    use crate::view::TextArea as HostTextArea;

    let boxed = crate::ui::on_text_area_render(|render| {
        render
            .range(0..2)
            .style(crate::style! { padding: Padding::uniform(Length::px(4.0)) });
    });
    let tree = |color: Color, size: f32| {
        rsx! {
            <HostElement style={{ width: Length::px(200.0), color: color, font_size: size }}>
                <HostTextArea
                    content="some text"
                    style={{ color: Color::rgb(0, 128, 0), font_size: 14.0 }}
                    on_render={boxed.clone()}
                />
            </HostElement>
        }
    };
    let mut viewport = Viewport::without_frames_for_test();
    let mut values =
        [(Color::rgb(200, 0, 0), 20.0), (Color::rgb(0, 0, 200), 30.0)].map(|(color, size)| {
            viewport.render_rsx(&tree(color, size)).expect("render");
            run_layout_for_test(&mut viewport, 300.0, 200.0);
            inherited_values(&viewport)
        });
    let [before, after] = &mut values;
    // The box around the text area passes the rest on.
    assert_eq!(before.split_off(1), after.split_off(1));
}

/// Font sizes in `vw` and `vh` follow the size of the viewport, without an
/// update of the tree.
#[test]
fn font_sizes_follow_the_size_of_the_viewport() {
    use crate::style::FontSize;
    use crate::view::{Text as HostText, TextArea as HostTextArea};

    let ranges = crate::ui::on_text_area_render(|render| {
        render
            .range(0..2)
            .style(crate::style! { font_size: FontSize::vw(20.0) });
        render.range(3..5).style(crate::style! {
            font_size: FontSize::vh(20.0),
            padding: Padding::uniform(Length::px(4.0)),
        });
        render.atom(
            6..7,
            rsx! { <HostText style={{ font_size: FontSize::vw(9.0) }}>"atom"</HostText> },
        );
    });
    let tree = rsx! {
        <HostElement style={{ width: Length::px(200.0) }}>
            <HostElement style={{ font_size: FontSize::vw(10.0) }}>
                <HostText>"inherits"</HostText>
                <HostText style={{ font_size: FontSize::em(2.0) }}>"em"</HostText>
                <HostElement style={{ font_size: FontSize::vh(10.0) }}>
                    <HostText>"nested"</HostText>
                </HostElement>
                <HostTextArea content="area" />
            </HostElement>
            <HostText style={{ font_size: FontSize::vw(5.0) }}>"own"</HostText>
            <HostTextArea content="area" style={{ font_size: FontSize::vh(5.0) }} />
            <HostTextArea content="ab cd e" on_render={ranges} />
            <HostText>"fixed"</HostText>
            <HostText style={{ font_size: FontSize::rem(2.0) }}>"root"</HostText>
        </HostElement>
    };
    let render = |viewport: &mut Viewport, (width, height): (u32, u32)| {
        viewport.set_size(width, height);
        viewport.render_rsx(&tree).expect("render");
        run_layout_for_test(viewport, width as f32, height as f32);
        inherited_values(viewport)
    };
    let viewport = |root_size: FontSize| {
        let mut viewport = Viewport::without_frames_for_test();
        viewport.set_style(crate::style! { font_size: root_size });
        viewport
    };

    for root_size in [FontSize::px(16.0), FontSize::vw(4.0)] {
        let mut resized = viewport(root_size);
        let small = render(&mut resized, (300, 200));
        let root = resized.scene.ui_root_keys[0];
        let large = render(&mut resized, (600, 500));
        assert_eq!(resized.scene.ui_root_keys, [root]);
        assert_ne!(small, large);
        assert_eq!(large, render(&mut viewport(root_size), (600, 500)));
        assert_eq!(small, render(&mut resized, (300, 200)));
    }
}
