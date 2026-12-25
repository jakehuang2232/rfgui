use super::*;

#[test]
fn a_png_keeps_the_pixels() {
    let pixels = vec![255, 0, 0, 255, 0, 128, 0, 64];
    let image = ImageData::new(2, 1, pixels).unwrap();
    assert_eq!(ImageData::decode(&image.to_png()), Some(image));
    assert_eq!(ImageData::new(2, 2, vec![0; 8]), None);
    assert_eq!(ImageData::decode(b"no picture"), None);
}
