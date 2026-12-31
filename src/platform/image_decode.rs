//! Reads image files, and turns their colors into those the engine draws.
use crate::style::color::highlights::{Highlights, brightness};
use crate::style::{display_p3_to_srgb, linear_to_srgb_f32, srgb_to_linear};
use crate::view::PixelFormat;
use half::f16;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, ImageResult};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};
use std::io::Cursor;
use std::path::Path;

pub(crate) struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub format: PixelFormat,
}

/// Which colors to keep of a picture that has more than sRGB.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeptColors {
    All,
    Srgb,
}

/// `path` tells the format of files that do not say it themselves.
pub(crate) fn decode(
    file: &[u8],
    path: Option<&Path>,
    keep: KeptColors,
) -> ImageResult<DecodedImage> {
    let mut reader = ImageReader::new(Cursor::new(file));
    // Some formats (notably TGA) need an extension. Prefer a recognized
    // byte signature for URLs and files with no reliable extension.
    if let Some(format) = path.and_then(|path| ImageFormat::from_path(path).ok()) {
        reader.set_format(format);
    }
    let reader = reader.with_guessed_format()?;
    let is_premultiplied = reader.format() == Some(ImageFormat::OpenExr);
    let mut decoder = reader.into_decoder()?;
    // A damaged profile is no reason to show nothing.
    let profile = decoder.icc_profile().ok().flatten();
    let profile = profile.and_then(|icc| ColorProfile::new_from_slice(&icc).ok());
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let image = DynamicImage::from_decoder(decoder)?;

    let (width, height) = (image.width(), image.height());
    let (pixels, format) = match profile {
        _ if is_float(&image) => linear(image, is_premultiplied, keep),
        Some(profile) => in_known_colors(image, &profile, keep),
        None => (image.into_rgba8().into_raw(), PixelFormat::Srgb),
    };
    Ok(DecodedImage {
        width,
        height,
        pixels,
        format,
    })
}

fn is_float(image: &DynamicImage) -> bool {
    matches!(
        image,
        DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_)
    )
}

/// For the formats of HDR pictures, in which the numbers are amounts of light
/// and 1 is white.
fn linear(image: DynamicImage, is_premultiplied: bool, keep: KeptColors) -> (Vec<u8>, PixelFormat) {
    let mut image = image.into_rgba32f();
    let most = f32::from(f16::MAX);
    for pixel in image.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let alpha = if a.is_nan() { 0.0 } else { a.clamp(0.0, 1.0) };
        let scale = match is_premultiplied && alpha > 0.0 {
            true => alpha.recip(),
            false => 1.0,
        };
        let [r, g, b] = [r, g, b].map(|part| match part * scale {
            part if part.is_nan() => 0.0,
            part => part.clamp(-most, most),
        });
        pixel.0 = [r, g, b, alpha];
    }
    if keep == KeptColors::All {
        let parts = image.into_raw().into_iter();
        let bytes = parts.flat_map(|part| f16::from_f32(part).to_le_bytes());
        return (bytes.collect(), PixelFormat::LinearSrgbF16);
    }
    let brightest = (image.pixels())
        .map(|pixel| brightness([pixel[0], pixel[1], pixel[2]]))
        .fold(0.0, f32::max);
    let highlights = Highlights::new(brightest, 1.0);
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let pixels = image.pixels().flat_map(|pixel| {
        let [r, g, b, a] = pixel.0;
        let color = highlights.map_or([r, g, b], |highlights| highlights.fit([r, g, b]));
        let [r, g, b] = color.map(|part| byte(linear_to_srgb_f32(part.clamp(0.0, 1.0))));
        [r, g, b, byte(a)]
    });
    (pixels.collect(), PixelFormat::Srgb)
}

/// The colors stay as they are where the profile does not suit the picture,
/// such as one for the inks of a picture that the decoder has turned into red,
/// green and blue.
fn in_known_colors(
    image: DynamicImage,
    profile: &ColorProfile,
    keep: KeptColors,
) -> (Vec<u8>, PixelFormat) {
    let is_gray = !image.color().has_color();
    let layout = match profile.color_space {
        DataColorSpace::Rgb => Layout::Rgba,
        DataColorSpace::Gray if is_gray => Layout::GrayAlpha,
        _ => return (image.into_rgba8().into_raw(), PixelFormat::Srgb),
    };
    let Some(format) = target(profile, layout, keep) else {
        return (image.into_rgba8().into_raw(), PixelFormat::Srgb);
    };
    let target = match format {
        PixelFormat::DisplayP3 => ColorProfile::new_display_p3(),
        _ => ColorProfile::new_srgb(),
    };
    let count = image.width() as usize * image.height() as usize * 4;
    let options = TransformOptions::default();

    let pixels = if image.color().bytes_per_pixel() > image.color().channel_count() {
        // Rounds only once, at the end.
        let source = match layout {
            Layout::Rgba => image.to_rgba16().into_raw(),
            _ => image.to_luma_alpha16().into_raw(),
        };
        let transform = profile.create_transform_16bit(layout, &target, Layout::Rgba, options);
        let mut wide = vec![0; count];
        (transform.and_then(|transform| transform.transform(&source, &mut wide)))
            .map(|()| wide.iter().map(|part| ((*part as u32 + 128) / 257) as u8))
            .map(Iterator::collect)
    } else {
        let source = match layout {
            Layout::Rgba => image.to_rgba8().into_raw(),
            _ => image.to_luma_alpha8().into_raw(),
        };
        let transform = profile.create_transform_8bit(layout, &target, Layout::Rgba, options);
        let mut pixels = vec![0; count];
        (transform.and_then(|transform| transform.transform(&source, &mut pixels))).map(|()| pixels)
    };
    match pixels {
        Ok(pixels) => (pixels, format),
        Err(_) => (image.into_rgba8().into_raw(), PixelFormat::Srgb),
    }
}

/// The smaller of the formats that has room for the colors of the profile.
/// `None` if the numbers in the picture are right as they are: most pictures
/// have a profile, and in most of them it is one of the many forms of sRGB.
fn target(profile: &ColorProfile, layout: Layout, keep: KeptColors) -> Option<PixelFormat> {
    let mut samples = Vec::new();
    if layout == Layout::Rgba {
        const LEVELS: [u8; 6] = [0, 51, 102, 153, 204, 255];
        for red in LEVELS {
            for green in LEVELS {
                samples.extend(LEVELS.map(|blue| [red, green, blue, 255]).as_flattened());
            }
        }
    } else {
        samples.extend((0..=255).flat_map(|gray| [gray, 255]));
    }
    let count = samples.len() / layout.channels() * 4;
    let convert = |target: &ColorProfile| {
        let mut converted = vec![0; count];
        let options = TransformOptions::default();
        let transform = profile.create_transform_8bit(layout, target, Layout::Rgba, options);
        transform.ok()?.transform(&samples, &mut converted).ok()?;
        Some(converted)
    };
    let srgb = convert(&ColorProfile::new_srgb())?;
    let stays = |converted: &[u8], sample: &[u8]| {
        // Three parts, or one for all.
        (converted[..3].iter().enumerate())
            .all(|(part, value)| value.abs_diff(sample[part.min(sample.len() - 2)]) <= 1)
    };
    let pairs = srgb.chunks(4).zip(samples.chunks(layout.channels()));
    if pairs
        .into_iter()
        .all(|(converted, sample)| stays(converted, sample))
    {
        return None;
    }
    if keep == KeptColors::All && layout == Layout::Rgba {
        let wide = convert(&ColorProfile::new_display_p3())?;
        let is_beyond = |pixel: &[u8]| {
            let color = display_p3_to_srgb([pixel[0], pixel[1], pixel[2]].map(srgb_to_linear));
            // More than what comes from rounding to bytes.
            color.iter().any(|part| !(-0.02..=1.02).contains(part))
        };
        if wide.chunks(4).any(is_beyond) {
            return Some(PixelFormat::DisplayP3);
        }
    }
    Some(PixelFormat::Srgb)
}

#[cfg(test)]
mod tests;
