// rounded rectangles for quads.wgsl and passes.wgsl, which are read after this file

// how far point is from the rounded rectangle's edge, below zero inside
fn distance_to_rounded_rectangle(
    point: vec2<f32>,
    position: vec2<f32>,
    size: vec2<f32>,
    radius: vec4<f32>,
) -> f32 {
    let half_size = size * 0.5;
    let middle = position + half_size;

    let from_middle = point - middle;

    // the corner of the quarter the point is in, y grows downward
    let on_right = from_middle.x > 0.0;
    let on_bottom = from_middle.y > 0.0;

    let top_radius = select(radius.x, radius.y, on_right);
    let bottom_radius = select(radius.w, radius.z, on_right);
    let corner_radius = select(top_radius, bottom_radius, on_bottom);

    // a corner can't be rounder than half the shorter side
    let safe_radius = clamp(corner_radius, 0.0, min(half_size.x, half_size.y));

    // how far past the edge on each side, with the edge pulled in by the corner
    let past_edge = abs(from_middle) - half_size + safe_radius;

    let inside = min(max(past_edge.x, past_edge.y), 0.0);
    let outside = length(max(past_edge, vec2<f32>(0.0)));

    return inside + outside - safe_radius;
}

// how much of the pixel the shape covers, 0 to 1
fn coverage(distance: f32) -> f32 {
    return clamp(0.5 - distance, 0.0, 1.0);
}
