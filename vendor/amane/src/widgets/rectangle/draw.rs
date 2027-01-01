use std::sync::Arc;

use crate::animation::moving;
use crate::graphics::image::{Kept, Picture};
use crate::graphics::{Area, Corners, Renderer, image, reads_time};
use crate::input::Target;
use crate::style::Kind;
use crate::{Fill, Image, Size, Widget};

use super::{Rectangle, child, corners, targets, transform};

impl Widget for Rectangle {
    fn width(&self) -> Size {
        self.width
    }

    fn height(&self) -> Size {
        self.height
    }

    fn draw(&self, renderer: &mut Renderer, area: Area) {
        let local = transform::local(self, area);

        renderer.transformed(local, |renderer| draw_in_place(self, renderer, area));
    }

    fn collect_targets(&self, area: Area, targets: &mut Vec<Target>) {
        targets::collect_targets(self, area, targets);
    }
}

// the drawing as if the rectangle were not rotated, scaled or moved
fn draw_in_place(rectangle: &Rectangle, renderer: &mut Renderer, area: Area) {
    let radius = corners::resolve(rectangle.rounding, area);

    renderer.blur(area, radius, rectangle.blur);

    // the rectangle holding a mask is still drawing into this renderer, so the cut lands in it
    if let Fill::Mask = rectangle.fill {
        renderer.cut(area, radius, rectangle.opacity);
    }

    // the same for a shader that is a mask
    if let Some(shader) = rectangle
        .shader
        .as_ref()
        .filter(|_| rectangle.shader_erases)
    {
        renderer.erasing_shader(area, shader, &rectangle.shader_values);
    }

    // collected apart, so a mask inside this rectangle cuts no further than its edge
    let mut group = renderer.group();

    paint(rectangle, &mut group, area, radius);

    renderer.blend(group, rectangle.opacity);
}

fn paint(rectangle: &Rectangle, renderer: &mut Renderer, area: Area, radius: Corners) {
    drop_shadow(rectangle, renderer, area, radius);

    match &rectangle.fill {
        Fill::Color(color) => renderer.rectangle(area, *color, radius),
        Fill::Gradient(gradient) => renderer.gradient(area, gradient, radius),
        Fill::Image(image) => paint_image(image, renderer, area, radius),

        // the cut was already made in the rectangle holding this one
        Fill::Mask => {}
    }

    if let Some(shader) = rectangle
        .shader
        .as_ref()
        .filter(|_| !rectangle.shader_erases)
    {
        renderer.shader(area, shader, radius, &rectangle.shader_values);

        // the shader's time moves on, so the window keeps drawing new frames
        if reads_time(shader) {
            moving::set();
        }
    }

    inner_shadow(rectangle, renderer, area, radius);

    renderer.border(
        area,
        radius,
        rectangle.border_thickness,
        rectangle.border_color,
    );

    let Some(child) = &rectangle.child else {
        return;
    };

    let child_area = child::area(rectangle, child.as_ref(), area);

    if !rectangle.clip {
        child.draw(renderer, child_area);

        return;
    }

    let mut inside = renderer.group();

    child.draw(&mut inside, child_area);

    renderer.clip(inside, area, radius);
}

fn paint_image(fill: &Image, renderer: &mut Renderer, area: Area, radius: Corners) {
    if fill.sharp
        && let Some((whole, width, height)) = renderer.whole(area)
    {
        let exact = image::load(&fill.path, Kept::Exact(width, height), fill.blur);

        if let Some(image) = exact.or_else(|| meanwhile(fill)) {
            renderer.image(whole, radius, image, whole, fill.flipped);
        }

        return;
    }

    let kept = fill
        .thumbnail
        .map_or(Kept::Whole, |(width, height)| Kept::Cover(width, height));

    let shown = image::load(&fill.path, kept, fill.blur);

    let shown = if fill.sharp {
        shown.or_else(|| meanwhile(fill))
    } else {
        shown
    };

    // still decoding, or unreadable
    let Some(image) = shown else {
        return;
    };

    let image_width = image.width() as f32;
    let image_height = image.height() as f32;

    let placement = fill.fit.place(area, image_width, image_height);

    renderer.image(area, radius, image, placement, fill.flipped);
}

fn meanwhile(fill: &Image) -> Option<Arc<Picture>> {
    image::like(&fill.path).or_else(|| image::like(fill.before.as_ref()?))
}

// drawn before the fill, so the fill covers the part under the rectangle
pub fn drop_shadow(rectangle: &Rectangle, renderer: &mut Renderer, area: Area, radius: Corners) {
    let Some(shadow) = &rectangle.shadow else {
        return;
    };

    if shadow.kind != Kind::Drop {
        return;
    }

    let shadow_area = shadow.place(area);

    renderer.shadow(shadow_area, radius, shadow.tint(), shadow.blur);
}

// drawn over the fill but under the border and child
pub fn inner_shadow(rectangle: &Rectangle, renderer: &mut Renderer, area: Area, radius: Corners) {
    let Some(shadow) = &rectangle.shadow else {
        return;
    };

    if shadow.kind != Kind::Inner {
        return;
    }

    let hole = shadow.place(area);

    renderer.inner_shadow(area, hole, radius, shadow.tint(), shadow.blur);
}
