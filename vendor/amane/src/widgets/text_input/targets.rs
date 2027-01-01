use std::rc::Rc;

use crate::Key;
use crate::graphics::Area;
use crate::input::focus::{Exchange, Typed, TypedHandler};
use crate::input::{Cursor, Handlers, KeyPress, Point, Target, focus};

use super::{TextHandler, TextInput, field::Outcome, fields, letters::Letters};

pub fn collect_targets(text_input: &TextInput, area: Area, targets: &mut Vec<Target>) {
    let id = text_input.id;
    let window = focus::drawn();
    let on_typed = typed_handler(text_input);

    // the handler holds this redraw's on_change and on_submit, so a focused input takes the new one
    if text_input.focused {
        focus::set(id, window, on_typed.clone());
    } else {
        focus::renew(id, on_typed.clone());
    }

    let (across, down) = text_input.reach;

    // the letters begin where the area does, which can be further in than what is pressed
    let nearest = letter_finder(text_input, across);

    let on_press = {
        let nearest = nearest.clone();

        move |point: Point| {
            // a text that was not typed into is shown from its start
            if !focus::has(id) {
                fields::change(id, |field| field.scroll = 0.0);
            }

            focus::set(id, window, on_typed.clone());

            let at = nearest(point);
            let count = fields::count_press(id, at);

            fields::change(id, |field| match count {
                1 => field.go(at, false),
                2 => field.select(field.word_at(at)),
                _ => field.select(0..field.length()),
            });
        }
    };

    let on_drag = move |point: Point| {
        let at = nearest(point);

        fields::change(id, |field| {
            // a hand that shakes a little does not undo a double click
            if at != field.cursor
                && !field
                    .selected()
                    .is_some_and(|selected| (selected.start..=selected.end).contains(&at))
            {
                field.go(at, true);
            }
        });
    };

    let handlers = Handlers {
        press: Some(Rc::new(on_press)),
        drag: Some(Rc::new(on_drag)),

        // keeps the press from counting for what is around the input
        click: Some(Rc::new(|_| {})),

        cursor: Some(Cursor::Text),
        ..Handlers::default()
    };

    let around = Area::new(
        area.x - across,
        area.y - down,
        area.width + across * 2.0,
        area.height + down * 2.0,
    );

    targets.push(Target::new(around, handlers));
}

// which letter the cursor goes in front of for a place in the input
fn letter_finder(text_input: &TextInput, across: f32) -> Rc<dyn Fn(Point) -> usize> {
    let (id, size, password) = (text_input.id, text_input.size, text_input.password);

    Rc::new(move |point| {
        let field = fields::get(id);

        Letters::new(&field.text, size, password).nearest(point.x - across + field.scroll)
    })
}

fn typed_handler(text_input: &TextInput) -> TypedHandler {
    let id = text_input.id;

    let on_change = text_input.on_change.clone();
    let on_submit = text_input.on_submit.clone();
    let password = text_input.password;

    Rc::new(move |typed: Typed| {
        let outcome = match typed {
            Typed::Press(press) => match press.key {
                Key::Enter => {
                    submit(id, on_submit.as_ref(), password);

                    return true;
                }

                // leaves the input and still reaches the window, which may want to close
                Key::Escape => {
                    focus::clear();

                    return false;
                }

                // nothing to move through and nothing to take away, but the window may have
                Key::Left | Key::Right | Key::Home | Key::End | Key::Backspace | Key::Delete
                    if fields::get(id).text.is_empty() =>
                {
                    return false;
                }

                _ => edit(id, press, password),
            },

            Typed::Paste(text) => Outcome {
                changed: fields::change(id, |field| field.insert(&text)),
                ..Outcome::default()
            },
        };

        if let Some(copied) = outcome.copied {
            focus::ask(Exchange::Copy(copied));
        }

        if outcome.paste {
            focus::ask(Exchange::Paste(id));
        }

        // it is stored by now, so the handler reads the new text
        if outcome.changed
            && let Some(on_change) = &on_change
        {
            on_change(fields::get(id).text);
        }

        true
    })
}

fn submit(id: &'static str, on_submit: Option<&TextHandler>, password: bool) {
    let Some(on_submit) = on_submit else {
        return;
    };

    on_submit(fields::get(id).text);

    if password {
        TextInput::set_text(id, "")
    }
}

fn edit(id: &'static str, press: KeyPress, password: bool) -> Outcome {
    fields::change(id, |field| field.apply(press, password))
}
