//! The bytes that Windows apps expect in a drag, and bring along in one.
use rfgui::platform::ImageData;

/// UTF-8 with a header that tells where the parts begin and end.
pub(crate) fn html(fragment: &str) -> Vec<u8> {
    const START: &str = "<html><body><!--StartFragment-->";
    const END: &str = "<!--EndFragment--></body></html>";
    let header = |html: usize, start: usize, end: usize, all: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{html:010}\r\nEndHTML:{all:010}\r\n\
             StartFragment:{start:010}\r\nEndFragment:{end:010}\r\n"
        )
    };
    let html = header(0, 0, 0, 0).len();
    let start = html + START.len();
    let end = start + fragment.len();
    let header = header(html, start, end, end + END.len());
    let mut bytes = [&header, START, fragment, END].concat().into_bytes();
    bytes.push(0);
    bytes
}

/// The part that was copied, without the page around it.
pub(crate) fn read_html(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let at = |name: &str| -> Option<usize> {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        line.trim().parse().ok()
    };
    // The numbers count the bytes, of which some may not be valid text.
    let fragment = bytes.get(at("StartFragment:")?..at("EndFragment:")?)?;
    Some(String::from_utf8_lossy(fragment).into_owned())
}

fn wide(bytes: &[u8]) -> Vec<u16> {
    let pairs = bytes.chunks_exact(2);
    pairs
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

/// UTF-16 up to the first zero.
pub(crate) fn read_text(bytes: &[u8]) -> String {
    let text = wide(bytes);
    let text = text.split(|&unit| unit == 0).next().unwrap_or_default();
    String::from_utf16_lossy(text)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// The paths of a `DROPFILES` structure, in UTF-16.
pub(crate) fn read_files(bytes: &[u8]) -> Option<Vec<Vec<u16>>> {
    // Windows itself only makes wide ones.
    if number(bytes, 16)? == 0 {
        return None;
    }
    let paths = wide(bytes.get(number(bytes, 0)? as usize..)?);
    let paths = paths.split(|&unit| unit == 0).map(<[u16]>::to_vec);
    Some(paths.take_while(|path| !path.is_empty()).collect())
}

/// A `DROPFILES` structure and the paths in UTF-16 behind it.
pub(crate) fn files(paths: impl IntoIterator<Item = Vec<u16>>) -> Vec<u8> {
    const HEADER: u32 = 20;
    // Where the paths are, no position, and that they are wide.
    let mut bytes: Vec<u8> = [HEADER, 0, 0, 0, 1].map(u32::to_le_bytes).concat();
    for path in paths {
        let path = path.into_iter().chain([0]);
        bytes.extend(path.flat_map(u16::to_le_bytes));
    }
    bytes.extend([0, 0]);
    bytes
}

/// A `BITMAPINFOHEADER` and the rows from the bottom up, for apps that do not
/// know PNG.
pub(crate) fn bitmap(image: &ImageData) -> Vec<u8> {
    let (width, height) = (image.width(), image.height());
    let mut bytes = Vec::with_capacity(40 + image.pixels().len());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    bytes.extend(
        [0u32, width * height * 4, 0, 0, 0, 0]
            .map(u32::to_le_bytes)
            .concat(),
    );
    for row in image.pixels().chunks_exact(width as usize * 4).rev() {
        for pixel in row.chunks_exact(4) {
            bytes.extend([pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    bytes
}

/// A picture in true color, which is what apps drag. `None` for others.
pub(crate) fn read_bitmap(bytes: &[u8]) -> Option<ImageData> {
    const BITFIELDS: u32 = 3;
    let header = number(bytes, 0)? as usize;
    let (width, height) = (number(bytes, 4)? as i32, number(bytes, 8)? as i32);
    let depth = u16::from_le_bytes(bytes.get(14..16)?.try_into().ok()?);
    let compression = number(bytes, 16)?;
    let palette = number(bytes, 32)? as usize * 4;
    let masks = match compression {
        0 => 0,
        // Red, green and blue where they are without masks.
        BITFIELDS if depth == 32 => {
            let masks = [40, 44, 48].map(|at| number(bytes, at));
            if masks != [Some(0xff0000), Some(0xff00), Some(0xff)] {
                return None;
            }
            // Larger headers include them.
            if header == 40 { 12 } else { 0 }
        }
        _ => return None,
    };
    if header < 40 || width <= 0 || height == 0 || !matches!(depth, 24 | 32) {
        return None;
    }
    let (columns, rows) = (width as usize, height.unsigned_abs() as usize);
    let step = usize::from(depth / 8);
    // Rows start at multiples of four bytes.
    let stride = columns.checked_mul(step)?.checked_next_multiple_of(4)?;
    let start = (header.checked_add(masks)?).checked_add(palette)?;
    let end = start.checked_add(stride.checked_mul(rows)?)?;
    let content = bytes.get(start..end)?;
    let mut pixels = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        // A negative height starts at the top.
        let row = if height > 0 { rows - 1 - row } else { row };
        let row = &content[row * stride..][..columns * step];
        for pixel in row.chunks_exact(step) {
            let alpha = pixel.get(3).copied().unwrap_or(255);
            pixels.extend([pixel[2], pixel[1], pixel[0], alpha]);
        }
    }
    // Most apps leave the alpha at zero.
    if pixels.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        pixels.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
    }
    ImageData::new(width as u32, rows as u32, pixels)
}

#[cfg(test)]
mod tests;
