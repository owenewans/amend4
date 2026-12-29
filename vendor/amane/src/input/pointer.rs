use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::{Button, Cursor, Scroll};

use super::Target;

#[derive(Default)]
pub struct Pointer {
    // the hit areas of the last drawn frame
    targets: Vec<Target>,

    x: f32,
    y: f32,

    // positions in targets, which stay the same across redraws of an unchanged layout
    hovered: Vec<usize>,
    pressed: Option<usize>,
    dragged: Option<usize>,

    // the last scroll, until what is under the pointer since then has been told
    scrolled: Option<Instant>,
}

// what passes by under a resting pointer is not told, only what is there in the end
const RESTS: Duration = Duration::from_millis(200);

impl Pointer {
    // the hit areas of a new frame replace the last frame's; returns whether a handler ran
    pub fn set_targets(&mut self, targets: Vec<Target>) -> bool {
        let old = std::mem::replace(&mut self.targets, targets);

        self.pressed = self.pressed.and_then(|index| self.moved(&old, index));
        self.dragged = self.dragged.and_then(|index| self.moved(&old, index));

        let mut told = false;

        for index in std::mem::take(&mut self.hovered) {
            if let Some(index) = self.moved(&old, index) {
                self.hovered.push(index);
            } else if let Some(hover) = old.get(index).and_then(|target| target.handlers.hover.as_ref()) {
                // it is gone, and nobody else would tell it that the pointer is too
                hover(false);

                told = true;
            }
        }

        if self.scrolled.is_some_and(|at| at.elapsed() >= RESTS) {
            self.scrolled = None;

            told |= self.move_to(self.x, self.y);
        }

        told
    }

    // where a target of the last frame is in this one
    fn moved(&self, old: &[Target], index: usize) -> Option<usize> {
        let Some(name) = old.get(index).and_then(|target| target.handlers.name) else {
            return Some(index);
        };

        let same = |target: &Target| target.handlers.name == Some(name);

        // most of the time nothing has changed
        if self.targets.get(index).is_some_and(same) {
            return Some(index);
        }

        self.targets.iter().position(same)
    }

    // the innermost target under the pointer that has the handler asked for
    fn find_topmost(&self, has_handler: fn(&Target) -> bool) -> Option<usize> {
        let mut topmost = None;

        // children are collected after their parents, so the last match is the innermost
        for (index, target) in self.targets.iter().enumerate() {
            if target.contains(self.x, self.y) && has_handler(target) {
                topmost = Some(index);
            }
        }

        topmost
    }

    // hover

    pub fn move_to(&mut self, x: f32, y: f32) -> bool {
        self.x = x;
        self.y = y;

        let mut inside = Vec::new();

        for (index, target) in self.targets.iter().enumerate() {
            if target.handlers.hover.is_some() && target.contains(x, y) {
                inside.push(index);
            }
        }

        self.update_hovered(inside)
    }

    pub fn leave(&mut self) -> bool {
        self.scrolled = None;

        // a button let go outside the window is not a click
        self.pressed = None;

        // the release will not reach this window, so the drag ends here
        let stopped = self.stop_drag();

        self.update_hovered(Vec::new()) || stopped
    }

    // tells the targets the pointer entered or left, and returns whether any were told
    fn update_hovered(&mut self, inside: Vec<usize>) -> bool {
        let mut changed = false;

        for &index in &self.hovered {
            if !inside.contains(&index) {
                changed |= self.notify(index, false);
            }
        }

        for &index in &inside {
            if !self.hovered.contains(&index) {
                changed |= self.notify(index, true);
            }
        }

        self.hovered = inside;

        changed
    }

    fn notify(&self, index: usize, inside: bool) -> bool {
        // a redraw since the pointer entered may have removed this target
        let Some(target) = self.targets.get(index) else {
            return false;
        };

        let Some(hover) = &target.handlers.hover else {
            return false;
        };

        hover(inside);

        true
    }

    // motion

    // tells the innermost target under the pointer where the pointer is on it
    pub fn report_motion(&self) -> bool {
        let Some(index) = self.find_topmost(|target| target.handlers.motion.is_some()) else {
            return false;
        };

        let target = &self.targets[index];

        let Some(motion) = &target.handlers.motion else {
            return false;
        };

        let point = target.point(self.x, self.y);

        motion(point);

        true
    }

    // the look asked for by the innermost target under the pointer
    pub fn cursor(&self) -> Cursor {
        let Some(index) = self.find_topmost(|target| target.handlers.cursor.is_some()) else {
            return Cursor::Default;
        };

        self.targets[index]
            .handlers
            .cursor
            .unwrap_or(Cursor::Default)
    }

    // click

    pub fn press(&mut self) {
        self.pressed = self.find_topmost(|target| target.handlers.click.is_some());
    }

    // a click only counts when the button is let go over the widget it was pressed on
    pub fn release(&mut self, button: Button) -> bool {
        let Some(pressed) = self.pressed.take() else {
            return false;
        };

        let released = self.find_topmost(|target| target.handlers.click.is_some());

        if released != Some(pressed) {
            return false;
        }

        let Some(click) = &self.targets[pressed].handlers.click else {
            return false;
        };

        click(button);

        true
    }

    // drag

    pub fn start_drag(&mut self) -> bool {
        self.dragged = self.find_topmost(|target| target.handlers.drag.is_some());

        let target = self.dragged.and_then(|index| self.targets.get(index));

        if let Some(target) = target
            && let Some(press) = &target.handlers.press
        {
            press(target.point(self.x, self.y));

            return true;
        }

        self.drag()
    }

    // returns whether a handler ran
    pub fn stop_drag(&mut self) -> bool {
        let Some(target) = self.dragged.take().and_then(|index| self.targets.get(index)) else {
            return false;
        };

        let Some(release) = &target.handlers.release else {
            return false;
        };

        release();

        true
    }

    // keeps reporting to the target pressed on, even after the pointer leaves it
    pub fn drag(&self) -> bool {
        let Some(index) = self.dragged else {
            return false;
        };

        // a redraw since the press may have removed this target
        let Some(target) = self.targets.get(index) else {
            return false;
        };

        let Some(drag) = &target.handlers.drag else {
            return false;
        };

        let point = target.point(self.x, self.y);

        drag(point);

        true
    }

    // scroll

    pub fn scroll(&mut self, scroll: Scroll) -> bool {
        let Some(topmost) = self.find_topmost(|target| target.handlers.scroll.is_some()) else {
            return false;
        };

        let Some(handler) = &self.targets[topmost].handlers.scroll else {
            return false;
        };

        handler(scroll);

        self.scrolled = Some(Instant::now());

        true
    }

    // drop

    // returns whether a handler ran
    pub fn drop_files(&mut self, x: f32, y: f32, files: Vec<PathBuf>) -> bool {
        self.x = x;
        self.y = y;

        let Some(index) = self.find_topmost(|target| target.handlers.drop.is_some()) else {
            return false;
        };

        let Some(drop) = &self.targets[index].handlers.drop else {
            return false;
        };

        drop(files);

        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::graphics::Area;
    use crate::input::Handlers;

    type Told = Rc<RefCell<Vec<(u64, bool)>>>;

    fn row(name: u64, top: f32, told: &Told) -> Target {
        let (hovered, clicked) = (Rc::clone(told), Rc::clone(told));

        let handlers = Handlers {
            name: Some(name),
            hover: Some(Rc::new(move |inside| hovered.borrow_mut().push((name, inside)))),
            click: Some(Rc::new(move |_| clicked.borrow_mut().push((name + 100, true)))),
            ..Handlers::default()
        };

        Target::new(Area::new(0.0, top, 100.0, 10.0), handlers)
    }

    #[test]
    fn what_has_a_name_is_known_again_at_another_place() {
        let told = Told::default();

        let mut pointer = Pointer::default();

        pointer.set_targets(vec![row(1, 0.0, &told), row(2, 10.0, &told), row(3, 20.0, &told)]);

        assert!(pointer.move_to(5.0, 15.0));

        pointer.press();

        // the first one is left out, and the second one is still under the pointer
        assert!(!pointer.set_targets(vec![row(2, 10.0, &told), row(3, 20.0, &told)]));
        assert!(!pointer.move_to(6.0, 15.0));
        assert!(pointer.release(Button::Left));

        // now that one is gone as well
        assert!(pointer.set_targets(vec![row(3, 20.0, &told)]));

        assert_eq!(*told.borrow(), [(2, true), (102, true), (2, false)]);
    }

    #[test]
    fn what_a_list_stops_at_is_told_once_it_rests() {
        let told = Told::default();

        let mut pointer = Pointer::default();

        pointer.set_targets(vec![row(1, 0.0, &told), row(2, 10.0, &told)]);
        pointer.move_to(5.0, 5.0);

        pointer.scrolled = Some(Instant::now());

        assert!(!pointer.set_targets(vec![row(1, -10.0, &told), row(2, 0.0, &told)]));

        pointer.scrolled = Instant::now().checked_sub(RESTS);

        assert!(pointer.set_targets(vec![row(1, -10.0, &told), row(2, 0.0, &told)]));

        assert_eq!(*told.borrow(), [(1, true), (1, false), (2, true)]);
    }
}
