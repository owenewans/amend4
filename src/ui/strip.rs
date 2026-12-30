//! Pictures in a row, the way a Material carousel shows them: the chosen one is large, those next to
//! it are narrow, and of the rest there is only as much as it takes to know them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use amane::{Center, Color, Image, Rectangle, Row, Stack, Start, Widget};

use super::{BODY, INNER, Items, ROW_GAP, at, boxed, corner, joined, motion, strong, tap, width_of};
use crate::theme::{Scheme, alpha};

/// They are pieces of one thing, like buttons that are joined.
const GAP: f32 = ROW_GAP;

/// The tile the icon is on.
const PLATE: f32 = 44.0;

pub struct Piece {
    /// Its name for the pointer, which has to be the only one of its kind.
    pub id: String,
    /// Width over height.
    pub shape: f32,
    /// What it shows, as soon as that can be drawn.
    pub picture: Option<PathBuf>,
    /// Whether there is a picture at all. It may still be on its way into memory.
    pub any: bool,
    /// Its icon, this large.
    pub sign: Box<dyn Fn(f32) -> Rectangle>,
    /// Something in the corner of the picture.
    pub corner: Option<Rectangle>,
}

pub struct Strip {
    pub drawn: Rectangle,
    pub width: f32,
}

/// How wide every piece is. The ones that are too far away to fit have no width at all.
pub fn widths(shapes: &[f32], chosen: usize, height: f32, most: f32) -> Vec<f32> {
    let mut widths = vec![0.0; shapes.len()];

    let Some(shape) = shapes.get(chosen) else {
        return widths;
    };

    let large = (height * shape).clamp(height * 0.72, height * 1.8).min(most * 0.64).round();

    let next = if shapes.len() <= 3 { 0.56 } else { 0.4 };

    let (medium, small) = ((height * next).round(), (height * 0.17).max(56.0).round());

    widths[chosen] = large;

    let mut left = most - large;

    let mut others: Vec<usize> = (0..shapes.len()).filter(|index| *index != chosen).collect();

    others.sort_by_key(|index| index.abs_diff(chosen));

    for (place, index) in others.into_iter().enumerate() {
        let width = if place < 2 { medium } else { small };

        // what is further away would leave a hole
        if left < width + GAP {
            break;
        }

        widths[index] = width;

        left -= width + GAP;
    }

    widths
}

/// The whole row, of pieces and what is between them.
fn length(widths: &[f32]) -> f32 {
    widths.iter().map(|width| width + gap(*width)).sum::<f32>() - GAP
}

/// A piece on its way out takes its gap along.
fn gap(width: f32) -> f32 {
    GAP * (width / 24.0).clamp(0.0, 1.0)
}

/// Draws it `height` tall and at most `most` wide. A click on a piece runs `act` with its number.
pub fn view(
    c: &Scheme,
    name: &str,
    pieces: Vec<Piece>,
    chosen: usize,
    (height, most): (f32, f32),
    act: impl Fn(usize) + Clone + 'static,
) -> Strip {
    let shapes: Vec<f32> = pieces.iter().map(|piece| piece.shape).collect();

    let rest = widths(&shapes, chosen, height, most);
    let width = length(&rest);

    let now: Vec<f32> = pieces
        .iter()
        .zip(&rest)
        .map(|(piece, rest)| motion::spring(format!("{name} {} width", piece.id), *rest).max(0.0))
        .collect();

    // the widths overshoot, and the middle stays where it is
    let mut x = (width - length(&now)) / 2.0;

    let first = rest.iter().position(|width| *width > 0.0);
    let last = rest.iter().rposition(|width| *width > 0.0);

    let mut row: Items = Vec::new();

    for (index, (piece, wide)) in pieces.into_iter().zip(now).enumerate() {
        if wide >= 1.0 {
            let act = act.clone();

            let id = piece.id.clone();
            let ends = (first == Some(index), last == Some(index));
            let drawn = drawn(c, name, piece, index == chosen, ends, (wide, height));

            row.push(Box::new(at(x, 0.0, tap(drawn, &id, move || act(index)))));
        }

        x += wide + gap(wide);
    }

    Strip { drawn: Rectangle::new().width(width).height(height).child(Stack::new(row).width(width).height(height)), width }
}

fn drawn(c: &Scheme, name: &str, piece: Piece, chosen: bool, ends: (bool, bool), (wide, height): (f32, f32)) -> Rectangle {
    let Piece { id, shape, picture, any, sign, corner: extra } = piece;

    let on = motion::glide(format!("{name} {id} chosen"), if chosen { 1.0 } else { 0.0 }, motion::STEADY);
    let seen = motion::glide(format!("{name} {id} seen"), if picture.is_some() { 1.0 } else { 0.0 }, motion::QUICK);

    let whole = || Rectangle::new().width(wide).height(height);

    let mut layers: Items = Vec::new();

    if let Some(path) = picture {
        // it stays as large as it is, and a narrow piece shows the middle of it
        let full = (height * shape).max(wide).round();

        layers.push(Box::new(at(
            ((wide - full) / 2.0).round(),
            0.0,
            Rectangle::new().width(full).height(height).fill(Image::cover(path)).opacity(seen),
        )));
    }

    let shade = 0.36 * (1.0 - on);

    if any && shade > 0.0 {
        layers.push(Box::new(whole().fill(alpha(Color::rgb(0, 0, 0), shade))));
    }

    let over = motion::hover(&id) * (1.0 - on);

    if over > 0.0 {
        layers.push(Box::new(whole().fill(alpha(c.on_surface, 0.1 * over))));
    }

    if any {
        // the large one is told by what is written under it
        if on < 1.0 {
            let size = PLATE.min(wide - 8.0).max(1.0);

            let plate = Rectangle::new()
                .width(size)
                .height(size)
                .radius(super::tile_corner(size))
                .fill(c.surface_container)
                .align_child(Center, Center)
                .child(sign(size));

            layers.push(Box::new(at((wide - size) / 2.0, height - size - 14.0, plate.opacity(1.0 - on))));
        }
    } else {
        let size = (height * 0.3).min(wide * 0.62).round().max(1.0);

        layers.push(Box::new(boxed(wide, height, sign(size))));
    }

    // round where the row ends, and the large one is round on all sides
    let round = |side: &str, end: bool| {
        let rest = motion::glide(format!("{name} {id} {side} corner"), if end || chosen { corner() } else { INNER }, motion::STEADY);

        super::squeezed(&id, rest, rest * 0.6).min(wide / 2.0)
    };

    let (left, right) = (round("left", ends.0), round("right", ends.1));

    let shaped = |rectangle: Rectangle| joined(rectangle, (true, false), left, right);

    // a dark window would have no end on a dark panel
    layers.push(Box::new(shaped(whole()).border(1.0, super::rim(c))));

    if let Some(extra) = extra {
        layers.push(Box::new(at(wide - width_of(&extra) - 8.0, 8.0, extra)));
    }

    shaped(whole()).fill(c.surface_container_highest).clip().child(Stack::new(layers).width(wide).height(height))
}

/// What the large one is called, and where it is. `key` tells one from the other.
pub fn caption(c: &Scheme, key: &str, sign: Rectangle, name: String, place: &str, (width, height): (f32, f32)) -> Rectangle {
    const GAP: f32 = 12.0;

    let here = motion::fresh("strip caption", key);

    let mut room = width - width_of(&sign) - GAP;

    let mut line: Items = vec![Box::new(sign)];

    let place = (!place.is_empty()).then(|| {
        let words = strong(place, BODY, c.on_secondary_container);
        let wide = (width_of(&words) + 20.0).max(28.0);

        room -= wide + GAP;

        Rectangle::new().width(wide).height(28.0).radius(super::tile_corner(28.0)).fill(c.secondary_container).align_child(Center, Center).child(words)
    });

    let name = strong(name, 20.0, c.on_surface);
    let wide = width_of(&name).min(room - 16.0);

    line.push(Box::new(Rectangle::new().width(wide).height(28.0).align_child(Start, Center).child(name.elide())));
    line.extend(place.map(|place| Box::new(place) as Box<dyn Widget>));

    boxed(width, height, Row::new(line).gap(GAP).align(Center)).opacity(here)
}

thread_local! {
    /// The pictures that are on the screen, by what they belong to.
    static SHOWN: RefCell<HashMap<String, PathBuf>> = RefCell::default();
}

/// Nothing moves over from where it was the last time.
pub fn forget(name: &str) {
    SHOWN.with_borrow_mut(HashMap::clear);

    motion::forget_all(&format!("{name} "));
}

/// The picture to show for something. A newer one takes over once it can be drawn, and until then the
/// one before it stays.
pub fn picture(id: &str, newest: Option<&Path>) -> Option<PathBuf> {
    SHOWN.with_borrow_mut(|shown| {
        if let Some(newest) = newest.filter(|newest| shown.get(id).is_none_or(|known| known != newest) && Image::loaded(newest)) {
            shown.insert(String::from(id), newest.to_path_buf());
        }

        shown.get(id).cloned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_one_is_the_widest_and_everything_fits() {
        for count in 1..40 {
            for chosen in 0..count {
                let widths = widths(&vec![1.6; count], chosen, 360.0, 1500.0);

                assert!(length(&widths) <= 1500.0, "{count} pieces are too wide");
                assert!(widths.iter().enumerate().all(|(index, width)| index == chosen || *width < widths[chosen]));

                // those that are left out are all at the ends
                let seen: Vec<usize> = (0..count).filter(|index| widths[*index] > 0.0).collect();

                assert_eq!(seen.last().unwrap() - seen[0] + 1, seen.len());
            }
        }
    }

    #[test]
    fn a_narrow_window_is_not_shown_wide() {
        let of = |shape: f32| widths(&[shape, 1.0], 0, 400.0, 1500.0)[0];

        assert_eq!((of(1.0), of(0.3), of(5.0)), (400.0, 288.0, 720.0));
        assert!(widths(&[], 0, 400.0, 1500.0).is_empty());
    }
}
