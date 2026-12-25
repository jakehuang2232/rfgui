//! The bytes that Windows apps expect in a drag, apart from plain text.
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

#[cfg(test)]
mod tests;
