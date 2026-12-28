//! What wallpapers are made of besides the picture itself: a still of a video, the mirrored copy
//! an endless one goes on with, and what niri has been told about them.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::paths;
use crate::picture::decode;

use super::track::hash;
use super::windows::{Compositor, compositor};

/// The scenes, as a program for the graphics card.
const SCENES: &str = include_str!("../../assets/scenes.wgsl");

/// Whether a file is played rather than shown. Needs ffmpeg.
pub fn is_movie(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("");

    matches!(extension.to_ascii_lowercase().as_str(), "mp4" | "webm" | "mkv" | "mov" | "gif")
}

/// Where the still of a file is kept. A picture is its own.
pub fn still(path: &Path) -> PathBuf {
    if !is_movie(path) {
        return path.to_path_buf();
    }

    paths::cache("stills").join(format!("{:016x}.png", hash(&path.to_string_lossy())))
}

/// Takes the still of a video, unless there is one. Runs ffmpeg, so never while drawing.
pub fn take_still(path: &Path) -> PathBuf {
    let target = still(path);

    if target.is_file() || !is_movie(path) || !path.is_file() {
        return target;
    }

    if let Some(folder) = target.parent() {
        let _ = fs::create_dir_all(folder);
    }

    // written next to it first, since others look for the finished one
    let part = target.with_extension("part.png");

    let done = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale='min(iw,2560)':-2"])
        .arg(&part)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());

    if done {
        let _ = fs::rename(&part, &target);
    } else {
        eprintln!("amend4: ffmpeg could not read {}", path.display());
    }

    target
}

/// A picture that goes on forever by turning into its own reflection and back.
#[derive(Clone, PartialEq)]
pub struct Mirror {
    pub path: PathBuf,
    /// The height of the picture for a width of one.
    pub ratio: f32,
    /// It lies below the picture instead of beside it.
    pub upright: bool,
}

/// Makes the reflection of a picture, unless there is one.
pub fn mirrored(path: &Path, upright: bool) -> Option<Mirror> {
    let changed = fs::metadata(path).and_then(|data| data.modified()).ok()?;

    let name = format!("{} {changed:?} {upright}", path.display());

    let folder = paths::cache("mirrored");
    let target = folder.join(format!("{:016x}.png", hash(&name)));

    if let Ok(file) = File::open(&target) {
        let reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;
        let (width, height) = reader.info().size();

        return Some(Mirror { path: target, ratio: height as f32 / width as f32, upright });
    }

    let (width, height, channels, mut pixels) = decode(path)?;

    let row = width * channels;

    if upright {
        let (mut first, mut last) = (0, height.checked_sub(1)?);

        while first < last {
            let (above, below) = pixels.split_at_mut(last * row);

            above[first * row..(first + 1) * row].swap_with_slice(&mut below[..row]);

            (first, last) = (first + 1, last - 1);
        }
    } else {
        for line in pixels.chunks_exact_mut(row) {
            let (mut first, mut last) = (0, width.checked_sub(1)?);

            while first < last {
                for channel in 0..channels {
                    line.swap(first * channels + channel, last * channels + channel);
                }

                (first, last) = (first + 1, last - 1);
            }
        }
    }

    // one is enough, they are as large as the picture
    let _ = fs::remove_dir_all(&folder);

    fs::create_dir_all(&folder).ok()?;

    let part = target.with_extension("part");

    let mut encoder = png::Encoder::new(BufWriter::new(File::create(&part).ok()?), width as u32, height as u32);

    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_color(match channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    });

    encoder.write_header().ok()?.write_image_data(&pixels).ok()?;

    fs::rename(&part, &target).ok()?;

    Some(Mirror { path: target, ratio: height as f32 / width as f32, upright })
}

/// The program for the scenes on disk, which is where amane reads them from.
pub fn scenes() -> PathBuf {
    paths::cache("shaders").join(format!("scenes-{:016x}.wgsl", hash(SCENES)))
}

pub fn write_scenes() {
    let path = scenes();

    if path.is_file() {
        return;
    }

    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }

    if let Err(error) = crate::config::write_atomically(&path, SCENES) {
        eprintln!("amend4: could not write the scenes: {error}");
    }
}

/// What the configuration of niri says about the wallpaper.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Rules {
    /// The blurred copy lies behind the workspaces.
    pub backdrop: bool,
    /// The workspaces let it shine through.
    pub clear: bool,
}

/// What has to be in the configuration of niri for the copy behind the workspaces.
pub const RULE: &str = r#"layer-rule {
    match namespace="^amend4-backdrop$"
    place-within-backdrop true
}
"#;

/// And for a wallpaper that stays in its place while the workspaces go by. It belongs in the
/// `layout` that is there already, niri does not take a second one.
pub const CLEAR: &str = "background-color \"transparent\"\n";

pub fn rules() -> Rules {
    if compositor() != Compositor::Niri {
        return Rules::default();
    }

    let main = std::env::var_os("NIRI_CONFIG").map(PathBuf::from);

    let folder = main
        .as_deref()
        .and_then(Path::parent)
        .map_or_else(|| paths::config_file().ancestors().nth(2).unwrap_or(Path::new("/")).join("niri"), Path::to_path_buf);

    let mut texts = Vec::new();

    if let Some(text) = main.and_then(|main| fs::read_to_string(main).ok()) {
        texts.push(text);
    }

    collect(&folder, 0, &mut texts);

    read_rules(&texts.join("\n"))
}

fn collect(folder: &Path, depth: usize, texts: &mut Vec<String>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();

        if path.is_dir() && depth < 3 {
            collect(&path, depth + 1, texts);
        } else if path.extension().is_some_and(|extension| extension == "kdl")
            && let Ok(text) = fs::read_to_string(&path)
        {
            texts.push(text);
        }
    }
}

/// Only looks for the words, without the comments.
fn read_rules(text: &str) -> Rules {
    let mut rules = Rules::default();

    // whether the rule that is being read is about our window
    let mut ours = false;

    for line in text.lines() {
        let line = line.split("//").next().unwrap_or("").trim();

        if line.starts_with("layer-rule") {
            ours = false;
        }

        ours |= line.contains("amend4-backdrop");

        rules.backdrop |= ours && line.contains("place-within-backdrop true");
        rules.clear |= line.contains("background-color \"transparent\"");
    }

    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_found_unless_they_are_commented_out() {
        assert_eq!(read_rules(&format!("{RULE}{CLEAR}")), Rules { backdrop: true, clear: true });

        let off: String = RULE.lines().map(|line| format!("// {line}\n")).collect();

        assert_eq!(read_rules(&off), Rules::default());

        // somebody else's rule is not ours
        let other = "layer-rule {\n match namespace=\"^swaybg$\"\n place-within-backdrop true\n}\nlayer-rule {\n match namespace=\"^amend4-backdrop$\"\n}";

        assert_eq!(read_rules(other), Rules::default());
    }
}
