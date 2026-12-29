use std::ops::Range;

use crate::Weight;
use crate::graphics::font;

// stands in for every letter of a password
const DOT: char = '•';

// the letters of an input as they are drawn, and where each of them begins
pub struct Letters {
    shown: Vec<char>,

    // one more than there are letters, the last is where the text ends
    edges: Vec<f32>,
}

impl Letters {
    pub fn new(text: &str, size: f32, password: bool) -> Self {
        let font = font::load_weighted(None, Weight::Regular);

        let shown: Vec<char> = text.chars().map(|letter| if password { DOT } else { letter }).collect();

        let mut edges = Vec::with_capacity(shown.len() + 1);
        let mut pen = 0.0;

        edges.push(pen);

        for letter in &shown {
            pen += font::measure_letter(font, *letter, size).advance;

            edges.push(pen);
        }

        Self { shown, edges }
    }

    pub fn edge(&self, letter: usize) -> f32 {
        self.edges[letter.min(self.shown.len())]
    }

    pub fn width(&self) -> f32 {
        self.edge(usize::MAX)
    }

    // the gap between two letters that is closest to a place
    pub fn nearest(&self, x: f32) -> usize {
        let after = self.edges.partition_point(|edge| *edge < x).min(self.shown.len());

        let Some(before) = after.checked_sub(1) else {
            return 0;
        };

        if x - self.edges[before] < self.edges[after] - x { before } else { after }
    }

    // the letters of which something can be seen between two places
    pub fn within(&self, left: f32, right: f32) -> Range<usize> {
        let first = self.edges.partition_point(|edge| *edge <= left).saturating_sub(1);
        let last = self.edges.partition_point(|edge| *edge < right).min(self.shown.len());

        first.min(last)..last
    }

    pub fn text(&self, range: Range<usize>) -> String {
        self.shown[range].iter().collect()
    }
}

// how far a text has to go to the left so that its cursor is in sight, starting from where it was
pub fn follow(scroll: f32, cursor: f32, text: f32, room: f32) -> f32 {
    let most = (text - room).max(0.0);

    scroll.min(cursor).max(cursor - room).clamp(0.0, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_belongs_to_the_closest_gap() {
        let letters = Letters {
            shown: vec!['a'; 3],
            edges: vec![0.0, 10.0, 20.0, 30.0],
        };

        assert_eq!(letters.nearest(-5.0), 0);
        assert_eq!(letters.nearest(4.0), 0);
        assert_eq!(letters.nearest(6.0), 1);
        assert_eq!(letters.nearest(24.0), 2);
        assert_eq!(letters.nearest(500.0), 3);

        assert_eq!(letters.within(0.0, 30.0), 0..3);
        assert_eq!(letters.within(10.0, 20.0), 1..2);
        assert_eq!(letters.within(12.0, 21.0), 1..3);
        assert_eq!(letters.within(40.0, 50.0), 3..3);

        let nothing = Letters::new("", 16.0, false);

        assert_eq!(nothing.nearest(5.0), 0);
        assert_eq!(nothing.within(0.0, 10.0), 0..0);
        assert_eq!(nothing.width(), 0.0);
    }

    #[test]
    fn long_text_goes_along_with_the_cursor() {
        // it fits
        assert_eq!(follow(0.0, 50.0, 80.0, 100.0), 0.0);

        // typed past the edge, back to the middle, and back to the start
        assert_eq!(follow(0.0, 300.0, 300.0, 100.0), 200.0);
        assert_eq!(follow(200.0, 250.0, 300.0, 100.0), 200.0);
        assert_eq!(follow(200.0, 40.0, 300.0, 100.0), 40.0);

        // letters that go away do not leave a hole at the end
        assert_eq!(follow(200.0, 150.0, 150.0, 100.0), 50.0);
        assert_eq!(follow(200.0, 60.0, 60.0, 100.0), 0.0);
    }
}
