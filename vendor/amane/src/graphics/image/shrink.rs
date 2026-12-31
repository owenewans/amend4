use super::{Bitmap, LONGEST_SIDE};

/*
 * how large the copy of an image is that covers a size, if one is asked for: no larger
 * than it needs to be, no larger than the image, and never too large for the gpu, which
 * a long picture would be otherwise
 */
pub fn size((width, height): (u32, u32), cover: Option<(u32, u32)>) -> (u32, u32) {
    let covers = cover.map_or(1.0, |(across, down)| {
        f32::max(across as f32 / width as f32, down as f32 / height as f32)
    });

    let fits = LONGEST_SIDE as f32 / width.max(height) as f32;

    let scale = f32::min(covers, fits);

    if scale >= 1.0 {
        return (width, height);
    }

    let side = |side: u32| ((side as f32 * scale).ceil() as u32).clamp(1, LONGEST_SIDE);

    (side(width), side(height))
}

pub fn shrink(image: Bitmap, size: (u32, u32)) -> Bitmap {
    if size == (image.width, image.height) {
        return image;
    }

    let mut small = Shrinker::new((image.width, image.height), size);

    for row in image.pixels.chunks_exact(image.width as usize * 4) {
        small.add(row.as_chunks().0);
    }

    small
        .done()
        .expect("failed to shrink an image: rows are missing")
}

/*
 * makes the small copy out of the rows of an image, which come one after another; each new
 * pixel is the average of the pixels it stands for
 */
pub struct Shrinker {
    old_height: u32,

    width: u32,
    height: u32,

    // the old pixels along a row that each new one stands for
    columns: Vec<(usize, usize)>,

    // the new row under way, and how many old ones are in it so far
    totals: Vec<[u32; 4]>,
    rows: u32,

    pixels: Vec<u8>,
}

impl Shrinker {
    pub fn new((old_width, old_height): (u32, u32), (width, height): (u32, u32)) -> Self {
        Self {
            old_height,

            width,
            height,

            columns: (0..width)
                .map(|x| stands_for(x, old_width, width))
                .collect(),

            totals: vec![[0; 4]; width as usize],
            rows: 0,

            pixels: Vec::with_capacity(width as usize * height as usize * 4),
        }
    }

    pub fn add(&mut self, row: &[[u8; 4]]) {
        for (total, &(left, right)) in self.totals.iter_mut().zip(&self.columns) {
            for pixel in &row[left..right] {
                for (sum, channel) in total.iter_mut().zip(pixel) {
                    *sum += u32::from(*channel);
                }
            }
        }

        self.rows += 1;

        let y = self.pixels.len() / (self.width as usize * 4);

        let (top, bottom) = stands_for(y as u32, self.old_height, self.height);

        if self.rows < (bottom - top) as u32 {
            return;
        }

        for (total, (left, right)) in self.totals.iter().zip(&self.columns) {
            let count = (right - left) as u32 * self.rows;

            self.pixels.extend(total.map(|sum| (sum / count) as u8));
        }

        self.totals.fill([0; 4]);
        self.rows = 0;
    }

    // none when the image ended early
    pub fn done(self) -> Option<Bitmap> {
        let whole = self.width as usize * self.height as usize * 4;

        (self.pixels.len() == whole).then_some(Bitmap {
            width: self.width,
            height: self.height,
            pixels: self.pixels,
        })
    }
}

// the old pixels one new pixel is the average of, along one side
fn stands_for(new: u32, old_side: u32, new_side: u32) -> (usize, usize) {
    let edge = |new: u32| (u64::from(new) * u64::from(old_side) / u64::from(new_side)) as usize;

    let first = edge(new);

    (first, edge(new + 1).max(first + 1))
}

#[cfg(test)]
mod tests {
    use super::super::tests::noise;
    use super::*;

    // the way it says it is done, one new pixel at a time
    fn slowly(image: &Bitmap, new_width: u32, new_height: u32) -> Vec<u8> {
        let mut pixels = Vec::new();

        for y in 0..new_height {
            let (top, bottom) = stands_for(y, image.height, new_height);

            for x in 0..new_width {
                let (left, right) = stands_for(x, image.width, new_width);

                for channel in 0..4 {
                    let mut total = 0u32;

                    for old_y in top..bottom {
                        for old_x in left..right {
                            let index = (old_y * image.width as usize + old_x) * 4 + channel;

                            total += u32::from(image.pixels[index]);
                        }
                    }

                    let count = ((right - left) * (bottom - top)) as u32;

                    pixels.push((total / count) as u8);
                }
            }
        }

        pixels
    }

    #[test]
    fn every_pixel_is_the_average_of_those_it_stands_for() {
        for (width, height) in [(97, 61), (64, 200), (33, 33)] {
            let image = noise(width, height);

            let size = size((width, height), Some((20, 15)));

            let small = shrink(noise(width, height), size);

            assert!(small.width >= 20 && small.height >= 15);
            assert_eq!(small.pixels, slowly(&image, small.width, small.height));
        }

        assert_eq!(size((8, 8), Some((20, 15))), (8, 8));
    }

    #[test]
    fn no_copy_is_too_large_for_the_gpu() {
        // a long screenshot, whose copy would be 640 by 11852
        assert_eq!(size((1080, 20_000), Some((640, 240))), (443, LONGEST_SIDE));
        assert_eq!(size((60_000, 900), Some((640, 240))), (LONGEST_SIDE, 123));

        // a large photo is only made as small as it has to be
        assert_eq!(size((12_000, 8000), Some((640, 240))), (640, 427));
        assert_eq!(size((12_000, 8000), None), (LONGEST_SIDE, 5462));
        assert_eq!(size((LONGEST_SIDE, 4000), None), (LONGEST_SIDE, 4000));

        for height in LONGEST_SIDE..LONGEST_SIDE + 3000 {
            let (width, height) = size((640, height), Some((640, 240)));

            assert!(width <= 640 && height == LONGEST_SIDE);
        }
    }

    #[test]
    fn half_an_image_is_none() {
        let mut small = Shrinker::new((4, 4), (2, 2));

        for _ in 0..3 {
            small.add(&[[9; 4]; 4]);
        }

        assert!(small.done().is_none());
    }
}
