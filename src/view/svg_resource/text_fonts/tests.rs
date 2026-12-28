use super::*;
use crate::view::svg_resource::parse_svg_tree;
use crate::view::{register_font_bytes, set_default_font_families};
use resvg::usvg::Tree;

fn parse(text: &str, fonts: &TextFonts) -> Tree {
    let svg =
        format!(r#"<svg width="200" height="50" xmlns="http://www.w3.org/2000/svg">{text}</svg>"#);
    parse_svg_tree(&svg, fonts).unwrap()
}

/// The family and weight of every face that drew text.
fn faces(tree: &Tree) -> Vec<(String, u16)> {
    let mut faces = tree
        .fontdb()
        .faces()
        .map(|face| (face.families[0].0.clone(), face.weight.0))
        .collect::<Vec<_>>();
    faces.sort();
    faces
}

fn register_noto_sans() {
    register_font_bytes(include_bytes!(
        "../../../../examples/assets/NotoSans-Regular.ttf"
    ));
}

fn use_noto_sans() {
    set_default_font_families("Noto Sans", "Noto Sans", "Noto Sans");
}

#[test]
fn loader_threads_use_the_registered_fonts_and_defaults() {
    register_noto_sans();
    // Fonts that change after an SVG was loaded count for the next one.
    let _ = TextFonts::current();
    use_noto_sans();
    let fonts = TextFonts::current();
    let tree = std::thread::spawn(move || {
        parse(
            r#"<text y="20">No family</text><text y="40" font-family="No Such Font">Unknown</text>"#,
            &fonts,
        )
    })
    .join()
    .unwrap();
    assert_eq!(faces(&tree), [("Noto Sans".to_string(), 400)]);
    assert!(tree.root().abs_bounding_box().width() > 20.0);
}

#[test]
fn a_character_without_a_font_does_not_stop_the_text() {
    register_noto_sans();
    use_noto_sans();
    // A code point that is not assigned.
    let tree = parse("<text y=\"20\">A\u{378}B</text>", &TextFonts::current());
    assert!(faces(&tree).contains(&("Noto Sans".to_string(), 400)));
    assert!(tree.root().abs_bounding_box().width() > 10.0);
}

#[cfg(all(target_os = "macos", feature = "system-fonts"))]
#[test]
fn system_fonts_supply_bold_faces_and_missing_characters() {
    let tree = parse(
        r#"<text y="20" font-family="Helvetica">a<tspan font-weight="bold">b</tspan>c</text>"#,
        &TextFonts::current(),
    );
    assert_eq!(
        faces(&tree),
        [
            ("Helvetica".to_string(), 400),
            ("Helvetica".to_string(), 700)
        ]
    );

    // Helvetica has none of these. The second one is only in the system's UI font.
    for missing in ["中", "⌘"] {
        let tree = parse(
            &format!(r#"<text y="20" font-family="Helvetica">a{missing}</text>"#),
            &TextFonts::current(),
        );
        assert_eq!(faces(&tree).len(), 2, "{missing}");
    }
}
