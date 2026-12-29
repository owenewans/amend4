//! What wallpapers are made of besides the picture itself: a still of a video, copies as large as
//! the screens, and what niri has been told about them.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::fit::{self, Raw};
use crate::paths;
use crate::picture::{decode, size};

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

/// A wallpaper made for one monitor, as large as it is there.
///
/// The graphics card makes a picture smaller by blending copies that are a half and a quarter as
/// large. Anything that is not exactly twice as wide as the screen comes out soft that way.
#[derive(Clone, PartialEq, Debug)]
pub struct Fitted {
    pub path: PathBuf,
    /// The same one turned into its reflection, for a wallpaper that goes on forever.
    pub mirror: Option<PathBuf>,
    /// Its height for a width of one.
    pub ratio: f32,
}

/// Which way a wallpaper goes on, if it does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Along {
    Across,
    Down,
}

/// Graphics cards take no picture that is longer than this.
const LONGEST: f64 = 8192.0;

/// How large a picture has to be for a screen. One that goes on is as long as it is along the way,
/// or as the screen when that is longer.
fn needed(picture: (usize, usize), screen: (u32, u32), along: Option<Along>) -> (usize, usize) {
    let (wide, tall) = (f64::from(screen.0), f64::from(screen.1));

    let ratio = picture.1 as f64 / picture.0 as f64;

    let (width, height) = match along {
        None => (wide, tall),
        Some(Along::Down) => (wide, (wide * ratio).max(tall)),
        Some(Along::Across) => ((tall / ratio).max(wide), tall),
    };

    let less = (LONGEST / width.max(height)).min(1.0);

    ((width * less).round().max(1.0) as usize, (height * less).round().max(1.0) as usize)
}

/// Where the copy for a screen is, if it was made before.
pub fn fitted(still: &Path, screen: (u32, u32), along: Option<Along>) -> Option<Fitted> {
    let (path, mirror) = places(still, screen, along)?;

    let (width, height) = size(&path)?;

    if mirror.as_ref().is_some_and(|mirror| !mirror.is_file()) {
        return None;
    }

    Some(Fitted { path, mirror, ratio: height as f32 / width as f32 })
}

fn places(still: &Path, (width, height): (u32, u32), along: Option<Along>) -> Option<(PathBuf, Option<PathBuf>)> {
    let changed = fs::metadata(still).and_then(|data| data.modified()).ok()?;

    let name = hash(&format!("{} {changed:?} {width}x{height} {along:?}", still.display()));

    let folder = paths::cache("fitted");

    Some((folder.join(format!("{name:016x}.png")), along.map(|_| folder.join(format!("{name:016x}-mirrored.png")))))
}

/// Makes the copy for a screen. Takes a moment, so never while drawing.
pub fn fit(still: &Path, screen: (u32, u32), along: Option<Along>) -> Option<Fitted> {
    let (path, mirror) = places(still, screen, along)?;

    let (width, height, channels, pixels) = decode(still).filter(|(width, height, ..)| width * height > 0)?;

    let (wide, tall) = needed((width, height), screen, along);

    let (channels, mut pixels) = fit::cover(&Raw { width, height, channels, pixels: &pixels }, wide, tall);

    save(&path, (wide, tall), channels, &pixels)?;

    if let Some(mirror) = mirror {
        fit::mirror(&mut pixels, wide, channels, along == Some(Along::Down));

        save(&mirror, (wide, tall), channels, &pixels)?;
    }

    fitted(still, screen, along)
}

fn save(path: &Path, (width, height): (usize, usize), channels: usize, pixels: &[u8]) -> Option<()> {
    fs::create_dir_all(path.parent()?).ok()?;

    // the finished one is there at once, or not at all
    let part = path.with_extension("part");

    let mut encoder = png::Encoder::new(BufWriter::new(File::create(&part).ok()?), width as u32, height as u32);

    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_color(if channels == 4 { png::ColorType::Rgba } else { png::ColorType::Rgb });

    let mut writer = encoder.write_header().ok()?;

    writer.write_image_data(pixels).ok()?;
    writer.finish().ok()?;

    fs::rename(&part, path).ok()
}

/// Removes the copies of wallpapers that are no longer on screen.
pub fn keep(used: &[Fitted]) {
    let used: Vec<&Path> = used.iter().flat_map(|copy| [Some(&copy.path), copy.mirror.as_ref()]).flatten().map(PathBuf::as_path).collect();

    for entry in fs::read_dir(paths::cache("fitted")).into_iter().flatten().flatten() {
        if !used.contains(&entry.path().as_path()) {
            let _ = fs::remove_file(entry.path());
        }
    }

    // from before there were copies for each screen
    let _ = fs::remove_dir_all(paths::cache("mirrored"));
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
    fn a_copy_is_as_large_as_the_screen_or_as_long_as_it_goes_on() {
        let (screen, wide, long) = ((1920, 1080), (5760, 3240), (6000, 4000));

        assert_eq!(needed(wide, screen, None), (1920, 1080));
        assert_eq!(needed(long, screen, None), (1920, 1080));
        assert_eq!(needed((800, 600), screen, None), (1920, 1080));

        assert_eq!(needed(long, screen, Some(Along::Down)), (1920, 1280));
        assert_eq!(needed(long, screen, Some(Along::Across)), (1920, 1080));
        assert_eq!(needed((8000, 2000), screen, Some(Along::Across)), (4320, 1080));
        assert_eq!(needed((8000, 2000), screen, Some(Along::Down)), (1920, 1080));

        // and never longer than a graphics card can take
        assert_eq!(needed((30_000, 2000), screen, Some(Along::Across)), (8192, 546));
    }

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
