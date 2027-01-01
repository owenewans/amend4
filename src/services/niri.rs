//! What the configuration of niri says about its overview, and the part of it that is ours.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::kdl::{self, Node};
use super::windows::{Compositor, compositor};
use crate::config::{Behind, Wallpaper, write_atomically};
use crate::i18n::t;
use crate::paths;

/// How something gets from one place to another in niri. The numbers are those of its sources, so
/// that what we draw is where niri draws the rest.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Spring { damping: f64, stiffness: f64, epsilon: f64 },
    Easing { seconds: f64, curve: Curve },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Curve {
    Linear,
    Quad,
    Cubic,
    Expo,
    Bezier([f64; 4]),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Motion {
    pub off: bool,
    /// How many times longer everything takes.
    pub slower: f64,
    pub way: Way,
}

impl Default for Motion {
    fn default() -> Self {
        Self { off: false, slower: 1.0, way: Way::Spring { damping: 1.0, stiffness: 800.0, epsilon: 0.0001 } }
    }
}

impl Curve {
    fn at(self, x: f64) -> f64 {
        match self {
            Curve::Linear => x,
            Curve::Quad => 1.0 - (1.0 - x).powi(2),
            Curve::Cubic => 1.0 - (1.0 - x).powi(3),
            Curve::Expo => 1.0 - 2.0_f64.powf(-10.0 * x),
            Curve::Bezier([x1, y1, x2, y2]) => {
                let along = |t: f64, one: f64, two: f64| {
                    let left = 1.0 - t;

                    3.0 * left * left * t * one + 3.0 * left * t * t * two + t * t * t
                };

                // x only ever grows along the curve, so halving finds the place
                let (mut low, mut high) = (0.0, 1.0);

                for _ in 0..30 {
                    let middle = (low + high) / 2.0;

                    if along(middle, x1, x2) < x {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }

                along((low + high) / 2.0, y1, y2)
            }
        }
    }
}

impl Motion {
    /// Where it is this long after it has started, and whether it is still on its way.
    pub fn at(&self, from: f64, to: f64, since: Duration) -> (f64, bool) {
        let time = if self.slower > 0.0 { since.as_secs_f64() / self.slower } else { f64::INFINITY };

        if self.off || !time.is_finite() || (to - from).abs() < f64::EPSILON {
            return (to, false);
        }

        match self.way {
            Way::Easing { seconds, .. } if time >= seconds => (to, false),
            Way::Easing { seconds, curve } => (from + (to - from) * curve.at(time / seconds), true),
            Way::Spring { damping, stiffness, epsilon } => {
                let own = stiffness.sqrt();
                let slows = damping * own;

                let away = from - to;
                let envelope = (-slows * time).exp();

                let value = match (own * own - slows * slows).abs().sqrt() {
                    turns if turns < 0.0001 => away * (1.0 + slows * time) * envelope,
                    turns if slows < own => envelope * away * ((turns * time).cos() + slows / turns * (turns * time).sin()),
                    // the two parts of it together, since each alone gets too large for a number
                    turns => {
                        let (slow, fast) = ((-(slows - turns) * time).exp(), (-(slows + turns) * time).exp());

                        away * ((slow + fast) / 2.0 + slows / turns * (slow - fast) / 2.0)
                    }
                };

                let rests = if slows > own + 0.0001 { value.abs() <= epsilon } else { envelope <= epsilon };

                if rests { (to, false) } else { (to + value, true) }
            }
        }
    }
}

/// What the configuration of niri says about the wallpaper and the overview.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rules {
    /// Our wallpaper lies behind the workspaces.
    pub backdrop: bool,
    /// The workspaces let it shine through.
    pub clear: bool,
    /// They have no shadow in the overview.
    pub flat: bool,
    /// How large a workspace is in the overview.
    pub zoom: f64,
    pub motion: Motion,
}

impl Default for Rules {
    fn default() -> Self {
        Self { backdrop: false, clear: false, flat: false, zoom: 0.5, motion: Motion::default() }
    }
}

impl Rules {
    /// Whether all there is to say for a wallpaper like this is said.
    pub fn suit(&self, wallpaper: &Wallpaper) -> bool {
        let wants = Wants::of(wallpaper);

        (!wants.backdrop || self.backdrop) && (!wants.clear || (self.clear && self.flat))
    }
}

/// What a wallpaper needs from niri.
#[derive(Clone, Copy, PartialEq)]
struct Wants {
    backdrop: bool,
    clear: bool,
}

impl Wants {
    fn of(wallpaper: &Wallpaper) -> Self {
        let clear = wallpaper.endless || (wallpaper.backdrop && wallpaper.behind != Behind::Blurred);

        Self { backdrop: clear || wallpaper.backdrop, clear }
    }
}

const OWN: &str = "amend4.kdl";

/// The part of the configuration that is ours. A video goes behind the workspaces along with the
/// picture, unless the workspaces show it themselves.
pub fn lines(wallpaper: &Wallpaper) -> String {
    let wants = Wants::of(wallpaper);

    let mut text = String::from("// amend4 writes this file when its wallpaper settings change\n");

    if wants.backdrop {
        let names = if wants.clear { "^amend4-(backdrop|movie)$" } else { "^amend4-backdrop$" };

        text += &format!("\nlayer-rule {{\n    match namespace=\"{names}\"\n    place-within-backdrop true\n}}\n");
    }

    if wants.clear {
        text += "\nlayout {\n    background-color \"transparent\"\n}\n\noverview {\n    workspace-shadow {\n        off\n    }\n}\n";
    }

    text
}

fn main_file() -> PathBuf {
    if let Some(path) = std::env::var_os("NIRI_CONFIG") {
        return PathBuf::from(path);
    }

    let own = paths::config_file().ancestors().nth(2).unwrap_or(Path::new("/")).join("niri/config.kdl");

    if own.is_file() { own } else { PathBuf::from("/etc/niri/config.kdl") }
}

pub fn rules() -> Rules {
    let mut rules = Rules::default();

    if compositor() == Compositor::Niri {
        each(&main_file(), 0, &mut |node| rules.hear(node));
    }

    rules
}

/// The layout, the variant and the options of the keyboard.
pub fn keyboard() -> [String; 3] {
    let mut known = Default::default();

    each(&main_file(), 0, &mut |node| hear_keyboard(&mut known, node));

    known
}

fn hear_keyboard(known: &mut [String; 3], node: &Node) {
    let xkb = (node.name == "input").then(|| node.child("keyboard")?.child("xkb")).flatten();

    for (known, name) in known.iter_mut().zip(["layout", "variant", "options"]) {
        if let Some(value) = xkb.and_then(|xkb| xkb.child(name)) {
            *known = String::from(value.first());
        }
    }
}

/// Goes through a file and everything it includes, in the order niri does.
fn each(path: &Path, depth: usize, hear: &mut dyn FnMut(&Node)) {
    let Some(text) = fs::read_to_string(path).ok().filter(|_| depth < 10) else {
        return;
    };

    for node in kdl::read(&text) {
        if node.name == "include" {
            each(&beside(path, node.first()), depth + 1, hear);
        } else {
            hear(&node);
        }
    }
}

fn beside(path: &Path, name: &str) -> PathBuf {
    path.parent().unwrap_or(Path::new("/")).join(paths::expand(name))
}

impl Rules {
    fn hear(&mut self, node: &Node) {
        let off = |node: &Node| node.child("off").is_some();

        match node.name.as_str() {
            "layer-rule" => {
                let ours = node.children.iter().filter(|child| child.name == "match").any(|rule| {
                    rule.named("namespace").is_some_and(|name| name.contains("amend4") && name.contains("backdrop"))
                });

                if let Some(place) = node.child("place-within-backdrop").filter(|_| ours) {
                    self.backdrop = place.first() != "false";
                }
            }
            "layout" => {
                if let Some(color) = node.child("background-color") {
                    self.clear = see_through(color.first());
                }
            }
            "overview" => {
                if let Some(zoom) = node.child("zoom").and_then(|zoom| zoom.first().parse::<f64>().ok()) {
                    self.zoom = zoom.clamp(0.0001, 0.75);
                }

                if let Some(shadow) = node.child("workspace-shadow") {
                    self.flat = off(shadow);
                }
            }
            "animations" => {
                self.motion.off |= off(node);

                if let Some(slower) = node.child("slowdown").and_then(|slower| slower.first().parse::<f64>().ok()) {
                    self.motion.slower = slower.max(0.0);
                }

                if let Some(opens) = node.child("overview-open-close") {
                    self.motion.off |= off(opens);
                    self.motion.way = way(opens).unwrap_or(self.motion.way);
                }
            }
            _ => {}
        }
    }
}

fn see_through(color: &str) -> bool {
    match color.strip_prefix('#') {
        Some(digits) => (digits.len() == 4 && digits.ends_with('0')) || (digits.len() == 8 && digits.ends_with("00")),
        None => color == "transparent",
    }
}

fn way(node: &Node) -> Option<Way> {
    let number = |text: &str| text.parse::<f64>().ok();

    if let Some(spring) = node.child("spring") {
        let part = |name: &str, usual: f64| spring.named(name).and_then(number).unwrap_or(usual).max(0.0);

        return Some(Way::Spring {
            damping: part("damping-ratio", 1.0).clamp(0.1, 10.0),
            stiffness: part("stiffness", 800.0).clamp(1.0, 100_000.0),
            epsilon: part("epsilon", 0.0001),
        });
    }

    let (lasts, curve) = (node.child("duration-ms"), node.child("curve"));

    if lasts.is_none() && curve.is_none() {
        return None;
    }

    let curve = match curve.map(|curve| (curve.first(), curve)) {
        Some(("linear", _)) => Curve::Linear,
        Some(("ease-out-quad", _)) => Curve::Quad,
        Some(("ease-out-expo", _)) => Curve::Expo,
        Some(("cubic-bezier", curve)) => {
            let points: Vec<f64> = curve.values.iter().skip(1).filter_map(|point| number(point)).collect();

            points.try_into().map_or(Curve::Cubic, Curve::Bezier)
        }
        _ => Curve::Cubic,
    };

    let seconds = lasts.and_then(|lasts| number(lasts.first())).unwrap_or(250.0) / 1000.0;

    Some(Way::Easing { seconds: seconds.max(0.0), curve })
}

/// Puts our part next to the configuration of niri and has that include it. niri itself says first
/// whether it takes the result.
pub fn set_up(wallpaper: &Wallpaper) -> Result<(), String> {
    // it may be a link to where somebody keeps all their settings
    let main = fs::canonicalize(main_file()).map_err(|error| format!("{}: {error}", main_file().display()))?;

    let said = |path: &Path| {
        let path = path.to_path_buf();

        move |error: std::io::Error| format!("{}: {error}", path.display())
    };

    let text = fs::read_to_string(&main).map_err(said(&main))?;

    let own = main_file().with_file_name(OWN);
    let before = fs::read_to_string(&own).ok();

    write_atomically(&own, &lines(wallpaper)).map_err(said(&own))?;

    if includes(&text, &main) {
        return Ok(());
    }

    let whole = format!("{}\n\ninclude \"{OWN}\"\n", text.trim_end());

    let trial = main_file().with_file_name("amend4-trial.kdl");

    let done = write_atomically(&trial, &whole).map_err(said(&trial)).and_then(|()| {
        let answer = Command::new("niri").args(["validate", "-c"]).arg(&trial).output().map_err(|error| format!("niri: {error}"))?;

        if !answer.status.success() {
            return Err(String::from(t("niri does not accept the include", "niri не принимает include")));
        }

        write_atomically(&main, &whole).map_err(said(&main))
    });

    let _ = fs::remove_file(&trial);

    if done.is_err() {
        // as it was before
        let _ = match before {
            Some(text) => write_atomically(&own, &text),
            None => fs::remove_file(&own),
        };
    }

    done
}

fn includes(text: &str, main: &Path) -> bool {
    let own = main_file().with_file_name(OWN);

    kdl::read(text).iter().any(|node| node.name == "include" && (beside(main, node.first()) == own || node.first() == OWN))
}

/// Whether our part is there and no longer fits the settings.
pub fn outdated(wallpaper: &Wallpaper) -> bool {
    compositor() == Compositor::Niri
        && fs::read_to_string(main_file().with_file_name(OWN)).is_ok_and(|text| text != lines(wallpaper))
}

/// Brings our part up to date.
pub fn renew(wallpaper: &Wallpaper) {
    let own = main_file().with_file_name(OWN);

    if let Err(error) = write_atomically(&own, &lines(wallpaper)) {
        eprintln!("amend4: could not write {}: {error}", own.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str) -> Rules {
        let mut rules = Rules::default();

        for node in kdl::read(text) {
            rules.hear(&node);
        }

        rules
    }

    #[test]
    fn what_we_write_is_what_we_ask_for() {
        for behind in [Behind::Zooms, Behind::Still, Behind::Blurred] {
            for (backdrop, endless) in [(true, true), (true, false), (false, true), (false, false)] {
                let wallpaper = Wallpaper { behind, backdrop, endless, ..Default::default() };

                let rules = heard(&lines(&wallpaper));

                assert!(rules.suit(&wallpaper));
                assert_eq!(Rules::default().suit(&wallpaper), !backdrop && !endless);
                assert_eq!(rules.clear, endless || (backdrop && behind != Behind::Blurred));
            }
        }
    }

    #[test]
    fn the_overview_is_read_as_niri_reads_it() {
        assert_eq!(heard("layout { gaps 4; }"), Rules::default());

        let rules = heard(
            r##"
layer-rule { match namespace="^swaybg$"; place-within-backdrop true; }
layer-rule { match namespace="^amend4-backdrop$"; }
layout { background-color "#11223300"; }
overview { zoom 0.35; }
animations {
    slowdown 2.0
    overview-open-close { duration-ms 400; curve "cubic-bezier" 0.05 0.7 0.1 1; }
}
"##,
        );

        assert!(!rules.backdrop && rules.clear && !rules.flat);
        assert_eq!(rules.zoom, 0.35);
        assert_eq!(rules.motion.slower, 2.0);
        assert_eq!(rules.motion.way, Way::Easing { seconds: 0.4, curve: Curve::Bezier([0.05, 0.7, 0.1, 1.0]) });

        // off for one of them, or for all
        assert!(heard("animations { overview-open-close { off; }; }").motion.off);
        assert!(heard("animations { off; }").motion.off);
        assert_eq!(heard("overview { zoom 3; }").zoom, 0.75);
    }

    #[test]
    fn a_spring_comes_to_rest() {
        let after = |motion: Motion, milliseconds| motion.at(0.0, 1.0, Duration::from_millis(milliseconds));

        let usual = Motion::default();

        assert_eq!(after(usual, 0).0, 0.0);
        assert_eq!(after(usual, 400), (1.0, false));

        // from the formula in the sources of niri: 1 - (1 + 28.284 t) e^(-28.284 t)
        assert!((after(usual, 50).0 - 0.41305).abs() < 0.0001);
        assert!((after(usual, 150).0 - 0.92465).abs() < 0.0001);

        // twice as slow is half as far
        assert_eq!(after(Motion { slower: 2.0, ..usual }, 100).0, after(usual, 50).0);
        assert_eq!(after(Motion { off: true, ..usual }, 1), (1.0, false));

        let bouncy = Motion { way: Way::Spring { damping: 0.5, stiffness: 800.0, epsilon: 0.0001 }, ..usual };
        let lazy = Motion { way: Way::Spring { damping: 2.0, stiffness: 800.0, epsilon: 0.0001 }, ..usual };

        assert!(after(bouncy, 130).0 > 1.0);
        assert!(after(lazy, 130).0 < after(usual, 130).0);
        assert!(!after(lazy, 3000).1 && !after(bouncy, 3000).1);
    }

    #[test]
    fn curves_begin_and_end_where_they_should() {
        for curve in [Curve::Linear, Curve::Quad, Curve::Cubic, Curve::Expo, Curve::Bezier([0.25, 0.1, 0.25, 1.0])] {
            assert!(curve.at(0.0).abs() < 0.001 && (curve.at(1.0) - 1.0).abs() < 0.001, "{curve:?}");
        }

        // what CSS calls ease, at half of the time
        assert!((Curve::Bezier([0.25, 0.1, 0.25, 1.0]).at(0.5) - 0.8024).abs() < 0.001);
    }
}
