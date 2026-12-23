//! Built-in hosts with a transform or an opacity of their own, whatever their
//! resource is up to.

use super::planned_frame::FrameRecorder;
use super::*;
use crate::style::{Opacity, Rotate, Scale};
use crate::view::compositor::property_tree::{EffectNodeId, TransformNodeId};

const SVG: &str = r##"<svg width="24" height="18" viewBox="0 0 24 18" xmlns="http://www.w3.org/2000/svg"><rect width="24" height="18" fill="#22c55e"/></svg>"##;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Host {
    Text,
    Image(Resource),
    Svg(Resource),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Resource {
    Ready,
    Loading,
    Error,
}

fn host_style(transform: Option<Transform>, opacity: f32) -> Style {
    let mut style = Style::new();
    style.insert(PropertyId::Width, ParsedValue::Length(Length::px(48.0)));
    style.insert(PropertyId::Height, ParsedValue::Length(Length::px(36.0)));
    style.insert(
        PropertyId::Opacity,
        ParsedValue::Opacity(Opacity::new(opacity)),
    );
    if let Some(transform) = transform {
        style.set_transform(transform);
    }
    style
}

fn host_element(host: Host, transform: Option<Transform>, opacity: f32) -> Box<dyn ElementTrait> {
    match host {
        Host::Text => {
            let mut text = Text::new_with_id(0xd3_a010, 0.0, 0.0, 96.0, 28.0, "native text");
            text.set_font("sans-serif");
            text.set_font_size(18.0);
            text.set_opacity(opacity);
            if let Some(transform) = transform {
                text.set_transform(transform);
            }
            Box::new(text)
        }
        Host::Image(resource) => {
            let source = match resource {
                Resource::Ready => ImageSource::Rgba {
                    width: 1,
                    height: 1,
                    pixels: Arc::from([14_u8, 165, 233, 255]),
                },
                _ => ImageSource::Path(format!("/rfgui-host-effect-{resource:?}.png").into()),
            };
            let mut image = Image::new_with_id(0xd3_a020, source);
            image.apply_style(host_style(transform, opacity));
            match resource {
                Resource::Ready => {}
                Resource::Loading => image.set_resource_loading_for_test(),
                Resource::Error => image.set_resource_error_for_test(),
            }
            Box::new(image)
        }
        Host::Svg(resource) => {
            let source = match resource {
                Resource::Ready => SvgSource::Content(SVG.into()),
                _ => SvgSource::Path(format!("/rfgui-host-effect-{resource:?}.svg").into()),
            };
            let mut svg = Svg::new_with_id(0xd3_a030, source);
            svg.apply_style(host_style(transform, opacity));
            match resource {
                Resource::Ready => {}
                Resource::Loading => svg.set_document_loading_for_transform_test(),
                Resource::Error => svg.set_document_error_for_transform_test(),
            }
            Box::new(svg)
        }
    }
}

/// The host as a root, or inside a painted element.
fn host_scene(
    host: Host,
    transform: Option<Transform>,
    opacity: f32,
    nested: bool,
) -> (NodeArena, Vec<NodeKey>, NodeKey) {
    let mut arena = new_test_arena();
    let element = host_element(host, transform, opacity);
    let (root, key) = if nested {
        let mut parent = Element::new_with_id(0xd3_a060, 0.0, 0.0, 180.0, 72.0);
        let mut style = Style::new();
        style.insert(
            PropertyId::Layout,
            ParsedValue::Layout(Layout::flow().column().no_wrap().into()),
        );
        style.insert(
            PropertyId::BackgroundColor,
            ParsedValue::color_like(Color::rgb(15, 23, 42)),
        );
        parent.apply_style(style);
        let root = commit_element(&mut arena, Box::new(parent));
        (root, commit_child(&mut arena, root, element))
    } else {
        let root = commit_element(&mut arena, element);
        (root, root)
    };
    arena
        .with_element_taken(key, |element, arena| element.sync_arena(arena))
        .unwrap();
    let (measure, place) = constraints();
    measure_and_place(&mut arena, root, measure, place);
    if host == Host::Svg(Resource::Ready) {
        crate::view::test_support::get_element_mut::<Svg>(&arena, key)
            .prepare_content_paint_for_test(SVG, (24.0, 18.0), 1.0)
            .unwrap();
    }
    (arena, vec![root], key)
}

#[test]
fn hosts_with_a_transform_or_an_opacity_record_and_draw_completely() {
    let effects = [
        (
            Some(Transform::new([Translate::xy(
                Length::px(7.0),
                Length::px(5.0),
            )])),
            1.0,
        ),
        (Some(Transform::new([Scale::uniform(1.25)])), 1.0),
        (Some(Transform::new([Rotate::deg(12.0)])), 1.0),
        (None, 0.0),
        (None, 0.5),
        (None, 1.0),
    ];
    let resources = [Resource::Ready, Resource::Loading, Resource::Error];
    let hosts = [Host::Text].into_iter();
    let hosts = hosts.chain(resources.map(Host::Image));
    for host in hosts.chain(resources.map(Host::Svg)) {
        for (transform, opacity) in &effects {
            for nested in [false, true] {
                let label = format!("{host:?} {transform:?} {opacity} nested={nested}");
                let (arena, roots, key) = host_scene(host, transform.clone(), *opacity, nested);
                let (properties, generations) = synced_paint_state(&arena, &roots);
                assert_eq!(
                    properties.transforms.contains_key(&TransformNodeId(key)),
                    transform.is_some(),
                    "{label}"
                );
                let effect = properties.effects.get(&EffectNodeId(key));
                assert_eq!(effect.map_or(1.0, |it| it.opacity), *opacity, "{label}");
                record_with_checked_metadata(&arena, &roots, &properties, &generations);
                let mut recorder = FrameRecorder::default();
                let planned = recorder.frame(&arena, &roots, &properties, &generations, 1.0);
                let is_hidden = |owner| *opacity == 0.0 && owner == key;
                planned.assert_complete_except(&label, is_hidden);
                let shows = matches!(
                    host,
                    Host::Text | Host::Image(Resource::Ready) | Host::Svg(Resource::Ready)
                );
                let drawn = planned.drawn.contains(&key);
                assert!(!shows || drawn == (*opacity != 0.0), "{label}");
            }
        }
    }
}
