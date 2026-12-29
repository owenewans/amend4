mod field;
mod fields;
mod letters;
mod targets;

use std::rc::Rc;

use crate::graphics::{Area, Renderer};
use crate::input::{Target, focus};
use crate::{Color, Size, Text};

use super::Widget;

use field::Field;
use letters::{Letters, follow};

// shared, so the key handler kept after a redraw still reaches it
pub type TextHandler = Rc<dyn Fn(String)>;

const CURSOR_WIDTH: f32 = 1.5;

pub struct TextInput {
    // the view builds a fresh input on every redraw, so the text is kept under this name
    id: &'static str,

    placeholder: String,
    size: f32,
    color: Color,
    width: Size,

    // shows a dot in place of each letter
    password: bool,

    // takes the keyboard as soon as it is drawn, without a click
    focused: bool,

    // how much further than its letters the input can be pressed, across and down
    reach: (f32, f32),

    on_change: Option<TextHandler>,
    on_submit: Option<TextHandler>,
}

impl TextInput {
    pub fn new(id: &'static str) -> Self {
        Self {
            id,
            placeholder: String::new(),
            size: 16.0,
            color: Color::BLACK,
            width: Size::Parent,
            password: false,
            focused: false,
            reach: (0.0, 0.0),
            on_change: None,
            on_submit: None,
        }
    }

    pub fn width(mut self, width: impl Into<Size>) -> Self {
        self.width = width.into();

        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;

        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = color;

        self
    }

    // shown faded while the input is empty
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();

        self
    }

    pub fn password(mut self) -> Self {
        self.password = true;

        self
    }

    pub fn focused(mut self) -> Self {
        self.focused = true;

        self
    }

    // replaces what the input holds, with the cursor at the end
    pub fn set_text(id: &'static str, text: &str) {
        fields::set(id, Field::new(text));
    }

    // counts the space around the letters as part of the input, like the padding of the box it is in
    pub fn reach(mut self, across: f32, down: f32) -> Self {
        self.reach = (across, down);

        self
    }

    // runs after every change to the text, with the whole new text
    pub fn on_change(mut self, handler: impl Fn(String) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));

        self
    }

    // runs when Enter is pressed
    pub fn on_submit(mut self, handler: impl Fn(String) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));

        self
    }

    fn label(&self, content: impl Into<String>, color: Color) -> Text {
        Text::new(content).size(self.size).color(color)
    }

    // the color at a part of its strength
    fn faded(&self, part: f32) -> Color {
        let Color { r, g, b, a } = self.color;

        Color::rgba(r, g, b, (f32::from(a) * part) as u8)
    }

    // only what is in sight is drawn, since a pasted text can be very long
    fn draw_text(&self, renderer: &mut Renderer, area: Area, field: &Field) {
        let letters = Letters::new(&field.text, self.size, self.password);

        let focused = focus::has(self.id);
        let room = area.width - CURSOR_WIDTH;

        let scroll = if focused {
            follow(field.scroll, letters.edge(field.cursor), letters.width(), room)
        } else {
            0.0
        };

        fields::change(self.id, |field| field.scroll = scroll);

        let left = area.x - scroll;

        if focused && let Some(selected) = field.selected() {
            let (from, to) = (letters.edge(selected.start), letters.edge(selected.end));

            let marked = Area::new(left + from, area.y, to - from, area.height);

            renderer.rectangle(marked, self.faded(0.25), 3.0.into());
        }

        let seen = letters.within(scroll, scroll + area.width);

        let label = self.label(letters.text(seen.clone()), self.color);

        label.draw(renderer, Area::new(left + letters.edge(seen.start), area.y, area.width, area.height));

        if focused {
            let cursor = Area::new(left + letters.edge(field.cursor), area.y, CURSOR_WIDTH, area.height);

            renderer.rectangle(cursor, self.color, 0.0.into());
        }
    }
}

impl Widget for TextInput {
    fn width(&self) -> Size {
        self.width
    }

    fn height(&self) -> Size {
        self.label("", self.color).height()
    }

    fn draw(&self, renderer: &mut Renderer, area: Area) {
        let field = fields::get(self.id);

        // text longer than the input is cut off at its edge
        let mut inside = renderer.group();

        if field.text.is_empty() {
            self.label(self.placeholder.as_str(), self.faded(0.5)).draw(&mut inside, area);
        }

        self.draw_text(&mut inside, area, &field);

        renderer.clip(inside, area, 0.0.into());
    }

    fn collect_targets(&self, area: Area, targets: &mut Vec<Target>) {
        targets::collect_targets(self, area, targets);
    }
}
