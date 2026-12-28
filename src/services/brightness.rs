//! Setting the brightness of the screen, with logind or without it.

use std::fs;

use amane::Brightness;

const LIGHTS: &str = "/sys/class/backlight";

/// Where the user may write to the light itself, as with the rules that come with some programs, that
/// is all it takes. Otherwise logind is asked.
pub fn set(percent: u8) {
    let percent = percent.clamp(1, 100);

    if write(percent).is_none() {
        Brightness::set(percent);
    }
}

fn write(percent: u8) -> Option<()> {
    // the same one that amane shows
    let light = fs::read_dir(LIGHTS).ok()?.flatten().next()?.path();

    let most: u64 = fs::read_to_string(light.join("max_brightness")).ok()?.trim().parse().ok()?;

    fs::write(light.join("brightness"), (most * u64::from(percent) / 100).max(1).to_string()).ok()
}
