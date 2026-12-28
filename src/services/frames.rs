//! Pictures of the screen, taken with grim and kept in memory.

use std::fs::File;
use std::io::{self, BufWriter};
use std::path::Path;
use std::process::{Command, Stdio};

/// Three bytes a pixel, row by row.
#[derive(Clone)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// An area on a monitor, in the units widgets are measured in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }

    /// The part of it that is on a screen this large.
    pub fn within(&self, width: f32, height: f32) -> Self {
        let (left, top) = (self.x.clamp(0.0, width), self.y.clamp(0.0, height));

        let (right, bottom) = ((self.x + self.width).clamp(0.0, width), (self.y + self.height).clamp(0.0, height));

        Self::new(left, top, right - left, bottom - top)
    }

    /// The same area counted in the pixels of a frame that shows the whole monitor.
    pub fn times(&self, scale: f32) -> (usize, usize, usize, usize) {
        let at = |value: f32| (value * scale).round().max(0.0) as usize;

        let (x, y) = (at(self.x), at(self.y));

        (x, y, at(self.x + self.width) - x, at(self.y + self.height) - y)
    }
}

impl Frame {
    /// What a monitor shows right now. An empty name takes all of them together.
    pub fn grab(output: &str) -> Option<Self> {
        let mut command = Command::new("grim");

        command.args(["-t", "ppm"]);

        if !output.is_empty() {
            command.args(["-o", output]);
        }

        let made = command.arg("-").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;

        Self::parse(made.stdout)
    }

    /// Reads the plainest of image formats: a line with the size, then the pixels.
    fn parse(mut bytes: Vec<u8>) -> Option<Self> {
        let mut words = Vec::new();
        let mut at = 0;

        while words.len() < 4 {
            let from = at + bytes[at..].iter().position(|byte| !byte.is_ascii_whitespace())?;
            let to = from + bytes[from..].iter().position(u8::is_ascii_whitespace)?;

            words.push(std::str::from_utf8(&bytes[from..to]).ok()?);

            at = to;
        }

        let (width, height) = (words[1].parse().ok()?, words[2].parse().ok()?);

        if words[0] != "P6" || words[3] != "255" || bytes.len() < at + 1 + width * height * 3 {
            return None;
        }

        bytes.drain(..=at);
        bytes.truncate(width * height * 3);

        Some(Self { width, height, pixels: bytes })
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let at = (y * self.width + x) * 3;

        [self.pixels[at], self.pixels[at + 1], self.pixels[at + 2]]
    }

    /// A part of it. Whatever lies outside is left off.
    pub fn crop(&self, (x, y, width, height): (usize, usize, usize, usize)) -> Self {
        let (left, top) = (x.min(self.width), y.min(self.height));
        let (width, height) = (width.min(self.width - left), height.min(self.height - top));

        let mut pixels = Vec::with_capacity(width * height * 3);

        for row in top..top + height {
            let from = (row * self.width + left) * 3;

            pixels.extend_from_slice(&self.pixels[from..from + width * 3]);
        }

        Self { width, height, pixels }
    }

    /// A smaller copy that fits into this size, every pixel the average of those it stands for.
    pub fn shrunk(&self, width: usize, height: usize) -> Self {
        let scale = (self.width as f32 / width as f32).max(self.height as f32 / height as f32);

        if scale <= 1.0 || self.pixels.is_empty() {
            return self.clone();
        }

        let size = |whole: usize| ((whole as f32 / scale) as usize).max(1);

        let (width, height) = (size(self.width), size(self.height));

        let span = |at: usize, whole: usize, parts: usize| {
            let from = at * whole / parts;

            from..((at + 1) * whole / parts).max(from + 1).min(whole)
        };

        let mut pixels = Vec::with_capacity(width * height * 3);

        for y in 0..height {
            for x in 0..width {
                let mut sums = [0_u32; 3];
                let mut count = 0;

                for row in span(y, self.height, height) {
                    for column in span(x, self.width, width) {
                        for (sum, value) in sums.iter_mut().zip(self.at(column, row)) {
                            *sum += u32::from(value);
                        }

                        count += 1;
                    }
                }

                pixels.extend(sums.map(|sum| (sum / count.max(1)) as u8));
            }
        }

        Self { width, height, pixels }
    }

    /// Writes a PNG. A quick one is large, for files that are read once and thrown away.
    pub fn save(&self, path: &Path, quick: bool) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }

        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), self.width as u32, self.height as u32);

        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(if quick { png::Compression::NoCompression } else { png::Compression::Balanced });

        encoder.write_header()?.write_image_data(&self.pixels)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        // the red part counts columns, the green one rows
        let pixels = (0..4_u8).flat_map(|row| (0..6_u8).flat_map(move |column| [column * 10, row * 10, 0])).collect();

        Frame { width: 6, height: 4, pixels }
    }

    #[test]
    fn grim_output_is_read() {
        let mut bytes = b"P6\n6 4\n255\n".to_vec();

        bytes.extend(&frame().pixels);

        let read = Frame::parse(bytes).unwrap();

        assert_eq!((read.width, read.height, read.at(5, 3)), (6, 4, [50, 30, 0]));
        assert!(Frame::parse(b"P6\n6 4\n255\nshort".to_vec()).is_none());
        assert!(Frame::parse(b"no output".to_vec()).is_none());
    }

    #[test]
    fn a_crop_stays_inside() {
        let part = frame().crop((4, 2, 10, 10));

        assert_eq!((part.width, part.height, part.at(0, 0)), (2, 2, [40, 20, 0]));
    }

    #[test]
    fn shrinking_averages() {
        let small = frame().shrunk(3, 2);

        assert_eq!((small.width, small.height, small.at(0, 0)), (3, 2, [5, 5, 0]));
    }

    #[test]
    fn areas_follow_the_scale_of_the_screen() {
        assert_eq!(Area::new(10.0, 20.0, 30.0, 40.0).times(1.5), (15, 30, 45, 60));
        assert_eq!(Area::new(-10.0, 5.0, 30.0, 40.0).within(100.0, 30.0), Area::new(0.0, 5.0, 20.0, 25.0));
    }
}
