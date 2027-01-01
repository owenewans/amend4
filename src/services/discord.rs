//! Discord shows what it is doing only in the picture of its icon in the tray. This tells the pictures
//! apart by their colours, and gives a drawing of ours for each.

use std::path::PathBuf;

/// Whether an icon in the tray is the one of Discord.
pub fn is_it(id: &str) -> bool {
    id.to_lowercase().starts_with("discord")
}

/// The drawing for a picture with these pixels, or None when it is not one of the known.
pub fn sign(width: u32, height: u32, colors: &[u8]) -> Option<PathBuf> {
    let (across, down) = (width as f32, height as f32);

    let solid: Vec<(f32, f32, [f32; 3])> = colors
        .chunks_exact(4)
        .enumerate()
        .filter(|(_, pixel)| pixel[3] > 128)
        .map(|(index, pixel)| {
            let place = |at: u32, long: f32| (at as f32 + 0.5) / long;

            let (x, y) = (index as u32 % width, index as u32 / width);

            (place(x, across), place(y, down), [pixel[0], pixel[1], pixel[2]].map(f32::from))
        })
        .collect();

    let all = solid.len() as f32;

    if all < across * down * 0.1 {
        return None;
    }

    let green = solid.iter().filter(|(_, _, [red, green, blue])| *green > red + 20.0 && *green > blue + 10.0).count() as f32;

    if green > all * 0.8 {
        return named(if all > across * down * 0.4 { "discord-speaking" } else { "discord-call" });
    }

    let red: Vec<(f32, f32)> =
        solid.iter().filter(|(_, _, [red, green, blue])| *red > 150.0 && *red > green * 1.6 && *red > blue * 1.6).map(|(x, y, _)| (*x, *y)).collect();

    let count = red.len() as f32;

    if count < all * 0.05 {
        return if is_white(&solid) { named("discord") } else { None };
    }

    let x = red.iter().map(|(x, _)| x).sum::<f32>() / count;
    let y = red.iter().map(|(_, y)| y).sum::<f32>() / count;

    if x > 0.6 && y < 0.4 {
        return named("discord-unread");
    }

    let is_middle = |from: f32, to: f32, at: f32| at > from && at < to;

    if !is_middle(0.35, 0.65, x) || !is_middle(0.35, 0.7, y) {
        return None;
    }

    let head = solid.iter().any(|(x, y, _)| is_middle(0.45, 0.55, *x) && is_middle(0.2, 0.36, *y));

    named(if head { "discord-muted" } else { "discord-deafened" })
}

fn is_white(solid: &[(f32, f32, [f32; 3])]) -> bool {
    let white = solid.iter().filter(|(_, _, color)| color.iter().all(|part| *part > 180.0)).count();

    white * 2 > solid.len()
}

fn named(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(format!("{name}.svg")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const RED: [u8; 4] = [237, 66, 69, 255];
    const GREEN: [u8; 4] = [67, 181, 129, 255];
    const CLEAR: [u8; 4] = [0; 4];

    fn told(color: impl Fn(i32, i32) -> [u8; 4]) -> Option<String> {
        let colors: Vec<u8> = (0..24 * 24).flat_map(|index| color(index % 24, index / 24)).collect();

        sign(24, 24, &colors).map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
    }

    fn within(x: i32, y: i32, middle: (i32, i32), reach: i32) -> bool {
        (x - middle.0).pow(2) + (y - middle.1).pow(2) <= reach.pow(2)
    }

    #[test]
    fn every_state_has_a_sign() {
        let logo = |x: i32, y: i32| if (4..20).contains(&y) && (1..23).contains(&x) { WHITE } else { CLEAR };

        assert_eq!(told(logo).as_deref(), Some("discord"));
        assert_eq!(told(|x, y| if within(x, y, (19, 4), 4) { RED } else { logo(x, y) }).as_deref(), Some("discord-unread"));
        assert_eq!(told(|x, y| if within(x, y, (12, 12), 10) { GREEN } else { CLEAR }).as_deref(), Some("discord-speaking"));

        let ring = |x: i32, y: i32| within(x, y, (12, 12), 10) && !within(x, y, (12, 12), 8);

        assert_eq!(told(|x, y| if ring(x, y) { GREEN } else { CLEAR }).as_deref(), Some("discord-call"));

        let crossed = |x: i32, y: i32| (x - y).abs() < 2 && (2..22).contains(&x);

        let microphone = |x: i32, y: i32| (9..15).contains(&x) && (1..20).contains(&y);
        let headphones = |x: i32, y: i32| (12..20).contains(&y) && ((2..7).contains(&x) || (17..22).contains(&x));

        assert_eq!(told(|x, y| if crossed(x, y) { RED } else if microphone(x, y) { WHITE } else { CLEAR }).as_deref(), Some("discord-muted"));
        assert_eq!(told(|x, y| if crossed(x, y) { RED } else if headphones(x, y) { WHITE } else { CLEAR }).as_deref(), Some("discord-deafened"));
    }

    #[test]
    fn a_picture_it_does_not_know_stays_as_it_is() {
        assert_eq!(told(|_, _| CLEAR), None);
        assert_eq!(told(|_, _| [90, 100, 240, 255]), None);
        assert_eq!(told(|x, _| if x < 6 { RED } else { WHITE }), None);
    }

    #[test]
    fn only_discord_is_discord() {
        assert!(is_it("discord") && is_it("Discord Canary"));
        assert!(!is_it("steam") && !is_it("TelegramDesktop"));
    }
}
