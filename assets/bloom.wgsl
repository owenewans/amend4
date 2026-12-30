// A hole in the Material shape the lock lies on, and the rings in front of its edge. It is drawn
// twice: first the rings, and then as a mask that takes away the hole.
//
// values[0]: the middle, the kind of shape, how many lobes, rays or leaves it has
// values[1]: the radius of the hole, its turn, and 1 for the mask
// values[2], values[4]: the radius and the turn of a ring, the lower one first
// values[3], values[5]: its colour

const TAU = 6.283185307;

// the same shapes as in shapes.rs: the distance to the edge, clockwise from the top
fn reach(kind: f32, count: f32, angle: f32) -> f32 {
    switch i32(kind) {
        case 1: {
            let depth = 0.55 / count;

            return (1.0 + depth * cos(angle * count)) / (1.0 + depth);
        }
        case 2: {
            let wave = 0.5 + 0.5 * cos(angle * count);

            return 0.8 + 0.2 * pow(wave, 1.5);
        }
        case 3: {
            let turn = TAU / count;
            let away = angle + turn / 2.0 - turn * floor((angle + turn / 2.0) / turn) - turn / 2.0;

            let radius = max(sin(turn / 2.0), 0.38) * 0.72;
            let middle = 1.0 - radius;

            let side = middle * sin(away);

            return middle * cos(away) + sqrt(max(radius * radius - side * side, 0.0));
        }
        default: {
            return 1.0;
        }
    }
}

// how much of a pixel lies inside of the shape
fn inside(point: vec2<f32>, radius: f32, turn: f32) -> f32 {
    let away = length(point);
    let angle = atan2(point.x, -point.y);

    let from_edge = away - radius * reach(values[0].z, values[0].w, angle - turn);

    // one pixel is half covered, and next to the middle the angle changes too fast to tell
    let covered = clamp(0.5 - from_edge / max(fwidth(from_edge), 0.0001), 0.0, 1.0);

    return select(covered, 1.0, away < radius * 0.25);
}

@fragment
fn main(corner: Corner) -> @location(0) vec4<f32> {
    let point = corner.uv * size - values[0].xy;

    let hole = inside(point, values[1].x, values[1].y);

    let lower = inside(point, values[2].x, values[2].y) * values[3].w;
    let upper = inside(point, values[4].x, values[4].y) * values[5].w;

    if values[1].z > 0.5 {
        return vec4(0.0, 0.0, 0.0, select(0.0, hole, values[1].x > 0.0));
    }

    let alpha = upper + lower * (1.0 - upper);

    let color = values[5].rgb * upper + values[3].rgb * lower * (1.0 - upper);

    return vec4(color / max(alpha, 0.0001), alpha);
}
