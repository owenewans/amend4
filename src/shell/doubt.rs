use std::time::{Duration, Instant};

use amane::{Animation, Column, Key, Layer, LayerWindow, Monitor, Rectangle, Service, children};

use super::ask::{WIDTH, dialog, inside};
use super::toasts::is_here;
use crate::i18n::t;
use crate::services::held::shared;
use crate::services::looks::{self, Look as Theming};
use crate::theme::{Scheme, Theme};
use crate::ui::card::{self, Press, Tone};
use crate::ui::{self, Look, icons, motion};

const NAME: &str = "amend4-doubt";
const SIGN: f32 = 36.0;

struct Asked {
    id: String,
    name: String,
    icon: String,
    about: String,
    again: bool,
    since: Instant,
}

pub struct Doubt {
    asked: Option<Asked>,
    shown: Animation,
}

shared!(Doubt);

impl Service for Doubt {
    fn new() -> Self {
        Self { asked: None, shown: motion::animation(0) }
    }

    fn listen() {}
}

pub fn ask(look: &Theming) -> impl Fn() + Clone + use<> {
    let (id, name, icon, about) = (look.id.clone(), look.name.clone(), look.icon.clone(), String::from(look.about.text()));

    move || {
        let mut doubt = Doubt::write();

        doubt.shown = motion::animation(260);
        doubt.shown.to(1.0);

        doubt.asked = Some(Asked { id: id.clone(), name: name.clone(), icon: icon.clone(), about: about.clone(), again: false, since: Instant::now() });
    }
}

fn close() {
    Doubt::write().asked = None;
}

fn go_on() {
    const REST: Duration = Duration::from_millis(500);

    let mut doubt = Doubt::write();

    match doubt.asked.take() {
        Some(asked) if asked.since.elapsed() < REST => doubt.asked = Some(asked),
        Some(asked) if !asked.again => doubt.asked = Some(Asked { again: true, since: Instant::now(), ..asked }),
        Some(asked) => {
            drop(doubt);

            looks::open(&asked.id);
        }
        None => {}
    }
}

pub fn view(monitor: &Monitor) -> LayerWindow {
    let doubt = Doubt::read();

    let Some(asked) = doubt.asked.as_ref().filter(|_| is_here(monitor)) else {
        return super::away(NAME, Layer::Overlay);
    };

    let c = Theme::colors();

    dialog(&c, monitor, NAME, WIDTH, content(&c, asked), doubt.shown.value(), |key| {
        if key == Key::Escape {
            close();
        }
    })
}

fn content(c: &Scheme, asked: &Asked) -> Column {
    let inside = inside();

    let (title, detail, label, symbol) = if asked.again {
        (
            t("Turn it on anyway?", "Всё равно включить?"),
            format!("{} {}", t("The shell will change the settings file of", "Шелл изменит файл настроек программы"), asked.name),
            t("Turn on", "Включить"),
            icons::CHECK,
        )
    } else {
        (
            t("Does not work as it should", "Работает не так, как нужно"),
            String::from(t("Colors and the background may come in part or not at all", "Цвета и фон могут примениться частично или совсем не примениться")),
            t("Go on", "Дальше"),
            icons::CHEVRON_RIGHT,
        )
    };

    let program = card::told(c, inside, ui::app(c, &asked.icon, SIGN), &asked.name, &asked.about);

    let buttons = vec![
        Press::new("doubt cancel", t("Cancel", "Отмена"), Look::Plain, close),
        Press::new("doubt go on", label, Look::Filled, go_on).symbol(symbol),
    ];

    Column::new(children![
        card::hero(c, Tone::Error, icons::ERROR, inside, title, &[&detail]),
        Rectangle::new().width(inside).height(ui::height_of(&program)).child(ui::rows(vec![program])),
        card::presses(c, inside, buttons),
    ])
    .gap(ui::APART)
}
