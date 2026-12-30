//! The lock screen.

use amane::{
    Center, Color, Column, Full, Image, LayerWindow, Lock, Monitor, Parent, Rectangle, Row,     Stack, Start, TextInput, Weight, Widget, children,
};

use crate::config::Settings;
use crate::i18n::t;
use crate::paths;
use crate::services::account::Account;
use crate::services::clock::Clock;
use crate::services::held::held;
use crate::services::player::Media;
use crate::services::track::Track;
use crate::theme::{Theme, alpha};
use crate::services::scenery::still;
use crate::ui::{self, BODY, Items, icon, icons, strong, text};

const INPUT: &str = "lock password";

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();
    let lock = held::<Lock>();
    let clock = Clock::read();
    let settings = Settings::read();

    let (width, height) = (monitor.width as f32, monitor.height as f32);

    let picture = Image::cover(still(&paths::expand(&settings.config.wallpaper.path))).thumbnail(240, 135).blurred(3);

    let white = Color::WHITE;

    // the field is about as wide as a password is long, and says what went wrong in its own place
    let (symbol, hint, ink) = match () {
        () if lock.checking() => (icons::LOCK, t("Checking", "Проверяю"), c.on_surface),
        () if lock.failed() => (icons::ERROR, t("Wrong password", "Неверный пароль"), c.error),
        () => (icons::LOCK, t("Password", "Пароль"), c.on_surface),
    };

    let mark: Rectangle = if lock.checking() {
        Rectangle::new().width(24.0).height(24.0).child(ui::loader(24.0, c.primary))
    } else {
        ui::boxed(24.0, 24.0, icon(symbol, 22.0, ink))
    };

    let field = Rectangle::new()
        .width(340.0)
        .height(56.0)
        .radius(Full)
        .fill(c.surface_container)
        .border(if lock.failed() { 2.0 } else { 0.0 }, c.error)
        .padding(amane::Padding { top: 0.0, right: 22.0, bottom: 0.0, left: 20.0 })
        .align_child(Start, Center)
        .child(
            Row::new(children![
                mark,
                TextInput::new(INPUT).placeholder(hint).password().focused().size(17.0).color(c.on_surface).reach(20.0, 16.0).on_submit(
                    |password| {
                        Lock::unlock(&password);

                        TextInput::set_text(INPUT, "");
                    }
                ),
            ])
            .gap(12.0)
            .align(Center)
            .width(Parent),
        );

    let digits = text(clock.time(), 190.0, alpha(white, 0.94)).font("Amend4 Clock");
    let date = text(clock.long_date(), 30.0, white).weight(Weight::Medium);

    let name = strong(Account::read().shown(), 24.0, white);

    let mut column: Items = vec![
        // the font leaves room under the digits for letters they do not have
        Box::new(Rectangle::new().width(ui::width_of(&digits)).height(190.0).child(digits)),
        Box::new(date),
        Box::new(ui::space(1.0, height * 0.1)),
        Box::new(ui::avatar(&c, 104.0)),
        Box::new(ui::boxed(ui::width_of(&name).min(560.0), 44.0, name.elide())),
        Box::new(field),
    ];

    if let Some(song) = playing() {
        column.push(Box::new(ui::space(1.0, 8.0)));
        column.push(Box::new(song));
    }

    // the compositor stretches a lock screen over its monitor, whatever size it asks for
    LayerWindow::new().width(1.0).height(1.0).child(Stack::new(children![
        Rectangle::new().width(width).height(height).fill(c.surface_dim),
        Rectangle::new().width(width).height(height).fill(picture),
        // even, so the clock and the field are as readable on any wallpaper
        Rectangle::new().width(width).height(height).fill(Color::rgba(0, 0, 0, 118)),
        Rectangle::new()
            .width(width)
            .height(height)
            .align_child(Center, Center)
            .child(Column::new(column).gap(6.0).align(Center)),
    ]))
}

fn playing() -> Option<Rectangle> {
    let media = Media::read();

    if !media.playing() || media.title().is_empty() {
        return None;
    }

    let track = Track::read();

    let mut row: Items = Vec::new();

    if let Some(path) = &track.cover {
        row.push(Box::new(Rectangle::new().width(36.0).height(36.0).radius(10.0).fill(Image::cover(path).thumbnail(96, 96))));
    }

    let name = if media.artist().is_empty() {
        String::from(media.title())
    } else {
        format!("{}, {}", media.title(), media.artist())
    };

    row.push(Box::new(text(name, BODY, Color::WHITE).elide()) as Box<dyn Widget>);

    for (id, symbol, action) in [
        ("lock play", icons::PAUSE, Media::play_pause as fn()),
        ("lock next", icons::SKIP_NEXT, Media::next as fn()),
    ] {
        let button = Rectangle::new()
            .width(40.0)
            .height(40.0)
            .radius(Full)
            .fill(alpha(Color::WHITE, ui::motion::hover(id) * 0.16))
            .align_child(Center, Center)
            .child(ui::icon(symbol, 24.0, Color::WHITE));

        row.push(Box::new(ui::tap(button, id, action)));
    }

    Some(Rectangle::new().width(420.0).height(48.0).align_child(Start, Center).child(
        Row::new(row).gap(10.0).align(Center).width(Parent),
    ))
}
