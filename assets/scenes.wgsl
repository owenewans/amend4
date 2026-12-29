// The scenes behind the desktop: flat areas in the colours of the theme that never end in any
// direction. Everything is measured in heights of the screen.
//
// values[0]  which scene, seconds, and how far the scene has been moved across and down
// values[1..] the colours, from the ground up. The last parts of the first three say how large the
//             scene is drawn, and where on the screen its corner is then

const TAU: f32 = 6.2831853;

fn random(cell: vec2<f32>, salt: f32) -> f32 {
    let p = fract(vec3<f32>(cell.xyx + salt * 17.31) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);

    return fract((q.x + q.y) * q.z);
}

fn tone(index: i32) -> vec3<f32> {
    return values[1 + clamp(index, 0, 6)].rgb;
}

// up the tones and down again, so that neighbours are never far apart
fn wander(count: f32, tones: f32) -> i32 {
    let turn = 2.0 * (tones - 1.0);
    let at = count - floor(count / turn) * turn;

    return i32(min(at, turn - at) + 0.5);
}

// ridges behind each other, each in front of the one above it
fn waves(p: vec2<f32>, seconds: f32) -> vec3<f32> {
    let apart = 0.17;
    let soft = fwidth(p.y);

    var color = tone(0);

    let first = floor(p.y / apart);

    for (var next = -2.0; next <= 2.0; next += 1.0) {
        let ridge = first + next;
        let seed = vec2<f32>(ridge, 3.0);

        let way = select(-1.0, 1.0, random(seed, 1.0) > 0.5);
        let x = p.x + way * seconds * (0.006 + 0.01 * random(seed, 2.0)) + random(seed, 3.0) * 40.0;

        let long = 1.1 + 0.9 * random(seed, 4.0);

        let rise = sin(x * TAU / long) * 0.085 + sin(x * TAU / (long * 0.43) + ridge) * 0.03;

        let edge = ridge * apart + rise + 0.09;

        color = mix(color, tone(wander(ridge, 5.0)), smoothstep(-soft, soft, p.y - edge));
    }

    return color;
}

// how far the edge of a shape is from its middle in this direction
fn reach(kind: f32, angle: f32) -> f32 {
    if (kind < 0.3) {
        return 0.93 + 0.07 * cos(angle * 12.0);
    }

    if (kind < 0.55) {
        return 0.86 + 0.14 * cos(angle * 6.0);
    }

    if (kind < 0.8) {
        return 0.8 + 0.2 * abs(cos(angle * 2.0)) * 1.0;
    }

    return 0.9 + 0.1 * cos(angle * 8.0);
}

// large shapes on a flat ground that turn slowly
fn shapes(p: vec2<f32>, seconds: f32) -> vec3<f32> {
    let apart = 0.52;
    let soft = fwidth(p.y);

    var color = tone(0);

    let home = floor(p / apart);

    for (var y = -1.0; y <= 1.0; y += 1.0) {
        for (var x = -1.0; x <= 1.0; x += 1.0) {
            let cell = home + vec2<f32>(x, y);

            // some places stay empty
            if (random(cell, 1.0) < 0.22) {
                continue;
            }

            let shift = vec2<f32>(random(cell, 2.0), random(cell, 3.0)) - 0.5;
            let middle = (cell + 0.5 + shift * 0.5) * apart;

            let away = p - middle;
            let size = apart * (0.18 + 0.3 * random(cell, 4.0));

            let way = select(-1.0, 1.0, random(cell, 5.0) > 0.5);
            let angle = atan2(away.y, away.x) + seconds * way * 0.05 + random(cell, 6.0) * TAU;

            let edge = length(away) - size * reach(random(cell, 7.0), angle);

            let shade = 1 + i32(floor(random(cell, 8.0) * 5.99));

            color = mix(color, tone(shade), 1.0 - smoothstep(-soft, soft, edge));
        }
    }

    return color;
}

// a landscape seen from above, with a flat tone for every height
fn contours(p: vec2<f32>, seconds: f32) -> vec3<f32> {
    let t = seconds * 0.02;

    var height = sin(p.x * 1.7 + t) + sin(p.y * 2.3 - t * 1.3);

    height += 0.8 * sin(p.x * 2.9 - p.y * 1.9 + t * 0.7 + 1.0);
    height += 0.5 * sin(p.x * 1.1 + p.y * 4.1 - t * 1.1 + 2.0);
    height += 0.35 * sin(p.x * 5.3 - p.y * 3.1 + t * 1.9);

    let level = height * 1.9 + 20.0;

    let whole = floor(level);
    let soft = clamp(fwidth(level), 0.0001, 0.5);
    let part = smoothstep(1.0 - soft, 1.0, level - whole);

    return mix(tone(wander(whole, 5.0)), tone(wander(whole + 1.0, 5.0)), part);
}

@fragment
fn main(corner: Corner) -> @location(0) vec4<f32> {
    let corner_at = vec2<f32>(values[2].w, values[3].w);

    let p = ((corner.uv * size) / size.y - corner_at) / values[1].w + values[0].zw;

    let seconds = values[0].y;

    if (values[0].x < 0.5) {
        return vec4<f32>(waves(p, seconds), 1.0);
    }

    if (values[0].x < 1.5) {
        return vec4<f32>(shapes(p, seconds), 1.0);
    }

    return vec4<f32>(contours(p, seconds), 1.0);
}
