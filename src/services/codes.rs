//! QR codes in pictures of the screen.

use rqrr::PreparedImage;

use super::frames::Frame;

/// Codes shown smaller than this are looked at enlarged, where the finder has more to go by.
const SMALL: usize = 600;

/// What the codes in a picture say, a line for each. Empty when there is none that can be read.
pub fn read(picture: &Frame) -> String {
    let grey: Vec<u8> = picture
        .pixels
        .chunks_exact(3)
        .map(|pixel| ((u32::from(pixel[0]) * 77 + u32::from(pixel[1]) * 150 + u32::from(pixel[2]) * 29) >> 8) as u8)
        .collect();

    let (width, height) = (picture.width, picture.height);

    let sizes: &[usize] = if width.min(height) < SMALL { &[1, 2, 3] } else { &[1, 2] };

    for &times in sizes {
        // on a dark theme the squares are often the light ones
        for turned in [false, true] {
            let found = find(width * times, height * times, |x, y| {
                let shade = grey[y / times * width + x / times];

                if turned { 255 - shade } else { shade }
            });

            if !found.is_empty() {
                return found.join("\n");
            }
        }
    }

    String::new()
}

fn find(width: usize, height: usize, shade: impl FnMut(usize, usize) -> u8) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();

    for grid in PreparedImage::prepare_from_greyscale(width, height, shade).detect_grids() {
        if let Ok((_, says)) = grid.decode()
            && !found.contains(&says)
        {
            found.push(says);
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use qrcode::{Color, QrCode};

    use super::*;

    /// A code in the middle of a larger picture, with squares of this many pixels.
    fn drawn(says: &str, square: usize, (dark, light): ([u8; 3], [u8; 3])) -> Frame {
        let code = QrCode::new(says).unwrap();

        let (count, colors) = (code.width(), code.to_colors());

        let around = 5;
        let side = (count + around * 2) * square;

        let mut pixels = Vec::new();

        for y in 0..side {
            for x in 0..side {
                let at = |place: usize| (place / square).checked_sub(around).filter(|place| *place < count);

                let is_dark = matches!((at(x), at(y)), (Some(x), Some(y)) if colors[y * count + x] == Color::Dark);

                pixels.extend(if is_dark { dark } else { light });
            }
        }

        Frame { width: side, height: side, pixels }
    }

    const PAPER: ([u8; 3], [u8; 3]) = ([0; 3], [255; 3]);

    #[test]
    fn codes_are_read_at_any_size() {
        for square in [2, 3, 5, 12] {
            assert_eq!(read(&drawn("https://example.org/a?b=c", square, PAPER)), "https://example.org/a?b=c", "{square} pixels");
        }
    }

    #[test]
    fn codes_on_a_dark_theme_are_read() {
        assert_eq!(read(&drawn("Привет", 4, ([210, 190, 255], [20, 18, 24]))), "Привет");
    }

    #[test]
    fn a_picture_without_a_code_says_nothing() {
        assert_eq!(read(&Frame { width: 40, height: 40, pixels: vec![128; 40 * 40 * 3] }), "");
    }
}
