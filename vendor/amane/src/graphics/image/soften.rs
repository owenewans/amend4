use super::Bitmap;

/*
 * blurs the image by averaging each pixel with its neighbours up to
 * radius away, first along rows and then along columns; three rounds
 * of that look close to a gaussian blur
 */
pub fn soften(mut image: Bitmap, radius: u32) -> Bitmap {
    if radius == 0 {
        return image;
    }

    let width = image.width as usize;
    let radius = radius as usize;

    let mut blurred = vec![0; image.pixels.len()];

    for _ in 0..3 {
        let rows = image.pixels.chunks_exact(width * 4);

        for (row, blurred) in rows.zip(blurred.chunks_exact_mut(width * 4)) {
            along_row(row.as_chunks().0, blurred.as_chunks_mut().0, radius);
        }

        along_columns(&blurred, &mut image.pixels, width * 4, radius);
    }

    image
}

/*
 * the sum over the neighbours moves along with the pixel: one comes in, one
 * goes out, so a wide blur costs no more than a small one; past the edge,
 * the edge pixel repeats
 */
fn along_row(row: &[[u8; 4]], blurred: &mut [[u8; 4]], radius: usize) {
    let last = row.len() - 1;
    let count = (radius * 2 + 1) as u32;

    let mut total = row[0].map(|channel| u32::from(channel) * (radius as u32 + 1));

    for ahead in 1..=radius {
        for (sum, channel) in total.iter_mut().zip(row[ahead.min(last)]) {
            *sum += u32::from(channel);
        }
    }

    for (x, blurred) in blurred.iter_mut().enumerate() {
        *blurred = total.map(|sum| (sum / count) as u8);

        let comes = row[(x + radius + 1).min(last)];
        let goes = row[x.saturating_sub(radius)];

        for channel in 0..4 {
            total[channel] += u32::from(comes[channel]);
            total[channel] -= u32::from(goes[channel]);
        }
    }
}

// the same for all columns at once, row after row, the way the pixels lie in memory
fn along_columns(pixels: &[u8], blurred: &mut [u8], row_bytes: usize, radius: usize) {
    let last = pixels.len() / row_bytes - 1;
    let count = (radius * 2 + 1) as u32;

    let row = |y: usize| &pixels[y * row_bytes..(y + 1) * row_bytes];

    let mut totals: Vec<u32> = row(0)
        .iter()
        .map(|&channel| u32::from(channel) * (radius as u32 + 1))
        .collect();

    for ahead in 1..=radius {
        for (sum, &channel) in totals.iter_mut().zip(row(ahead.min(last))) {
            *sum += u32::from(channel);
        }
    }

    for (y, blurred) in blurred.chunks_exact_mut(row_bytes).enumerate() {
        for (blurred, sum) in blurred.iter_mut().zip(&totals) {
            *blurred = (sum / count) as u8;
        }

        let comes = row((y + radius + 1).min(last));
        let goes = row(y.saturating_sub(radius));

        for (sum, (&comes, &goes)) in totals.iter_mut().zip(comes.iter().zip(goes)) {
            *sum += u32::from(comes);
            *sum -= u32::from(goes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::noise;
    use super::*;

    // a hard black to white edge turns into a ramp, and flat areas stay flat
    #[test]
    fn edge_becomes_ramp() {
        let width = 16;

        let mut pixels = Vec::new();

        for x in 0..width {
            let value = if x < width / 2 { 0 } else { 255 };

            pixels.extend([value, value, value, 255]);
        }

        let image = soften(
            Bitmap {
                width,
                height: 1,
                pixels,
            },
            2,
        );

        let red: Vec<u8> = image.pixels.chunks(4).map(|pixel| pixel[0]).collect();

        assert_eq!(red[0], 0);
        assert_eq!(red[15], 255);

        assert!(
            red[7] > 0 && red[8] < 255,
            "the edge should soften: {red:?}"
        );

        assert!(
            red.windows(2).all(|pair| pair[0] <= pair[1]),
            "should only rise: {red:?}"
        );
    }

    // one box blur, each pixel summed up on its own
    fn slowly(image: &Bitmap, radius: i64, step_x: i64, step_y: i64) -> Vec<u8> {
        let width = i64::from(image.width);
        let height = i64::from(image.height);

        let mut blurred = Vec::new();

        for y in 0..height {
            for x in 0..width {
                for channel in 0..4 {
                    let mut total = 0u32;

                    for offset in -radius..=radius {
                        let sample_x = (x + offset * step_x).clamp(0, width - 1);
                        let sample_y = (y + offset * step_y).clamp(0, height - 1);

                        let index = (sample_y * width + sample_x) * 4 + channel;

                        total += u32::from(image.pixels[index as usize]);
                    }

                    blurred.push((total / (radius as u32 * 2 + 1)) as u8);
                }
            }
        }

        blurred
    }

    #[test]
    fn a_moving_sum_gives_the_same_pixels() {
        // the last one is narrower than the blur reaches
        for (width, height, radius) in [(40, 23, 1), (31, 64, 6), (5, 7, 9)] {
            let mut expected = noise(width, height);

            for _ in 0..3 {
                expected.pixels = slowly(&expected, i64::from(radius), 1, 0);
                expected.pixels = slowly(&expected, i64::from(radius), 0, 1);
            }

            let blurred = soften(noise(width, height), radius);

            assert_eq!(blurred.pixels, expected.pixels);
        }
    }
}
