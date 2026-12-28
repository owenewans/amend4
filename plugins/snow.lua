-- Snow that falls over the screen, lies down on the shell and hangs from it as ice.
-- For keys: amend4 plugin snow toggle, amend4 plugin snow shake

amend4.plugin { name = amend4.t("Snow", "Снег"), icon = "ac_unit" }

amend4.option { id = "flakes", name = amend4.t("Snowflakes", "Снежинки"), default = 50, min = 5, max = 100, step = 5 }
amend4.option { id = "speed", name = amend4.t("Speed", "Скорость"), default = 50, min = 10, max = 200, step = 10 }
amend4.option { id = "wind", name = amend4.t("Wind", "Ветер"), default = 20, min = -100, max = 100, step = 10 }
amend4.option { id = "lies", name = amend4.t("Lies on the shell", "Ложится на оболочку"), default = true }
amend4.option { id = "front", name = amend4.t("Over the windows", "Поверх окон"), default = true }
amend4.option {
    id = "when",
    name = amend4.t("Falls", "Идёт"),
    default = "always",
    choices = {
        { "always", amend4.t("Always", "Всегда") },
        { "weather", amend4.t("When it snows outside", "Когда снег на улице") },
    },
}

local shader = [[
const SNOW = vec3<f32>(1.0, 1.0, 1.0);

fn random(cell: vec2<f32>, salt: f32) -> f32 {
    let p = fract(vec3<f32>(cell.xyx + salt * 17.31) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = p + dot(p, p.yzx + 33.33);

    return fract((q.x + q.y) * q.z);
}

fn noise(x: f32, salt: f32) -> f32 {
    let whole = floor(x);
    let part = fract(x);

    return mix(random(vec2<f32>(whole, 1.0), salt), random(vec2<f32>(whole + 1.0, 1.0), salt), part * part * (3.0 - 2.0 * part));
}

// one sheet of flakes. the near ones are larger, faster and have arms
fn flakes(p: vec2<f32>, seconds: f32, near: f32) -> f32 {
    let cell = 54.0 + near * 44.0;

    var q = p;

    q.x -= seconds * values[1].z * (22.0 + near * 26.0);

    let column = floor(q.x / cell);

    q.y -= seconds * values[1].y * (44.0 + near * 34.0) * (0.85 + 0.3 * random(vec2<f32>(column, near), 5.0));
    q.y += random(vec2<f32>(column, near), 1.0) * 4000.0;

    let home = vec2<f32>(column, floor(q.y / cell));
    let chance = random(home, 2.0 + near);

    if (chance > values[1].x) {
        return 0.0;
    }

    let sway = 0.1 * sin(seconds * (0.5 + chance) + chance * 40.0);
    let spot = vec2<f32>(0.3 + 0.4 * random(home, 3.0) + sway, 0.3 + 0.4 * random(home, 4.0));

    let away = (fract(q / cell) - spot) * cell;
    let far = length(away);

    let large = (1.0 + near * 0.95) * (0.7 + 0.6 * random(home, 6.0));

    let angle = atan2(away.y, away.x) + seconds * (chance - 0.5) * 1.6;
    let arms = smoothstep(2.0, 4.0, near) * 0.3 * cos(angle * 6.0);

    return smoothstep(0.8, -0.8, far - large * (1.0 + arms));
}

// what has come down on an edge: y goes down, and the edge falls away at its round corners
fn heap(p: vec2<f32>, ledge: vec4<f32>, deep: f32) -> vec2<f32> {
    let along = p.x - ledge.x;
    let end = min(along, ledge.z - along);

    if (end < 0.0 || p.y < ledge.y - 60.0 || p.y > ledge.y + ledge.w + 12.0) {
        return vec2<f32>(0.0);
    }

    let out = max(ledge.w - end, 0.0);
    let surface = ledge.y + ledge.w - sqrt(max(ledge.w * ledge.w - out * out, 0.0));

    let seed = ledge.x * 0.37 + ledge.y;

    let taper = smoothstep(0.0, 34.0, end);
    let bumps = 4.0 + 7.0 * noise(p.x * 0.017 + seed, 1.0) + 3.0 * noise(p.x * 0.06 + seed, 2.0);
    let drops = 1.0 + 3.0 * noise(p.x * 0.07 + seed, 3.0);

    let top = surface - bumps * taper * deep;
    let bottom = surface + drops * taper * min(deep, 1.0);

    let inside = smoothstep(top - 0.7, top + 0.7, p.y) * smoothstep(bottom + 0.7, bottom - 0.7, p.y);

    return vec2<f32>(inside, clamp((p.y - top) / max(bottom - top, 1.0), 0.0, 1.0));
}

// ice under an edge
fn ice(p: vec2<f32>, ledge: vec4<f32>, deep: f32) -> vec2<f32> {
    let radius = -1.0 - ledge.w;
    let along = p.x - ledge.x;
    let end = min(along, ledge.z - along);

    if (end < 0.0 || p.y < ledge.y - radius - 4.0 || p.y > ledge.y + 34.0) {
        return vec2<f32>(0.0);
    }

    let out = max(radius - end, 0.0);
    let surface = ledge.y - radius + sqrt(max(radius * radius - out * out, 0.0));

    let below = p.y - surface;

    let rim = 1.0 + 1.6 * noise(p.x * 0.05, 7.0);
    var inside = smoothstep(rim * deep + 0.6, rim * deep - 0.6, below);

    let wide = 11.0;
    let home = floor(p.x / wide);

    let chance = random(vec2<f32>(home, 3.0), 8.0);
    let crowd = smoothstep(0.35, 0.8, noise(home * 0.16, 9.0));

    let long = (4.0 + 24.0 * chance * chance) * crowd * deep;
    let middle = (home + 0.35 + 0.3 * random(vec2<f32>(home, 5.0), 9.0)) * wide;

    let half_wide = 2.6 * (1.0 - below / max(long, 0.01));

    if (long > 3.0 && below < long) {
        inside = max(inside, smoothstep(0.6, -0.6, abs(p.x - middle) - half_wide));
    }

    inside *= smoothstep(-1.2, 0.0, below) * smoothstep(0.0, 10.0, end);

    return vec2<f32>(inside, clamp(below / 26.0, 0.0, 1.0));
}

@fragment
fn main(corner: Corner) -> @location(0) vec4<f32> {
    let p = corner.uv * size;
    let seconds = values[0].x;

    // on light surfaces only a blue shade can be seen
    let shade = mix(vec3<f32>(0.66, 0.79, 0.95), vec3<f32>(0.80, 0.89, 1.0), values[0].w);
    let light = mix(vec3<f32>(0.86, 0.93, 1.0), SNOW, values[0].w);

    var alpha = 0.0;

    for (var near = 0.0; near < 5.0; near += 1.0) {
        alpha = max(alpha, flakes(p, seconds, near) * (0.55 + 0.09 * near));
    }

    var color = light;

    // it takes a while to come down
    let grown = values[1].w * (0.4 + 0.6 * smoothstep(0.0, 240.0, values[0].y - values[2].x));

    if (grown > 0.0) {
        for (var index = 0; index < i32(values[0].z); index += 1) {
            let ledge = values[5 + index];

            var found = vec2<f32>(0.0);

            if (ledge.w < 0.0) {
                found = ice(p, ledge, grown);
            } else {
                found = heap(p, ledge, grown * select(1.0, 2.6, index == 0));
            }

            if (found.x > 0.0) {
                color = mix(color, mix(light, shade, found.y), found.x);
                alpha = max(alpha, found.x * select(1.0, 0.92 - 0.3 * found.y, ledge.w < 0.0));
            }
        }
    }

    return vec4<f32>(color, alpha);
}
]]

local on = amend4.store.on ~= false
local falls = false
local shaken = 0

local function snowing()
    if amend4.options.when == "always" then
        return true
    end

    return amend4.state("weather").snow == true
end

local scene = amend4.scene { shader = shader, visible = false }

local function show()
    local options = amend4.options
    local now = on and snowing()

    -- it lies on nothing when it begins
    if now ~= falls then
        shaken = 0
        falls = now
    end

    scene:set {
        visible = now,
        layer = options.front and "front" or "back",
        values = {
            options.flakes / 100 * 0.8,
            options.speed / 50,
            options.wind / 50,
            options.lies and 1 or 0,
            shaken,
        },
    }
end

show()

amend4.on("options", show)
amend4.on("weather", show)

amend4.command("toggle", function()
    on = not on
    amend4.store.on = on
    show()
end)

-- what lies there falls off and comes down again
amend4.command("shake", function()
    shaken = scene:age()
    show()
end)
