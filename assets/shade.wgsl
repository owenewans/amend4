// The shade over the frozen screen. It leaves a circle free, and areas with round corners.
//
// values[0]: the middle of the circle, its radius, how dark the shade is
// values[1], values[3]: left, top, width and height of an area
// values[2], values[4]: the radius of its corners, how much light it lets through

const AREAS: i32 = 2;

// 0 inside of an edge and 1 outside, with one pixel in between
fn outside(from_edge: f32) -> f32 {
    return clamp(from_edge / max(fwidth(from_edge), 0.0001) + 0.5, 0.0, 1.0);
}

@fragment
fn main(corner: Corner) -> @location(0) vec4<f32> {
    let point = corner.uv * size;

    let circle = values[0];

    let around = outside(length(point - circle.xy) - circle.z);

    var dark = select(circle.w, circle.w * around, circle.z > 0.0);

    for (var index = 0; index < AREAS; index++) {
        let area = values[1 + index * 2];

        let rounding = values[2 + index * 2].x;
        let light = values[2 + index * 2].y;

        let half_size = area.zw / 2.0;

        let away = abs(point - area.xy - half_size) - half_size + rounding;
        let beside = outside(length(max(away, vec2(0.0))) + min(max(away.x, away.y), 0.0) - rounding);

        dark *= 1.0 - light * (1.0 - beside);
    }

    return vec4(0.0, 0.0, 0.0, dark);
}
