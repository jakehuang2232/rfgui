use super::build_shader_source;

/// Builds the first file. Only `YES` is defined.
fn build(files: &[(&'static str, &'static str)]) -> String {
    let read = |name: &str| {
        let file = files.iter().find(|file| file.0 == name);
        file.expect("known file").1
    };
    build_shader_source(files[0].0, &read, &|name| name == "YES")
}

#[test]
fn conditions_keep_line_numbers() {
    let source =
        "a\n#ifdef YES\nb\n#ifdef NO\nc\n#else\nd\n#endif\n#else\ne\n#endif\n#ifndef NO\nf\n#endif";
    assert_eq!(
        build(&[("main", source)]),
        "a\n\nb\n\n\n\nd\n\n\n\n\n\nf\n\n"
    );
}

#[test]
fn a_file_imported_twice_is_added_once() {
    let source = build(&[
        ("main", "#import left\n#import right\nmain"),
        ("left", "#import shared\nleft"),
        ("right", "#import shared\nright"),
        ("shared", "shared"),
    ]);
    let lines: Vec<_> = source.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines, ["main", "left", "shared", "right"]);
}

#[test]
#[should_panic(expected = "shaders import each other: main -> a -> b -> a")]
fn a_circle_of_imports_is_refused() {
    build(&[
        ("main", "#import a"),
        ("a", "#import b"),
        ("b", "#import a"),
    ]);
}

#[test]
fn an_import_in_a_dropped_branch_closes_no_circle() {
    let source = "#import a";
    build(&[("main", source), ("a", "#ifdef NO\n#import main\n#endif")]);
}

#[test]
#[should_panic(expected = "main:2: unexpected `#endif`")]
fn a_stray_directive_is_refused() {
    build(&[("main", "a\n#endif")]);
}
