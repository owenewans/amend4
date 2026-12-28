-- How long it is until the new year, on the desktop and in the bar, and fireworks when it is there.
-- To see them earlier: amend4 plugin newyear fireworks

local ui = amend4.ui
local t = amend4.t

amend4.plugin { name = t("New Year", "Новый год"), icon = "celebration" }

amend4.option { id = "fireworks", name = t("Fireworks at midnight", "Салют в полночь"), default = true }
amend4.option { id = "font", name = t("Font", "Шрифт"), kind = "font" }

local shader = [[
const TAU = 6.2831853;

fn random(seed: f32, salt: f32) -> f32 {
    let p = fract(vec3<f32>(seed, salt, seed + salt * 3.7) * vec3<f32>(0.1031, 0.1130, 0.0973) + 0.31);
    let q = p + dot(p, p.yzx + 33.33);

    return fract((q.x + q.y) * q.z);
}

fn tone(chance: f32) -> vec3<f32> {
    if (chance < 0.36) {
        return values[3].rgb;
    }

    if (chance < 0.7) {
        return values[4].rgb;
    }

    return vec3<f32>(1.0, 0.84, 0.48);
}

@fragment
fn main(corner: Corner) -> @location(0) vec4<f32> {
    const BURSTS = 7.0;
    const PERIOD = 2.8;

    let p = corner.uv * size;
    let seconds = values[0].y;

    // the last ones are let go a little before the end
    let left = values[1].x - seconds;

    var color = vec3<f32>(0.0);
    var alpha = 0.0;

    for (var index = 0.0; index < BURSTS; index += 1.0) {
        let run = seconds / PERIOD - index / BURSTS;
        let count = floor(run);

        if (count < 0.0 || (count + 1.0 + index / BURSTS) * PERIOD > values[1].x) {
            continue;
        }

        let part = fract(run);
        let seed = count * 13.0 + index * 5.0 + 1.0;

        let middle = vec2<f32>(0.08 + 0.84 * random(seed, 1.0), 0.1 + 0.36 * random(seed, 2.0)) * size;
        let paint = tone(random(seed, 3.0));

        if (part < 0.28) {
            // on its way up, slower and slower
            let way = 1.0 - pow(1.0 - part / 0.28, 2.0);
            let head = vec2<f32>(middle.x, mix(size.y, middle.y, way));

            let behind = clamp((p.y - head.y) / 90.0, 0.0, 1.0);
            let wide = 1.8 * (1.0 - behind);

            let seen = smoothstep(0.8, -0.8, abs(p.x - head.x) - wide) * step(head.y - 2.0, p.y) * step(p.y, head.y + 90.0) * (1.0 - behind);

            if (seen > alpha) {
                alpha = seen;
                color = paint;
            }

            continue;
        }

        let burst = (part - 0.28) / 0.72;
        let reach = (0.13 + 0.12 * random(seed, 4.0)) * size.y * (1.0 - pow(1.0 - burst, 3.0));

        let away = p - middle - vec2<f32>(0.0, 70.0 * burst * burst);
        let far = length(away);

        if (far > reach * 1.05 + 6.0) {
            continue;
        }

        let rays = 18.0 + floor(random(seed, 5.0) * 3.0) * 6.0;
        let turn = (atan2(away.y, away.x) / TAU + 0.5) * rays;
        let ray = floor(turn);

        // two rings of sparks, one inside the other
        for (var ring = 0.0; ring < 2.0; ring += 1.0) {
            let at = reach * (1.0 - 0.42 * ring) * (0.86 + 0.14 * random(seed + ray, 6.0 + ring));
            let side = (fract(turn) - 0.5) / rays * TAU * far;

            let thick = 3.4 * (1.0 - burst * 0.7);

            // drawn out towards the middle while they are fast
            let long = (1.0 - burst) * reach * 0.34;
            let along = clamp(at - far, 0.0, max(long, 0.01));

            let near = length(vec2<f32>(side, at - far - along));

            let fade = pow(1.0 - burst, 0.8) * (1.0 - 0.75 * along / max(long, 1.0));
            let blink = 1.0 - 0.55 * smoothstep(0.55, 0.8, burst) * step(0.5, fract(seconds * 7.0 + random(ray + seed, 8.0)));

            let seen = smoothstep(0.9, -0.9, near - thick) * fade * blink;

            if (seen > alpha) {
                alpha = seen;
                color = mix(paint, vec3<f32>(1.0), 0.55 * (1.0 - burst) * (1.0 - ring * 0.5));
            }
        }
    }

    return vec4<f32>(color, alpha * smoothstep(0.0, 1.0, left));
}
]]

local LONG = 45

local scene = amend4.scene { shader = shader, visible = false, values = { LONG } }
local ending

local function fireworks()
    if ending then
        ending.stop()
    end

    scene:set { visible = false }
    scene:set { visible = true }

    ending = amend4.after(LONG, function()
        scene:set { visible = false }
    end)
end

local function plural(count, one, few, many)
    if count % 10 == 1 and count % 100 ~= 11 then
        return one
    elseif count % 10 >= 2 and count % 10 <= 4 and (count % 100 < 12 or count % 100 > 14) then
        return few
    end

    return many
end

-- the new year, the seconds until it, and whether it has only just begun
local function look()
    local now = os.date("*t")

    if now.month == 1 and now.day <= 2 then
        return now.year, 0, true
    end

    return now.year + 1, os.time { year = now.year + 1, month = 1, day = 1, hour = 0 } - os.time(), false
end

local function view()
    local year, left, here = look()
    local font = amend4.options.font

    if here then
        return ui.column {
            align = "center",
            gap = 10,
            ui.digits { text = tostring(year), width = 260, height = 92, font = font },
            ui.text(t("Happy New Year", "С Новым годом"), { style = "title", font = font }),
        }
    end

    local days = left // 86400
    local clock = string.format("%02d:%02d:%02d", left // 3600 % 24, left // 60 % 60, left % 60)

    local name = t(days == 1 and "day until " or "days until ", plural(days, "день до ", "дня до ", "дней до ")) .. year

    return ui.column {
        align = "center",
        gap = 12,
        days > 0 and ui.row {
            gap = 14,
            ui.digits { text = tostring(days), width = 34 * #tostring(days) + 8, height = 64, font = font },
            ui.text(name, { style = "title", font = font }),
        },
        days == 0 and ui.text(t("Until ", "До ") .. year, { style = "title", font = font }),
        ui.digits { text = clock, width = 260, height = days > 0 and 52 or 72, color = "secondary", font = font },
    }
end

local item = amend4.item {
    name = t("New Year", "Новый год"),
    icon = "celebration",
    width = 300,
    view = view,
}

amend4.widget {
    name = t("New Year", "Новый год"),
    icon = "celebration",
    width = 300,
    view = view,
}

local before

amend4.every(1, function()
    local year, left, here = look()

    local text

    if here then
        text = tostring(year)
    elseif left >= 86400 then
        text = string.format(t("%dd", "%d д"), left // 86400)
    elseif left >= 3600 then
        text = string.format("%d:%02d", left // 3600, left // 60 % 60)
    else
        text = string.format("%d:%02d", left // 60, left % 60)
    end

    item:set { text = text, active = here or left < 3600 }

    -- it came while somebody was looking, and not while the machine was off
    if here and before and before > 0 and before < 60 then
        amend4.notify { title = t("Happy New Year", "С Новым годом"), text = tostring(year) }

        if amend4.options.fireworks then
            fireworks()
        end
    end

    before = left
end)

amend4.command("fireworks", fireworks)
