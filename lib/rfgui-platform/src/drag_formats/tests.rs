use super::*;

#[test]
fn the_html_header_points_at_the_parts() {
    let bytes = html("<b>中</b>");
    let text = std::str::from_utf8(&bytes).unwrap();
    let at = |name: &str| -> usize {
        let value = text.split(name).nth(1).unwrap();
        value[1..11].parse().unwrap()
    };
    assert_eq!(&text[at("StartFragment")..at("EndFragment")], "<b>中</b>");
    assert!(text[at("StartHTML")..].starts_with("<html>"));
    assert!(text[..at("EndHTML")].ends_with("</html>"));
}

#[test]
fn paths_end_with_zeros() {
    let bytes = files(["a", "bc"].map(|path| path.encode_utf16().collect()));
    assert_eq!((bytes[0], bytes[16]), (20, 1));
    assert_eq!(bytes[20..], *b"a\0\0\0b\0c\0\0\0\0\0");
}

#[test]
fn a_bitmap_starts_at_the_bottom() {
    let image = ImageData::new(1, 2, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    let bytes = bitmap(&image);
    assert_eq!(bytes[40..], [7, 6, 5, 8, 3, 2, 1, 4]);
}
