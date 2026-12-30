use super::Bitmap;

/*
 * scales the image down until it only just covers width by height, each
 * new pixel the average of the pixels it stands for; an image already that
 * small is left as it is
 */
pub fn to_cover(image: Bitmap, width: u32, height: u32) -> Bitmap {
    let scale_x = width as f32 / image.width as f32;
    let scale_y = height as f32 / image.height as f32;

    let scale = f32::max(scale_x, scale_y);

    if scale >= 1.0 {
        return image;
    }

    let new_width = ((image.width as f32 * scale).ceil() as u32).max(1);
    let new_height = ((image.height as f32 * scale).ceil() as u32).max(1);

    let columns: Vec<(usize, usize)> = (0..new_width)
        .map(|x| stands_for(x, image.width, new_width))
        .collect();

    let mut pixels = Vec::with_capacity((new_width * new_height * 4) as usize);

    let mut totals = vec![[0u32; 4]; new_width as usize];

    for y in 0..new_height {
        let (top, bottom) = stands_for(y, image.height, new_height);

        totals.fill([0; 4]);

        for row in rows(&image).skip(top).take(bottom - top) {
            for (total, &(left, right)) in totals.iter_mut().zip(&columns) {
                for pixel in &row[left..right] {
                    for (sum, channel) in total.iter_mut().zip(pixel) {
                        *sum += u32::from(*channel);
                    }
                }
            }
        }

        for (total, (left, right)) in totals.iter().zip(&columns) {
            let count = ((right - left) * (bottom - top)) as u32;

            pixels.extend(total.map(|sum| (sum / count) as u8));
        }
    }

    Bitmap {
        width: new_width,
        height: new_height,
        pixels,
    }
}

// the old pixels one new pixel is the average of, along one side
fn stands_for(new: u32, old_side: u32, new_side: u32) -> (usize, usize) {
    let first = new * old_side / new_side;
    let end = ((new + 1) * old_side / new_side).max(first + 1);

    (first as usize, end as usize)
}

fn rows(image: &Bitmap) -> impl Iterator<Item = &[[u8; 4]]> {
    image
        .pixels
        .chunks_exact(image.width as usize * 4)
        .map(|row| row.as_chunks().0)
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

            let small = to_cover(noise(width, height), 20, 15);

            assert!(small.width >= 20 && small.height >= 15);
            assert_eq!(small.pixels, slowly(&image, small.width, small.height));
        }

        assert_eq!(to_cover(noise(8, 8), 20, 15).width, 8);
    }
}
