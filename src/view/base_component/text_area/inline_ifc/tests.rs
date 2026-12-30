use super::*;
use crate::view::base_component::{ElementTrait, Size};
use crate::view::test_support::{commit_element, new_test_arena};

#[test]
fn unified_root_cache_keeps_the_package_out_of_line() {
    assert!(
        std::mem::size_of::<TextAreaUnifiedIfcRootCache>()
            < std::mem::size_of::<TextAreaUnifiedIfcRootPackage>() / 4,
        "an empty TextArea cache must not reserve inline space for a full package"
    );
}

/// With what is shown made as the layout does.
fn shown_text_area(mut text_area: TextArea, width: f32) -> (NodeArena, NodeKey) {
    let mut arena = new_test_arena();
    text_area.auto_wrap = true;
    text_area.viewport_size = Size {
        width,
        height: 120.0,
    };
    text_area.layout_state.layout_size = Size {
        width,
        height: 24.0,
    };
    let root = commit_element(&mut arena, Box::new(text_area) as Box<dyn ElementTrait>);
    arena.push_root(root);
    change(&mut arena, root, |_| {});
    (arena, root)
}

fn change(arena: &mut NodeArena, root: NodeKey, change: impl FnOnce(&mut TextArea)) {
    arena.with_element_taken(root, |el, arena| {
        let text_area = el.as_any_mut().downcast_mut::<TextArea>().unwrap();
        change(text_area);
        text_area.rebuild_children_if_dirty(arena, 400.0, 300.0);
    });
}

fn text_area_with(content: &str) -> TextArea {
    let mut text_area = TextArea::new();
    text_area.content = content.to_string();
    text_area
}

fn touch_unified_package(arena: &NodeArena, root: crate::view::node_arena::NodeKey) -> usize {
    arena
        .with_element_taken_ref(root, |el, arena| {
            let text_area = el
                .as_any()
                .downcast_ref::<TextArea>()
                .expect("TextArea root");
            let package = text_area
                .cached_unified_inline_ifc_root_package(arena)
                .expect("unified package");
            assert_eq!(package.paragraphs.len(), 1);
            drop(package);
            text_area.laid_out_paragraph_count()
        })
        .expect("TextArea root")
}

#[test]
fn text_area_unified_ifc_root_cache_lays_out_only_for_new_content_style_and_width() {
    let (mut arena, root) = shown_text_area(text_area_with("hello"), 120.0);

    assert_eq!(touch_unified_package(&arena, root), 1);
    assert_eq!(touch_unified_package(&arena, root), 1);

    change(&mut arena, root, |text_area| {
        text_area.set_content_from_external("hello!".to_string());
    });
    assert_eq!(touch_unified_package(&arena, root), 2);

    change(&mut arena, root, |text_area| text_area.font_size = 18.0);
    assert_eq!(touch_unified_package(&arena, root), 3);

    change(&mut arena, root, |text_area| text_area.font_weight = 700);
    assert_eq!(touch_unified_package(&arena, root), 4);

    change(&mut arena, root, |text_area| {
        text_area.viewport_size.width = 160.0;
        text_area.layout_state.layout_size.width = 160.0;
    });
    assert_eq!(touch_unified_package(&arena, root), 5);
}

#[test]
fn text_area_unified_ifc_root_package_uses_effective_text_and_preedit_range() {
    let (mut arena, root) = shown_text_area(text_area_with("hello"), 120.0);
    // As an input event does, ahead of the next layout.
    arena.with_element_taken(root, |el, _| {
        let text_area = el.as_any_mut().downcast_mut::<TextArea>().unwrap();
        text_area.move_cursor_to(2);
        text_area.set_preedit("中".to_string(), Some((0, "中".len())));
    });

    arena
        .with_element_taken_ref(root, |el, arena| {
            let text_area = el
                .as_any()
                .downcast_ref::<TextArea>()
                .expect("TextArea root");
            let package = text_area
                .unified_inline_ifc_render_package(arena)
                .expect("unified package");
            assert_eq!(package.text(), "he中llo");
            let segment = &package.paragraphs[0].layout.segments[1];
            assert_eq!(segment.preedit_bytes, Some(2.."he中".len()));
            assert!(
                !package.preedit_underline_rects().is_empty(),
                "root package should expose underline rects for the spliced preedit"
            );
        })
        .expect("TextArea root");
}

#[test]
fn a_placeholder_does_not_look_like_content() {
    let brush_of = |is_placeholder: bool| {
        let mut text_area = TextArea::new();
        if is_placeholder {
            text_area.placeholder = "Ada".to_string();
        } else {
            text_area.content = "Ada".to_string();
        }
        let (arena, root) = shown_text_area(text_area, 200.0);
        let items = arena.with_element_taken_ref(root, |element, arena| {
            let text_area = element.as_any().downcast_ref::<TextArea>().unwrap();
            let source = text_area.build_unified_inline_ifc_root_source(arena);
            source.unwrap().paragraphs.remove(0).paragraph.input.items
        });
        match items.unwrap().remove(0) {
            InlineIfcItem::TextSpan { style, .. } => style.unwrap().brush,
            _ => panic!("the run is text"),
        }
    };
    let text_area = TextArea::new();
    assert_eq!(brush_of(false), text_area.color.to_rgba_u8());
    assert_eq!(brush_of(true), text_area.placeholder_color.to_rgba_u8());
}
