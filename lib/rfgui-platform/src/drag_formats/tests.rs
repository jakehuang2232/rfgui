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
    assert_eq!(read_html(&bytes).as_deref(), Some("<b>中</b>"));
    assert_eq!(read_html(b"StartFragment:9\r\nEndFragment:99\r\n"), None);
}

#[test]
fn paths_end_with_zeros() {
    let paths: [Vec<u16>; 2] = ["a", "bc"].map(|path| path.encode_utf16().collect());
    let bytes = files(paths.clone());
    assert_eq!(read_files(&bytes).unwrap(), paths);
    assert_eq!(read_files(&bytes[..10]), None);
    assert_eq!(read_text(&bytes[20..]), "a");
    assert_eq!((bytes[0], bytes[16]), (20, 1));
    assert_eq!(bytes[20..], *b"a\0\0\0b\0c\0\0\0\0\0");
}

#[test]
fn a_bitmap_starts_at_the_bottom() {
    let image = ImageData::new(1, 2, vec![1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    let bytes = bitmap(&image);
    assert_eq!(bytes[40..], [7, 6, 5, 8, 3, 2, 1, 4]);
    assert_eq!(read_bitmap(&bytes), Some(image));
    assert_eq!(read_bitmap(&bytes[..47]), None);
}

#[test]
fn bitmaps_of_other_apps() {
    let bitmap = |height: i32, depth: u16, compression: u32, rest: &[u8]| {
        let mut bytes = [
            40u32.to_le_bytes(),
            1u32.to_le_bytes(),
            height.to_le_bytes(),
        ]
        .concat();
        bytes.extend([1, 0]);
        bytes.extend(depth.to_le_bytes());
        bytes.extend(compression.to_le_bytes());
        bytes.resize(40, 0);
        bytes.extend(rest);
        read_bitmap(&bytes).map(|image| image.pixels().to_vec())
    };
    // Three bytes for each pixel, from the top, with one to fill up the row.
    let pixels = bitmap(-2, 24, 0, &[3, 2, 1, 0, 6, 5, 4, 0]).unwrap();
    assert_eq!(pixels, [1, 2, 3, 255, 4, 5, 6, 255]);
    let masks = [0xff0000u32, 0xff00, 0xff].map(u32::to_le_bytes).concat();
    let pixels = bitmap(1, 32, 3, &[&masks[..], &[3, 2, 1, 0]].concat()).unwrap();
    assert_eq!(pixels, [1, 2, 3, 255], "nobody wrote an alpha");
    assert!(bitmap(1, 8, 0, &[0; 8]).is_none() && bitmap(i32::MIN, 32, 0, &[]).is_none());
}
