//! The sign on an icon in a single colour, cut free from whatever it stands on. Where it can be drawn
//! with lines it is, and stays sharp at every size.

use std::fs;
use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

use super::drawing::{SIZE, Tone};
use super::trace;

/// The side of the picture a sign is looked at in.
const ROOM: u32 = 256;

/// How much of a tile the sign on it takes.
pub const TILE: f32 = 0.6;

pub enum Made {
    Lines(String),
    Picture(tiny_skia::Pixmap),
}

pub fn draw(path: &Path, ink: Tone, part: f32) -> Option<Made> {
    let (sign, grain) = sign(path)?;

    in_lines(&sign, grain, ink, part).map(Made::Lines).or_else(|| on_tile(&sign, ink, part).map(Made::Picture))
}

/// None when the lines would look too different from the picture.
fn in_lines(sign: &[f32], grain: f32, ink: Tone, part: f32) -> Option<String> {
    const ALIKE: f32 = 0.09;

    let side = ROOM as usize;

    let even = trace::without_shades(sign, side, grain);
    let sign = even.as_deref().unwrap_or(sign);

    let layers = trace::layers(sign, side, grain);

    let again = shape(&render(trace::as_it_was(&layers, side)?.as_bytes(), ROOM)?);

    if trace::differs(sign, &again, side, grain) > ALIKE {
        return None;
    }

    trace::svg(&layers, ink, part, SIZE as f32)
}

fn shape(icon: &tiny_skia::Pixmap) -> Vec<f32> {
    icon.pixels().iter().map(|pixel| f32::from(pixel.alpha()) / 255.0).collect()
}

/// Icons that need more than the rules below.
enum Known {
    /// The whole icon is the sign.
    Whole,
    /// There is a drawing of ours for it.
    Drawn(&'static str),
}

const DOLPHIN: Known = Known::Drawn(include_str!("../../../assets/signs/dolphin.svg"));
const FILES: Known = Known::Drawn(include_str!("../../../assets/signs/files.svg"));
const VIM: Known = Known::Drawn(include_str!("../../../assets/signs/vim.svg"));

const KNOWN: [(&str, Known); 37] = [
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
    ("file-manager", FILES),
    ("gtk", Known::Drawn(include_str!("../../../assets/signs/gtk.svg"))),
    ("gvim", VIM),
    ("gwenview", Known::Drawn(include_str!("../../../assets/signs/gwenview.svg"))),
    ("hwloc", Known::Drawn(include_str!("../../../assets/signs/hwloc.svg"))),
    ("kde", Known::Drawn(include_str!("../../../assets/signs/kde.svg"))),
    ("krita", Known::Drawn(include_str!("../../../assets/signs/krita.svg"))),
    ("nano", Known::Drawn(include_str!("../../../assets/signs/nano.svg"))),
    ("nautilus", FILES),
    ("org.gnome.nautilus", FILES),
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
    ("system-file-manager", FILES),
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

/// How much ink is where, and how coarse the picture it comes from is.
fn sign(path: &Path) -> Option<(Vec<f32>, f32)> {
    let is_there = |sign: &Vec<f32>| bounds(sign, ROOM as usize).is_some();

    let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or("");

    let ready = known(name).and_then(|known| match known {
        Known::Whole => load(path, ROOM),
        Known::Drawn(drawing) => render(drawing.as_bytes(), ROOM),
    });

    if let Some(sign) = ready.map(|icon| shape(&icon)).filter(is_there) {
        return Some((sign, 1.0));
    }

    if let Some(sign) = symbolic(path).and_then(|path| load(&path, ROOM)).map(|icon| shape(&icon)).filter(is_there) {
        return Some((sign, 1.0));
    }

    let icon = load(path, ROOM)?;

    let sign = Some(cut_out(&icon)).filter(is_there).unwrap_or_else(|| shape(&icon));

    Some((sign, grain(path)))
}

/// How many points of ours one of a small picture takes.
fn grain(path: &Path) -> f32 {
    let size = fs::File::open(path).ok().and_then(|file| {
        let reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;

        Some(reader.info().width.max(reader.info().height))
    });

    size.map_or(1.0, |size| (ROOM as f32 / size as f32).max(1.0))
}

/// The drawing in one colour that some programs bring along.
fn symbolic(path: &Path) -> Option<PathBuf> {
    let name = path.file_stem()?.to_str()?;

    if name.ends_with("-symbolic") {
        return Some(path.to_path_buf());
    }

    let icons = path.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "hicolor"))?;

    ["symbolic", "scalable"].iter().map(|kind| icons.join(kind).join("apps").join(format!("{name}-symbolic.svg"))).find(|path| path.is_file())
}

/// Parts the icon into its two main colours. The one that touches the edge is what the sign stands on.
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

/// The two colours most of it is made of.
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

pub fn load(path: &Path, side: u32) -> Option<tiny_skia::Pixmap> {
    render(&fs::read(path).ok()?, side)
}

pub fn render(bytes: &[u8], side: u32) -> Option<tiny_skia::Pixmap> {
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
        const INK: Tone = [0xe6, 0xe1, 0xdc];
        const BIG: u32 = 184;
        const SMALL: u32 = 23;

        let paths = std::env::var("ICONS").unwrap();
        let paths: Vec<&str> = paths.split(':').collect();

        let mut all = tiny_skia::Pixmap::new((BIG + 8) * 6, (BIG + 8) * paths.len().div_ceil(2) as u32).unwrap();

        all.fill(tiny_skia::Color::from_rgba8(41, 41, 40, 255));

        for (index, path) in paths.iter().enumerate() {
            let path = Path::new(path);
            let place = |column: usize| ((BIG as usize + 8) * (column + index % 2 * 3), (BIG as usize + 8) * (index / 2));

            let made = draw(path, INK, 1.0);
            let is_picture = matches!(made, Some(Made::Picture(_)));

            println!("{} grain {:.1}{}", path.display(), grain(path), if is_picture { ", stays a picture" } else { "" });

            let drawn = |side: u32| match &made {
                Some(Made::Lines(lines)) => render(lines.as_bytes(), side).unwrap(),
                Some(Made::Picture(picture)) => render(&picture.encode_png().unwrap(), side).unwrap(),
                None => tiny_skia::Pixmap::new(side, side).unwrap(),
            };

            for (column, icon) in [load(path, BIG).unwrap_or_else(|| drawn(BIG)), drawn(BIG), drawn(SMALL)].iter().enumerate() {
                let (x, y) = place(column);
                let scale = BIG as f32 / icon.width() as f32;

                let there = tiny_skia::Transform::from_scale(scale, scale).post_translate(x as f32, y as f32);

                all.draw_pixmap(0, 0, icon.as_ref(), &Default::default(), there, None);
            }
        }

        all.save_png(std::env::var("SHEET").unwrap()).unwrap();
    }

    #[test]
    fn a_tiny_picture_becomes_lines() {
        let folder = std::env::temp_dir().join(format!("amend4-lines-{}", std::process::id()));

        fs::create_dir_all(&folder).unwrap();

        let path = folder.join("tiny.png");

        render(br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path fill="#fff" d="M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20zM8 8h8v8h-8z" fill-rule="evenodd"/></svg>"##, 24).unwrap().save_png(&path).unwrap();

        let Some(Made::Lines(lines)) = draw(&path, [255; 3], 1.0) else {
            panic!("it stayed a picture");
        };

        fs::remove_dir_all(folder).unwrap();

        let large = shape(&render(lines.as_bytes(), 200).unwrap());

        let soft = large.iter().filter(|part| (0.02..0.98).contains(*part)).count();

        assert!(soft < 1200, "{soft} soft pixels");

        let at = |x: usize, y: usize| large[y * 200 + x];

        assert_eq!((at(100, 100), at(100, 20), at(4, 4)), (0.0, 1.0, 0.0));
    }

    #[test]
    fn every_known_sign_can_be_drawn() {
        for (name, known) in &KNOWN {
            assert_eq!(*name, name.to_lowercase());

            if let Known::Drawn(drawing) = known {
                let sign = shape(&render(drawing.as_bytes(), ROOM).unwrap());

                assert!(bounds(&sign, ROOM as usize).is_some(), "{name}");
            }
        }
    }
}
