use std::borrow::Cow;

use vello::wgpu::{
    Device, ErrorFilter, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo,
    Texture, TextureAspect, TextureDescriptor, TextureDimension, TextureFormat,
};

use crate::graphics::image::{Bitmap, Picture};

use super::wait::wait;
use super::{shared, texture};

// so many bytes at a time, since nothing else can be sent to the gpu during a write
const WRITE: usize = 4 * 1024 * 1024;

/*
 * an image as a gpu texture with every smaller size prepared too, so a big
 * icon shrunk into a small slot still looks smooth; colors are premultiplied,
 * which keeps soft edges from picking up dark fringes when they blend
 */
pub fn upload(device: &Device, queue: &Queue, image: &Bitmap) -> Texture {
    let mut width = image.width();
    let mut height = image.height();

    let refused = device.push_error_scope(ErrorFilter::Validation);
    let no_room = device.push_error_scope(ErrorFilter::OutOfMemory);

    let texture = device.create_texture(&TextureDescriptor {
        label: None,
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: width.max(height).ilog2() + 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: texture::PICTURE,
        view_formats: &[],
    });

    let no_room = wait(no_room.pop());
    let refused = wait(refused.pop());

    /*
     * a window with a broken texture in it shows nothing at all, so an image the gpu
     * does not take is left out: a clear pixel stands in for it
     */
    if let Some(error) = no_room.or(refused)
        && (width, height) != (1, 1)
    {
        eprintln!("amane: an image of {width} by {height} is left out: {error}");

        return upload(device, queue, &Bitmap::empty());
    }

    let mut pixels = premultiplied(&image.pixels);

    for level in 0..texture.mip_level_count() {
        write(queue, &texture, level, &pixels, width, height);

        if width == 1 && height == 1 {
            break;
        }

        pixels = Cow::Owned(halve(&pixels, width, height));

        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }

    texture
}

// from any thread, before a window asks for the image; without a gpu yet it waits for one that does
pub fn send(image: &Picture) {
    let Some((device, queue)) = shared::sender() else {
        return;
    };

    image.texture(|bitmap| upload(&device, &queue, bitmap));
}

fn write(queue: &Queue, texture: &Texture, level: u32, pixels: &[u8], width: u32, height: u32) {
    let row = width as usize * 4;

    let rows = (WRITE / row).max(1);

    for (index, pixels) in pixels.chunks(rows * row).enumerate() {
        let target = TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: Origin3d {
                x: 0,
                y: (index * rows) as u32,
                z: 0,
            },
            aspect: TextureAspect::All,
        };

        let height = (pixels.len() / row) as u32;

        let layout = TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        };

        let extent = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        queue.write_texture(target, pixels, layout, extent);
    }

    debug_assert_eq!(pixels.len(), row * height as usize);
}

// most images have nothing see-through, and those stay as they are
fn premultiplied(pixels: &[u8]) -> Cow<'_, [u8]> {
    let solid = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255);

    if solid {
        return Cow::Borrowed(pixels);
    }

    let mut pixels = pixels.to_vec();

    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);

        for channel in &mut pixel[..3] {
            *channel = (u16::from(*channel) * alpha / 255) as u8;
        }
    }

    Cow::Owned(pixels)
}

// each pixel of the half size image is the average of the two by two it covers
fn halve(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let half_width = (width / 2).max(1) as usize;
    let half_height = (height / 2).max(1) as usize;

    let pixels: &[[u8; 4]] = pixels.as_chunks().0;

    let row = |y: usize| &pixels[y * width as usize..(y + 1) * width as usize];

    let mut half = Vec::with_capacity(half_width * half_height * 4);

    for y in 0..half_height {
        // a side of a single pixel repeats it
        let top = row(y * 2);
        let bottom = row((y * 2 + 1).min(height as usize - 1));

        let step = if width == 1 { 1 } else { 2 };

        for (top, bottom) in top.chunks_exact(step).zip(bottom.chunks_exact(step)) {
            for channel in 0..4 {
                let total = u16::from(top[0][channel])
                    + u16::from(top[step - 1][channel])
                    + u16::from(bottom[0][channel])
                    + u16::from(bottom[step - 1][channel]);

                half.push((total / 4) as u8);
            }
        }
    }

    half
}

#[cfg(test)]
mod tests {
    use vello::wgpu::{DeviceDescriptor, Instance, InstanceDescriptor, RequestAdapterOptions};

    use super::*;
    use crate::graphics::image::tests::noise;

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn what_the_gpu_refuses_is_left_out() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = wait(instance.request_adapter(&RequestAdapterOptions::default()))
            .expect("failed to find a gpu");
        let (device, queue) =
            wait(adapter.request_device(&DeviceDescriptor::default())).expect("failed to open gpu");

        let longest = device.limits().max_texture_dimension_2d;

        let width = |width| upload(&device, &queue, &noise(width, 2)).width();

        // the default handler of errors would panic
        assert_eq!(width(longest), longest);
        assert_eq!(width(longest + 1), 1);
    }

    // the way it says it is done, one new pixel at a time
    fn slowly(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
        let mut half = Vec::new();

        for y in 0..(height / 2).max(1) {
            for x in 0..(width / 2).max(1) {
                for channel in 0..4 {
                    let mut total = 0u32;

                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let source_x = (x * 2 + dx).min(width - 1);
                        let source_y = (y * 2 + dy).min(height - 1);

                        let index = ((source_y * width + source_x) * 4 + channel) as usize;

                        total += u32::from(pixels[index]);
                    }

                    half.push((total / 4) as u8);
                }
            }
        }

        half
    }

    #[test]
    fn halves_every_shape_the_same_way() {
        for (width, height) in [(8, 6), (9, 7), (1, 5), (5, 1), (2, 3), (1, 1)] {
            let image = noise(width, height);

            assert_eq!(
                halve(&image.pixels, width, height),
                slowly(&image.pixels, width, height),
                "{width} by {height}"
            );
        }
    }

    #[test]
    fn only_see_through_pixels_are_changed() {
        let solid = [10, 20, 30, 255, 40, 50, 60, 255];

        assert!(matches!(premultiplied(&solid), Cow::Borrowed(_)));

        assert_eq!(
            *premultiplied(&[100, 200, 50, 128, 1, 2, 3, 255]),
            [50, 100, 25, 128, 1, 2, 3, 255]
        );
    }
}
