//! Every state of the built-in hosts, laid out and prepared as a frame does it,
//! records and draws completely.

use super::planned_frame::{FrameRecorder, PlannedFrame};
use super::*;
use crate::view::paint::PaintOp;
use crate::view::test_support::get_element_mut;

struct Scene {
    arena: NodeArena,
    root: NodeKey,
    viewport: Viewport,
    properties: PropertyTrees,
    generations: PaintGenerationTracker,
    dpr: f32,
    frame_number: u64,
}

impl Scene {
    fn new(element: Box<dyn ElementTrait>, dpr: f32) -> Self {
        let mut arena = new_test_arena();
        let root = commit_element(&mut arena, element);
        if let Some(area) = arena
            .get_mut(root)
            .unwrap()
            .element
            .as_any_mut()
            .downcast_mut::<TextArea>()
        {
            area.set_self_node_key(root);
        }
        Self {
            arena,
            root,
            viewport: Viewport::new(),
            properties: Default::default(),
            generations: Default::default(),
            dpr,
            frame_number: 0,
        }
    }

    fn layout(&mut self) {
        self.viewport.set_scale_factor(self.dpr);
        crate::view::viewport::layout_artifact_style_scene_for_test(
            &mut self.viewport,
            &mut self.arena,
            self.root,
            [320.0, 240.0],
        );
        self.frame_number += 1;
        // Same order as render_render_tree: final layout, registered resource
        // preparation, property/generation observation, then recording.
        self.arena.prepare_registered_paint_resources(
            crate::view::base_component::PaintResourcePreparationContext {
                frame_number: self.frame_number,
                device_scale: self.dpr,
                now: crate::time::Instant::now(),
            },
        );
        self.sync();
    }

    fn sync(&mut self) {
        self.arena.refresh_subtree_dirty_cache(self.root);
        self.properties.sync(&self.arena, &[self.root]);
        self.generations
            .sync(&self.arena, &[self.root], &self.properties);
    }

    fn frame(&self) -> PlannedFrame {
        let roots = [self.root];
        let (properties, generations) = (&self.properties, &self.generations);
        FrameRecorder::default().frame(&self.arena, &roots, properties, generations, self.dpr)
    }

    /// The host's content does not match its state. Everything else is drawn.
    fn assert_no_content(&self, state: &str, is_content: fn(&PaintOp) -> bool) {
        let frame = self.frame();
        frame.assert_complete(state);
        assert_eq!(count(&frame, is_content), 0, "{state}");
    }

    fn record(&self, state: &str) -> PlannedFrame {
        let label = format!("{state} at {}", self.dpr);
        let (roots, properties) = ([self.root], &self.properties);
        record_with_checked_metadata(&self.arena, &roots, properties, &self.generations);
        let frame = self.frame();
        frame.assert_complete(&label);
        frame
    }
}

fn count(frame: &PlannedFrame, is_kind: fn(&PaintOp) -> bool) -> usize {
    frame.artifact.ops.iter().filter(|op| is_kind(op)).count()
}

fn box_style(width: f32, height: f32) -> Style {
    let mut style = Style::new();
    style.insert(
        PropertyId::Layout,
        ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
    );
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(width)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(height)));
    style.insert(
        PropertyId::BackgroundColor,
        ParsedValue::color_like(Color::rgb(200, 40, 20)),
    );
    style
}

fn element(id: u64, width: f32, height: f32) -> Element {
    let mut element = Element::new_with_id(id, 0.0, 0.0, width, height);
    element.apply_style(box_style(width, height));
    element
}

#[test]
fn native_inventory_element_inline_clip_and_deferred_states() {
    for dpr in [1.0, 2.0] {
        for state in ["inline-text", "rounded-child-clip", "deferred-child"] {
            let mut scene = Scene::new(Box::new(element(0xa160, 48.0, 40.0)), dpr);
            let mut style = box_style(48.0, 40.0);
            if state == "inline-text" {
                style.insert(
                    PropertyId::Layout,
                    ParsedValue::Layout(Layout::flow().into()),
                );
                let mut text =
                    Text::new_with_id(0xa161, 0.0, 0.0, 120.0, 24.0, "inline native text");
                text.set_font("sans-serif");
                commit_child(&mut scene.arena, scene.root, Box::new(text));
            } else {
                let mut child = element(0xa161, 80.0, 60.0);
                if state == "deferred-child" {
                    let mut child_style = box_style(80.0, 60.0);
                    child_style.insert(
                        PropertyId::Position,
                        ParsedValue::position(Position::absolute().clip(ClipMode::Viewport)),
                    );
                    child.apply_style(child_style);
                } else {
                    style.set_border_radius(crate::style::BorderRadius::uniform(Length::px(8.0)));
                }
                commit_child(&mut scene.arena, scene.root, Box::new(child));
            }
            get_element_mut::<Element>(&scene.arena, scene.root).apply_style(style);
            scene.layout();
            let frame = scene.record(state);
            if state == "inline-text" {
                assert!(
                    count(&frame, |op| matches!(op, PaintOp::PreparedText(_))) > 0,
                    "inline scene must record glyphs"
                );
            }
            if state == "deferred-child" {
                let child = scene.arena.children_of(scene.root)[0];
                assert!(
                    scene
                        .arena
                        .get(child)
                        .unwrap()
                        .element
                        .is_deferred_to_root_viewport_render()
                );
            }
            if state == "rounded-child-clip" {
                assert!(
                    scene
                        .arena
                        .get(scene.root)
                        .unwrap()
                        .element
                        .retained_child_mask_plan(&scene.arena, &Default::default())
                        .is_some(),
                    "mask fixture must require a recorded child mask"
                );
            }
        }
    }
}

#[test]
fn native_inventory_element_scroll_states() {
    for dpr in [1.0, 2.0] {
        for (name, child_height, scroll) in [
            ("plain", None, false),
            ("scroll-empty", None, true),
            ("scroll-fitting", Some(20.0), true),
            ("scroll-overflowing", Some(120.0), true),
        ] {
            let mut root = element(0xa110, 48.0, 40.0);
            let mut style = box_style(48.0, 40.0);
            if scroll {
                style.insert(
                    PropertyId::ScrollDirection,
                    ParsedValue::ScrollDirection(ScrollDirection::Vertical),
                );
            }
            root.apply_style(style);
            let mut scene = Scene::new(Box::new(root), dpr);
            if let Some(height) = child_height {
                commit_child(
                    &mut scene.arena,
                    scene.root,
                    Box::new(element(0xa111, 20.0, height)),
                );
            }
            scene.layout();
            assert_eq!(
                scene.properties.scrolls.len(),
                usize::from(child_height == Some(120.0))
            );
            scene.record(name);
        }
    }
}

#[test]
fn native_inventory_text_preparation_states() {
    for dpr in [1.0, 2.0] {
        for (name, text) in [("empty", ""), ("visible", "Native retained text")] {
            let mut text = Text::new_with_id(0xa120, 0.0, 0.0, 180.0, 32.0, text);
            text.set_font("sans-serif");
            text.set_font_size(16.0);
            let mut scene = Scene::new(Box::new(text), dpr);
            scene.layout();
            scene.record(name);
            if name == "visible" {
                // Deliberate missing payload, not a normal post-layout state.
                get_element_mut::<Text>(&scene.arena, scene.root)
                    .clear_prepared_standalone_text_for_test();
                scene.sync();
                scene.assert_no_content("text without prepared glyphs", |op| {
                    matches!(op, PaintOp::PreparedText(_))
                });
                get_element_mut::<Text>(&scene.arena, scene.root)
                    .set_text("Native text edited after injected loss");
                scene.layout();
                scene.record("prepared-after-text-edit");
            }
        }
    }
}

#[test]
fn native_inventory_text_area_interaction_states() {
    for dpr in [1.0, 2.0] {
        let mut area = TextArea::with_stable_id(0xa130);
        area.set_text("native text area".into());
        area.font_size = 16.0;
        let mut scene = Scene::new(Box::new(area), dpr);
        scene.layout();
        scene.record("plain");
        {
            let mut area = get_element_mut::<TextArea>(&scene.arena, scene.root);
            area.is_focused = true;
            area.select_range(1, 5);
        }
        scene.layout();
        scene.record("selection");
        {
            let mut area = get_element_mut::<TextArea>(&scene.arena, scene.root);
            area.set_text("updated text area".into());
            area.ime_preedit = "注音".into();
            area.ime_preedit_cursor = Some((0, 1));
            area.children_dirty = true;
            area.bump_unified_ifc_source_revision();
            area.dirty_flags = DirtyFlags::ALL;
        }
        scene.layout();
        assert_eq!(
            get_element_mut::<TextArea>(&scene.arena, scene.root).ime_preedit,
            "注音"
        );
        scene.record("focused-ime");
        get_element_mut::<TextArea>(&scene.arena, scene.root).is_focused = false;
        scene.sync();
        scene.record("preedit without focus");
    }
}

#[test]
fn native_inventory_image_resource_states() {
    for dpr in [1.0, 2.0] {
        for state in ["ready", "loading", "error"] {
            let mut image = Image::new_with_id(
                0xa140,
                ImageSource::Rgba {
                    width: 1,
                    height: 1,
                    pixels: Arc::from([31_u8, 41, dpr as u8, 255]),
                },
            );
            image.apply_style(box_style(48.0, 32.0));
            // Resource delivery is controlled, not a network/worker timing test.
            if state == "loading" {
                image.set_resource_loading_for_test();
            }
            if state == "error" {
                image.set_resource_error_for_test();
            }
            let mut scene = Scene::new(Box::new(image), dpr);
            scene.layout();
            let frame = scene.record(state);
            assert_eq!(
                count(&frame, |op| matches!(op, PaintOp::PreparedImage(_))),
                usize::from(state == "ready"),
                "Image payload must agree with named resource state"
            );
            if state == "ready" {
                get_element_mut::<Image>(&scene.arena, scene.root).set_source(ImageSource::Rgba {
                    width: 1,
                    height: 1,
                    pixels: Arc::from([91_u8, 81, dpr as u8, 255]),
                });
                scene.sync();
                scene.assert_no_content("source changed after layout", |op| {
                    matches!(op, PaintOp::PreparedImage(_))
                });
                scene.layout();
                scene.record("replacement-frozen");
            }
        }
    }
}

#[test]
fn native_inventory_svg_resource_states() {
    for dpr in [1.0, 2.0] {
        for state in ["ready", "loading", "error"] {
            let source = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="18"><!-- native inventory {dpr} {state} --><rect width="24" height="18" fill="#2266cc"/></svg>"##
            );
            let svg_source = SvgSource::Content(source.clone());
            let _document = crate::view::svg_resource::prime_svg_document_ready_for_test(
                &svg_source,
                24.0,
                18.0,
            );
            let mut svg = Svg::new_with_id(0xa150, svg_source);
            svg.apply_style(box_style(48.0, 36.0));
            if state == "loading" {
                svg.set_document_loading_for_transform_test();
            }
            if state == "error" {
                svg.set_document_error_for_transform_test();
            }
            let mut scene = Scene::new(Box::new(svg), dpr);
            scene.layout();
            if state == "ready" {
                scene.record("raster-acquired-after-freeze");
                // Deterministic resource completion using the existing raster
                // fixture; subsequent recording still passes production layout.
                get_element_mut::<Svg>(&scene.arena, scene.root)
                    .prepare_content_paint_for_test(&source, (24.0, 18.0), dpr)
                    .unwrap();
                scene.layout();
            }
            let frame = scene.record(state);
            assert_eq!(
                count(&frame, |op| matches!(op, PaintOp::PreparedSvg(_))),
                usize::from(state == "ready"),
                "SVG payload must agree with named resource state"
            );
            if state == "ready" {
                get_element_mut::<Svg>(&scene.arena, scene.root)
                    .set_source(SvgSource::Content(format!("{source}<!-- replacement -->")));
                scene.sync();
                scene.assert_no_content("source changed after layout", |op| {
                    matches!(op, PaintOp::PreparedSvg(_))
                });
            }
        }
    }
}
