use super::*;

#[test]
fn text_area_inline_ifc_projection_records_glyphs_once() {
    let (arena, root) = projection_fixture(3, false);
    assert_eq!(
        recorded_text_op_count(&arena, root),
        1,
        "projection TextArea should render plain glyphs once from the TextArea-level unified IFC package"
    );
}

#[test]
fn text_area_inline_ifc_plain_records_glyphs_once() {
    let (arena, root) = wrapped_plain_fixture("plain root render", 240.0);
    assert_eq!(
        recorded_text_op_count(&arena, root),
        1,
        "plain TextArea should render glyphs once from the TextArea-level unified IFC package"
    );
}
