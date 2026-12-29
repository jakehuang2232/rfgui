use super::*;

/// Parses and validates a variant as wgpu does.
fn check(key: RectShaderKey) {
    let source = rect_shader_source(key);
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|e| panic!("{key:?}: {}", e.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::default(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{key:?}: {}", e.emit_to_string(&source)));
}

#[test]
fn every_variant_is_valid() {
    use RectBorderKind::*;
    use RectRenderMode::*;
    let borders = [None, Uniform, PerSide];
    let passes = [Combined, FillOnly, BorderOnly];
    for &has_fill in &[true, false] {
        for &border in &borders {
            for &rounded in &[true, false] {
                for &opaque in &[true, false] {
                    for &pass in &passes {
                        for &has_gradient in &[false, true] {
                            for &has_border_gradient in &[false, true] {
                                if matches!(pass, FillOnly) && !has_fill {
                                    continue;
                                }
                                if matches!(pass, BorderOnly) && matches!(border, None) {
                                    continue;
                                }
                                if matches!(pass, Combined) && !has_fill && matches!(border, None) {
                                    continue;
                                }
                                if matches!(pass, FillOnly) && has_border_gradient {
                                    continue;
                                }
                                if matches!(border, None) && has_border_gradient {
                                    continue;
                                }
                                if !has_fill && has_gradient {
                                    continue;
                                }
                                check(RectShaderKey {
                                    has_fill,
                                    border,
                                    rounded,
                                    opaque,
                                    pass,
                                    has_gradient,
                                    has_border_gradient,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}
