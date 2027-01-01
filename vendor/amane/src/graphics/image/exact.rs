use super::Bitmap;

/*
 * a copy of exactly this size, with the image as large as it fits in the middle of it; each
 * pixel is mixed from the ones around it, which keeps edges sharper than averages do
 */
pub fn fitted(image: &Bitmap, width: u32, height: u32) -> Bitmap {
    let (across, down) = (image.width as f32, image.height as f32);

    let scale = f32::min(width as f32 / across, height as f32 / down);

    let columns = weights(image.width, width, scale);
    let rows = weights(image.height, height, scale);

    let pixels: Vec<[f32; 4]> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[red, green, blue, there]| {
            let there = f32::from(*there) / 255.0;

            [
                f32::from(*red) * there,
                f32::from(*green) * there,
                f32::from(*blue) * there,
                there,
            ]
        })
        .collect();

    let wide = image.width as usize;

    let mut flat = Vec::with_capacity(columns.len() * image.height as usize);

    for row in pixels.chunks_exact(wide) {
        flat.extend(columns.iter().map(|column| mixed(column, |at| row[at])));
    }

    let mut made = Vec::with_capacity((width * height * 4) as usize);

    for row in &rows {
        for x in 0..columns.len() {
            let [red, green, blue, there] = mixed(row, |at| flat[at * columns.len() + x]);

            let there = there.clamp(0.0, 1.0);
            let plain = |value: f32| (value / there.max(1e-4)).clamp(0.0, 255.0).round() as u8;

            made.extend([
                plain(red),
                plain(green),
                plain(blue),
                (there * 255.0).round() as u8,
            ]);
        }
    }

    Bitmap {
        width,
        height,
        pixels: made,
    }
}

fn mixed(parts: &[(usize, f32)], pixel: impl Fn(usize) -> [f32; 4]) -> [f32; 4] {
    let mut sum = [0.0; 4];

    for (at, weight) in parts {
        for (sum, value) in sum.iter_mut().zip(pixel(*at)) {
            *sum += value * weight;
        }
    }

    sum
}

// for every new pixel along a side the old ones it is mixed from, and how much of each
fn weights(old: u32, new: u32, scale: f32) -> Vec<Vec<(usize, f32)>> {
    let start = (new as f32 - old as f32 * scale) / 2.0;
    let reach = (1.0 / scale).max(1.0);

    (0..new)
        .map(|pixel| {
            let middle = (pixel as f32 + 0.5 - start) / scale - 0.5;

            let first = (middle - reach * 2.0).ceil() as i64;
            let last = (middle + reach * 2.0).floor() as i64;

            let parts: Vec<(i64, f32)> = (first..=last)
                .map(|at| (at, bell((at as f32 - middle) / reach)))
                .collect();

            let whole: f32 = parts.iter().map(|(_, weight)| weight).sum();

            parts
                .into_iter()
                .filter(|(at, weight)| (0..i64::from(old)).contains(at) && *weight != 0.0)
                .map(|(at, weight)| (at as usize, weight / whole))
                .collect()
        })
        .collect()
}

// catmull-rom
fn bell(far: f32) -> f32 {
    let far = far.abs();

    match far {
        _ if far < 1.0 => (1.5 * far - 2.5) * far * far + 1.0,
        _ if far < 2.0 => ((-0.5 * far + 2.5) * far - 4.0) * far + 2.0,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(width: u32, height: u32) -> Bitmap {
        Bitmap {
            width,
            height,
            pixels: [200, 100, 50, 255].repeat((width * height) as usize),
        }
    }

    #[test]
    fn a_picture_of_the_right_size_stays_as_it_is() {
        let image = Bitmap {
            width: 3,
            height: 2,
            pixels: (0..6)
                .flat_map(|at| [at * 40, 255 - at * 40, 7, 255])
                .collect(),
        };

        assert_eq!(fitted(&image, 3, 2).pixels, image.pixels);
    }

    #[test]
    fn a_wide_picture_lies_in_the_middle() {
        let made = fitted(&plain(40, 20), 10, 10);

        let at = |x: usize, y: usize| &made.pixels[(y * 10 + x) * 4..][..4];

        assert_eq!((made.width, made.height), (10, 10));
        assert_eq!(at(5, 5), [200, 100, 50, 255]);
        assert_eq!((at(5, 0)[3], at(5, 9)[3]), (0, 0));
    }
}
