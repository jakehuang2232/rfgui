use super::*;
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

const COLORS: [[u8; 4]; 4] = [
    [255, 0, 0, 255],
    [0, 255, 0, 128],
    [128, 128, 128, 255],
    [255, 255, 255, 255],
];

fn png(icc: Option<Vec<u8>>, pixels: &[u8], color: ExtendedColorType) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = PngEncoder::new(&mut file);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc).unwrap();
    }
    encoder.write_image(pixels, 4, 1, color).unwrap();
    file
}

fn decoded(icc: Option<Vec<u8>>, keep: KeptColors) -> (Vec<[u8; 4]>, PixelFormat) {
    let file = png(icc, COLORS.as_flattened(), ExtendedColorType::Rgba8);
    let image = decode(&file, None, keep).unwrap();
    assert_eq!((image.width, image.height), (4, 1));
    (image.pixels.as_chunks().0.to_vec(), image.format)
}

fn icc(profile: ColorProfile) -> Option<Vec<u8>> {
    Some(profile.encode().unwrap())
}

#[test]
fn srgb_and_unreadable_profiles_leave_the_colors_alone() {
    let srgb = icc(ColorProfile::new_srgb());
    for icc in [None, srgb, Some(b"no profile".to_vec())] {
        assert_eq!(
            decoded(icc, KeptColors::All),
            (COLORS.to_vec(), PixelFormat::Srgb)
        );
    }
}

#[test]
fn colors_beyond_srgb_are_kept_unless_told_otherwise() {
    let p3 = || icc(ColorProfile::new_display_p3());
    assert_eq!(
        decoded(p3(), KeptColors::All),
        (COLORS.to_vec(), PixelFormat::DisplayP3)
    );

    // What sRGB does not have ends at its edge. Its grays are the same.
    let (pixels, format) = decoded(p3(), KeptColors::Srgb);
    assert_eq!(format, PixelFormat::Srgb);
    assert_eq!(pixels, COLORS);
}

#[test]
fn a_profile_changes_the_numbers_and_not_the_color() {
    // Half of a curve of 1.8 is 0.5 ^ 1.8 = 0.287 of the light, which sRGB
    // writes as 0.573.
    let (pixels, format) = decoded(icc(ColorProfile::new_pro_photo_rgb()), KeptColors::All);
    assert_eq!(format, PixelFormat::DisplayP3);
    let [red, green, blue, alpha] = pixels[2];
    for part in [red, green, blue] {
        assert!(part.abs_diff(146) <= 1, "{:?}", pixels[2]);
    }
    assert_eq!(alpha, 255);
    assert_eq!(pixels[3], [255; 4]);
}

#[test]
fn sixteen_bits_and_grays_follow_their_profiles() {
    let wide = COLORS
        .as_flattened()
        .iter()
        .map(|part| u16::from(*part) * 257);
    let wide: Vec<u8> = wide.flat_map(u16::to_ne_bytes).collect();
    let profile = icc(ColorProfile::new_display_p3());
    let image = decode(
        &png(profile, &wide, ExtendedColorType::Rgba16),
        None,
        KeptColors::All,
    );
    let image = image.unwrap();
    assert_eq!(image.format, PixelFormat::DisplayP3);
    assert_eq!(image.pixels, COLORS.as_flattened());

    let gray = icc(ColorProfile::new_gray_with_gamma(1.8));
    let image = decode(
        &png(gray, &[0, 128, 255, 255], ExtendedColorType::L8),
        None,
        KeptColors::All,
    );
    let image = image.unwrap();
    assert_eq!(image.format, PixelFormat::Srgb);
    let pixels = image.pixels.as_chunks::<4>().0;
    assert_eq!([pixels[0], pixels[2]], [[0, 0, 0, 255], [255; 4]]);
    assert!(pixels[1][0].abs_diff(146) <= 1, "{:?}", pixels[1]);
}

#[cfg(feature = "extended-image-formats")]
#[test]
fn pictures_brighter_than_white_stay_so_unless_told_otherwise() {
    use image::{DynamicImage, Rgb32FImage, Rgba32FImage};
    let read = |file: &[u8], keep| {
        let image = decode(file, None, keep).unwrap();
        (image.pixels, image.format)
    };
    let write = |image: DynamicImage, format| {
        let mut file = Cursor::new(Vec::new());
        image.write_to(&mut file, format).unwrap();
        file.into_inner()
    };
    let floats = |bytes: Vec<u8>| -> Vec<f32> {
        let parts = bytes.as_chunks::<2>().0.iter();
        parts
            .map(|part| f16::from_le_bytes(*part).to_f32())
            .collect()
    };

    let colors = vec![4., 4., 4., 0.25, 0.25, 0.25];
    let image = Rgb32FImage::from_raw(2, 1, colors).unwrap();
    let file = write(image.into(), ImageFormat::Hdr);
    let (pixels, format) = read(&file, KeptColors::All);
    assert_eq!(format, PixelFormat::LinearSrgbF16);
    for (part, expected) in (floats(pixels).iter()).zip([4., 4., 4., 1., 0.25, 0.25, 0.25, 1.]) {
        assert!((part - expected).abs() < 0.03, "{part} {expected}");
    }
    let (pixels, format) = read(&file, KeptColors::Srgb);
    assert_eq!(format, PixelFormat::Srgb);
    assert_eq!(pixels[..4], [255; 4]);
    assert!(pixels[4].abs_diff(137) <= 1, "{pixels:?}");

    // The colors in an OpenEXR file are multiplied with the alpha.
    let image = Rgba32FImage::from_raw(1, 1, vec![1., 0.5, 0., 0.5]).unwrap();
    let file = write(image.into(), ImageFormat::OpenExr);
    let (pixels, _) = read(&file, KeptColors::All);
    assert_eq!(floats(pixels), [2., 1., 0., 0.5]);
}
