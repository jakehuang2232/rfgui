//! Paint producers record through capabilities. What is special about a
//! component stays with that component.

/// The types `source` declares, in any module.
fn declared_types(source: &str) -> Vec<&str> {
    let declared = source.lines().filter_map(|line| {
        let mut tokens = line.split_whitespace();
        let first = tokens.next()?;
        let kind = if first.starts_with("pub") {
            tokens.next()?
        } else {
            first
        };
        matches!(kind, "struct" | "enum" | "type")
            .then(|| tokens.next())
            .flatten()
    });
    declared.collect()
}

#[test]
fn shared_paint_code_declares_no_text_area_types() {
    for (name, source) in [
        ("artifact.rs", include_str!("../artifact.rs")),
        ("scene_recorder.rs", include_str!("../scene_recorder.rs")),
        (
            "recording_context.rs",
            include_str!("../recording_context.rs"),
        ),
        (
            "element/mod.rs",
            include_str!("../../base_component/element/mod.rs"),
        ),
    ] {
        let types = declared_types(source);
        let special: Vec<_> = types
            .iter()
            .filter(|name| name.contains("TextArea"))
            .collect();
        assert!(special.is_empty(), "{name}: {special:?}");
    }
}
