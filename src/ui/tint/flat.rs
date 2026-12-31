use std::fs;
use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

use super::drawing::{SIZE, Tone};

const ROOM: u32 = 256;

pub const TILE: f32 = 0.6;

pub fn draw(path: &Path, ink: Tone, part: f32) -> Option<tiny_skia::Pixmap> {
    on_tile(&sign(path)?, ink, part)
}

enum Known {
    Whole,
    Drawn(&'static str),
}

const DOLPHIN: Known = Known::Drawn(include_str!("../../../assets/signs/dolphin.svg"));
const VIM: Known = Known::Drawn(include_str!("../../../assets/signs/vim.svg"));

const KNOWN: [(&str, Known); 33] = [
    ("applications-system", Known::Whole),
    ("btop", Known::Drawn(include_str!("../../../assets/signs/btop.svg"))),
    ("discord", Known::Drawn(include_str!("../../../assets/signs/discord.svg"))),
    ("discord-call", Known::Drawn(include_str!("../../../assets/signs/discord-call.svg"))),
    ("discord-deafened", Known::Drawn(include_str!("../../../assets/signs/discord-deafened.svg"))),
    ("discord-muted", Known::Drawn(include_str!("../../../assets/signs/discord-muted.svg"))),
    ("discord-speaking", Known::Drawn(include_str!("../../../assets/signs/discord-speaking.svg"))),
    ("discord-unread", Known::Drawn(include_str!("../../../assets/signs/discord-unread.svg"))),
    ("dolphin", DOLPHIN),
    ("donutbrowser", Known::Drawn(include_str!("../../../assets/signs/donutbrowser.svg"))),
    ("gtk", Known::Drawn(include_str!("../../../assets/signs/gtk.svg"))),
    ("gvim", VIM),
    ("gwenview", Known::Drawn(include_str!("../../../assets/signs/gwenview.svg"))),
    ("hwloc", Known::Drawn(include_str!("../../../assets/signs/hwloc.svg"))),
    ("kde", Known::Drawn(include_str!("../../../assets/signs/kde.svg"))),
    ("krita", Known::Drawn(include_str!("../../../assets/signs/krita.svg"))),
    ("nano", Known::Drawn(include_str!("../../../assets/signs/nano.svg"))),
    ("org.kde.dolphin", DOLPHIN),
    ("org.kde.gwenview", Known::Drawn(include_str!("../../../assets/signs/gwenview.svg"))),
    ("org.prismlauncher.prismlauncher", Known::Drawn(include_str!("../../../assets/signs/prismlauncher.svg"))),
    ("org.vinegarhq.sober", Known::Drawn(include_str!("../../../assets/signs/sober.svg"))),
    ("preferences-system-network", Known::Drawn(include_str!("../../../assets/signs/network.svg"))),
    ("prismlauncher", Known::Drawn(include_str!("../../../assets/signs/prismlauncher.svg"))),
    ("qt", Known::Drawn(include_str!("../../../assets/signs/qt.svg"))),
    ("qv4l2", Known::Drawn(include_str!("../../../assets/signs/qv4l2.svg"))),
    ("qvidcap", Known::Drawn(include_str!("../../../assets/signs/qvidcap.svg"))),
    ("scrcpy", Known::Drawn(include_str!("../../../assets/signs/scrcpy.svg"))),
    ("org.mozilla.thunderbird", Known::Drawn(include_str!("../../../assets/signs/thunderbird.svg"))),
    ("throne", Known::Drawn(include_str!("../../../assets/signs/throne.svg"))),
    ("thunderbird", Known::Drawn(include_str!("../../../assets/signs/thunderbird.svg"))),
    ("tuxblox", Known::Drawn(include_str!("../../../assets/signs/tuxblox.svg"))),
    ("vim", VIM),
    ("wofi", Known::Drawn(include_str!("../../../assets/signs/wofi.svg"))),
];

fn known(name: &str) -> Option<&'static Known> {
    let name = name.to_lowercase();

    KNOWN.iter().find(|(known, _)| *known == name).map(|(_, known)| known)
}

pub fn is_drawn(name: &str) -> bool {
    matches!(known(name), Some(Known::Drawn(_)))
}

fn sign(path: &Path) -> Option<Vec<f32>> {
    let shape = |icon: &tiny_skia::Pixmap| icon.pixels().iter().map(|pixel| f32::from(pixel.alpha()) / 255.0).collect::<Vec<_>>();

    let is_there = |sign: &Vec<f32>| bounds(sign, ROOM as usize).is_some();

    let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or("");

    let ready = known(name).and_then(|known| match known {
        Known::Whole => load(path, ROOM),
        Known::Drawn(drawing) => render(drawing.as_bytes(), ROOM),
    });

    if let Some(sign) = ready.map(|icon| shape(&icon)).filter(is_there) {
        return Some(sign);
    }

    if let Some(sign) = symbolic(path).and_then(|path| load(&path, ROOM)).map(|icon| shape(&icon)).filter(is_there) {
        return Some(sign);
    }

    let icon = load(path, ROOM)?;

    Some(cut_out(&icon)).filter(is_there).or_else(|| Some(shape(&icon)))
}

fn symbolic(path: &Path) -> Option<PathBuf> {
    let name = path.file_stem()?.to_str()?;

    if name.ends_with("-symbolic") {
        return Some(path.to_path_buf());
    }

    let icons = path.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "hicolor"))?;

    ["symbolic", "scalable"].iter().map(|kind| icons.join(kind).join("apps").join(format!("{name}-symbolic.svg"))).find(|path| path.is_file())
}

fn cut_out(icon: &tiny_skia::Pixmap) -> Vec<f32> {
    let side = icon.width() as usize;

    let pixels: Vec<([f32; 3], f32)> = icon
        .pixels()
        .iter()
        .map(|pixel| {
            let whole = pixel.demultiply();

            ([whole.red(), whole.green(), whole.blue()].map(f32::from), f32::from(whole.alpha()) / 255.0)
        })
        .collect();

    let solid = |index: usize| pixels[index].1 > 0.5;

    let shape = || pixels.iter().map(|(_, alpha)| *alpha).collect::<Vec<_>>();

    let all: Vec<[f32; 3]> = pixels.iter().filter(|(_, alpha)| *alpha > 0.5).map(|(color, _)| *color).collect();

    let Some((first, second)) = two_colors(&all) else {
        return shape();
    };

    let way = [0, 1, 2].map(|index| second[index] - first[index]);
    let long: f32 = way.iter().map(|part| part * part).sum();

    let place = |color: &[f32; 3]| (0..3).map(|index| (color[index] - first[index]) * way[index]).sum::<f32>() / long;

    let second_part = |color: &[f32; 3]| ((place(color) - 0.5) / 0.05 + 0.5).clamp(0.0, 1.0);

    let share = all.iter().filter(|color| place(color) > 0.5).count() as f32 / all.len() as f32;

    let edge: Vec<usize> = (0..pixels.len())
        .filter(|index| {
            let (x, y) = (index % side, index / side);

            const IN: usize = 6;

            solid(*index)
                && (x < IN || y < IN || x + IN >= side || y + IN >= side
                    || !solid(index - IN) || !solid(index + IN) || !solid(index - IN * side) || !solid(index + IN * side))
        })
        .collect();

    let around = edge.iter().filter(|index| place(&pixels[**index].0) > 0.5).count() as f32 / edge.len().max(1) as f32;

    let (left, top, right, bottom) = bounds(&shape(), side).unwrap_or_default();

    let full = all.len() as f32 / ((right - left + 1) * (bottom - top + 1)) as f32 > 0.7;

    let is_stripe = |second: bool| {
        let part: Vec<f32> = pixels.iter().map(|(color, alpha)| if (place(color) > 0.5) == second { *alpha } else { 0.0 }).collect();

        bounds(&part, side).is_none_or(|(left, top, right, bottom)| {
            let (wide, tall) = (right - left + 1, bottom - top + 1);

            wide.max(tall) > wide.min(tall) * 3
        })
    };

    let sign_is_second = match () {
        () if full && around < 0.15 && share > 0.03 && !is_stripe(true) => true,
        () if full && around > 0.85 && share < 0.97 && !is_stripe(false) => false,
        () => share > 0.5,
    };

    pixels
        .iter()
        .map(|(color, alpha)| {
            let part = second_part(color);

            alpha * if sign_is_second { part } else { 1.0 - part }
        })
        .collect()
}

fn two_colors(all: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    const LEAST: f32 = 40.0;

    let far = |a: &[f32; 3], b: &[f32; 3]| (0..3).map(|index| (a[index] - b[index]).powi(2)).sum::<f32>();

    let middle = |of: &mut dyn Iterator<Item = &[f32; 3]>| {
        let (mut sum, mut count) = ([0.0; 3], 0.0_f32);

        for color in of {
            (0..3).for_each(|index| sum[index] += color[index]);

            count += 1.0;
        }

        (count > 0.0).then(|| sum.map(|part| part / count))
    };

    let whole = middle(&mut all.iter())?;

    let mut first = *all.iter().max_by(|a, b| far(a, &whole).total_cmp(&far(b, &whole)))?;
    let mut second = *all.iter().max_by(|a, b| far(a, &first).total_cmp(&far(b, &first)))?;

    for _ in 0..12 {
        let (before, after) = (first, second);

        first = middle(&mut all.iter().filter(|color| far(color, &before) <= far(color, &after)))?;
        second = middle(&mut all.iter().filter(|color| far(color, &before) > far(color, &after)))?;
    }

    (far(&first, &second) > LEAST * LEAST).then_some((first, second))
}

fn bounds(sign: &[f32], side: usize) -> Option<(usize, usize, usize, usize)> {
    let filled = || sign.iter().enumerate().filter(|(_, part)| **part > 0.5).map(|(index, _)| (index % side, index / side));

    Some((filled().map(|(x, _)| x).min()?, filled().map(|(_, y)| y).min()?, filled().map(|(x, _)| x).max()?, filled().map(|(_, y)| y).max()?))
}

fn on_tile(sign: &[f32], ink: Tone, part: f32) -> Option<tiny_skia::Pixmap> {
    let side = ROOM as usize;

    let (left, top, right, bottom) = bounds(sign, side)?;

    let mut cut = tiny_skia::Pixmap::new(ROOM, ROOM)?;

    for (pixel, part) in cut.pixels_mut().iter_mut().zip(sign) {
        *pixel = tiny_skia::ColorU8::from_rgba(ink[0], ink[1], ink[2], (part * 255.0).round() as u8).premultiply();
    }

    let whole = SIZE as f32;

    let mut icon = tiny_skia::Pixmap::new(SIZE as u32, SIZE as u32)?;

    let scale = whole * part / (right - left + 1).max(bottom - top + 1) as f32;

    let middle = |from: usize, to: usize| (from + to + 1) as f32 / 2.0 * scale;

    let place = tiny_skia::Transform::from_scale(scale, scale)
        .post_translate(whole / 2.0 - middle(left, right), whole / 2.0 - middle(top, bottom));

    let fine = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };

    icon.draw_pixmap(0, 0, cut.as_ref(), &fine, place, None);

    Some(icon)
}

fn load(path: &Path, side: u32) -> Option<tiny_skia::Pixmap> {
    render(&fs::read(path).ok()?, side)
}

fn render(bytes: &[u8], side: u32) -> Option<tiny_skia::Pixmap> {
    let mut icon = tiny_skia::Pixmap::new(side, side)?;

    let fit = |width: f32, height: f32| {
        let scale = side as f32 / width.max(height);

        tiny_skia::Transform::from_scale(scale, scale)
            .post_translate((side as f32 - width * scale) / 2.0, (side as f32 - height * scale) / 2.0)
    };

    if bytes.starts_with(b"\x89PNG") {
        let source = tiny_skia::Pixmap::decode_png(bytes).ok()?;

        let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bicubic, ..Default::default() };

        icon.draw_pixmap(0, 0, source.as_ref(), &paint, fit(source.width() as f32, source.height() as f32), None);
    } else {
        let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;

        let size = tree.size();

        resvg::render(&tree, fit(size.width(), size.height()), &mut icon.as_mut());
    }

    Some(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(color: impl Fn(u32, u32) -> [u8; 4]) -> tiny_skia::Pixmap {
        let mut icon = tiny_skia::Pixmap::new(ROOM, ROOM).unwrap();

        for (index, pixel) in icon.pixels_mut().iter_mut().enumerate() {
            let [r, g, b, a] = color(index as u32 % ROOM, index as u32 / ROOM);

            *pixel = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
        }

        icon
    }

    #[test]
    fn a_sign_leaves_its_ground_and_all_shades_behind() {
        let inside = |x: u32, y: u32| (100..156).contains(&x) && (100..156).contains(&y);

        let sign = cut_out(&icon(|x, y| if inside(x, y) { [255; 4] } else { [40, 120, 240 - (y / 3) as u8, 255] }));

        for (index, part) in sign.iter().enumerate() {
            let (x, y) = (index as u32 % ROOM, index as u32 / ROOM);

            assert_eq!(*part, if inside(x, y) { 1.0 } else { 0.0 }, "at {x} {y}");
        }

        let drawn = on_tile(&sign, [200, 210, 220], 0.6).unwrap();

        let at = |x, y| drawn.pixel(x, y).unwrap();

        assert_eq!((at(64, 64).red(), at(64, 6).alpha(), at(0, 0).alpha()), (200, 0, 0));
    }

    #[test]
    fn an_icon_without_a_ground_is_all_sign() {
        let sign = cut_out(&icon(|x, _| [90, 90, 90, if x < 80 { 255 } else { 0 }]));

        assert_eq!((sign[10], sign[200]), (1.0, 0.0));
    }

    #[test]
    #[ignore = "makes a picture to look at"]
    fn sheet() {
        let paths = std::env::var("ICONS").unwrap();
        let paths: Vec<&str> = paths.split(':').collect();

        let mut all = tiny_skia::Pixmap::new(140 * 8, 290 * paths.len().div_ceil(8) as u32).unwrap();

        all.fill(tiny_skia::Color::from_rgba8(82, 69, 52, 255));

        for (index, path) in paths.iter().enumerate() {
            let (x, y) = (index as i32 % 8 * 140 + 6, index as i32 / 8 * 290 + 6);
            let path = Path::new(path);

            for (icon, y) in [(load(path, SIZE as u32), y), (draw(path, [0xf4, 0xdf, 0xc5], TILE), y + 136)] {
                all.draw_pixmap(x, y, icon.unwrap().as_ref(), &Default::default(), Default::default(), None);
            }
        }

        all.save_png(std::env::var("SHEET").unwrap()).unwrap();
    }

    #[test]
    fn every_known_sign_can_be_drawn() {
        for (name, known) in &KNOWN {
            assert_eq!(*name, name.to_lowercase());

            if let Known::Drawn(drawing) = known {
                let sign: Vec<f32> = render(drawing.as_bytes(), ROOM).unwrap().pixels().iter().map(|pixel| f32::from(pixel.alpha()) / 255.0).collect();

                assert!(bounds(&sign, ROOM as usize).is_some(), "{name}");
            }
        }
    }
}
