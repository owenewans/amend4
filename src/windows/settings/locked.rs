//! The page for the lock screen, which shows it in small as it will be.

use amane::Shape as _;

use super::*;
use crate::config::{LockBack, LockForm, LockMove, LockPlace, LockScreen, LockSigns};
use crate::services::greet::{self, Entrance, State};
use crate::services::locking::Locking;
use crate::services::wallpapers::Wallpapers;
use crate::shell::lock;
use crate::ui::shapes::{Form, form_at, shape};

pub fn page(pen: Pen) -> Vec<Section> {
    let c = pen.c;

    let config = Settings::read().config.clone();
    let lock = &config.lock;

    let mut clock = dials::<LockDial>(pen, &lock.clock);

    let size = pen.number("lock size", icons::FORMAT_SIZE, t("Size", "Размер"), (f32::from(lock.size.clamp(50, 160)), 50.0, 160.0), "%", |size| {
        Settings::slide(move |config| config.lock.size = (size / 5.0).round() as u8 * 5);
    });

    // the date is the last of them, and the weather belongs beside it
    clock.insert(clock.len() - 1, size);

    clock.push(pen.toggle("lock weather", icons::PARTLY_CLOUDY_DAY, t("Weather", "Погода"), lock.weather, |config, on| config.lock.weather = on));

    let places = drawn(
        pen,
        t("Lock position", "Положение на экране"),
        3,
        &[
            (LockPlace::Middle, t("Middle", "По центру")),
            (LockPlace::Edges, t("Top and bottom", "Сверху и снизу")),
            (LockPlace::Corner, t("Corner", "В углу")),
        ],
        lock.place,
        |place, width| place_drawing(c, place, width),
        |place| Settings::change(|config| config.lock.place = place),
    );

    let forms = drawn(
        pen,
        t("Lock shape", "Фигура замка"),
        4,
        &[
            (LockForm::Cookie, t("Cookie", "Печенье")),
            (LockForm::Clover, t("Clover", "Клевер")),
            (LockForm::Sun, t("Sun", "Солнце")),
            (LockForm::Circle, t("Circle", "Круг")),
        ],
        lock.form,
        |form, width| {
            let form = lock::form_of(form);

            vec![Box::new(ui::boxed(width, DRAWING, shape(form, 44.0, 0.0, c.primary))) as Box<dyn Widget>]
        },
        |form| Settings::change(|config| config.lock.form = form),
    );

    let signs = pen.pick(
        "lock signs",
        icons::KEY,
        t("Typed letters", "Введённые буквы"),
        &[
            (LockSigns::Shapes, t("Shapes", "Фигуры")),
            (LockSigns::Dots, t("Dots", "Точки")),
            (LockSigns::Hidden, t("Hidden", "Скрыты")),
        ],
        lock.signs,
        |config, signs| config.lock.signs = signs,
    );

    let moves = drawn(
        pen,
        t("Lock animation", "Анимация блокировки"),
        5,
        &[
            (LockMove::Bloom, t("Shape", "Фигура")),
            (LockMove::Curtain, t("Curtain", "Занавес")),
            (LockMove::Doors, t("Doors", "Створки")),
            (LockMove::Fade, t("Fade", "Растворение")),
            (LockMove::None, t("None", "Нет")),
        ],
        lock.movement,
        |movement, width| move_drawing(c, movement, lock::form_of(lock.form), width),
        |movement| {
            Settings::change(|config| config.lock.movement = movement);

            // to see what was chosen
            if movement != LockMove::None && !motion::still() {
                Locking::try_out();
            }
        },
    );

    let shown = vec![
        pen.toggle("lock player", icons::MUSIC_NOTE, t("Player", "Плеер"), lock.player, |config, on| config.lock.player = on),
        pen.toggle("lock notifications", icons::NOTIFICATIONS, t("New notifications", "Новые уведомления"), lock.notifications, |config, on| {
            config.lock.notifications = on;
        }),
        pen.toggle("lock battery", icons::BATTERY_FULL, t("Battery", "Батарея"), lock.battery, |config, on| config.lock.battery = on),
        pen.toggle("lock power", icons::POWER_SETTINGS_NEW, t("Sleep and shutdown", "Сон и выключение"), lock.power, |config, on| {
            config.lock.power = on;
        }),
    ];

    let after = pen.options(
        "lock after",
        icons::TIMER,
        t("Lock by itself after", "Блокировать самому через"),
        &[
            (0, t("Never", "Никогда")),
            (1, t("1 min", "1 мин")),
            (3, t("3 min", "3 мин")),
            (5, t("5 min", "5 мин")),
            (10, t("10 min", "10 мин")),
            (15, t("15 min", "15 мин")),
            (30, t("30 min", "30 мин")),
        ],
        lock.after,
        |minutes| Settings::change(|config| config.lock.after = minutes),
    );

    vec![
        section("", vec![preview(pen), places]),
        section(t("Background", "Фон"), background(pen, &config)),
        section(t("Clock", "Часы"), clock),
        section(t("Shown", "Показывать"), shown),
        section(t("Password", "Пароль"), vec![forms, signs]),
        section(t("Locking", "Блокировка"), vec![after, moves]),
        section(t("Logging in", "Вход в систему"), entering(pen, lock)),
    ]
}

fn entering(pen: Pen, lock: &LockScreen) -> Vec<Part> {
    let entrance = Entrance::read();

    let name = t("This screen when the computer starts", "Этот экран при включении компьютера");

    if let State::Missing(package) = entrance.state {
        return vec![pen.fact(icons::LOCK_OPEN_RIGHT, name, &format!("{} {package}", t("It takes", "Нужен пакет")))];
    }

    let on = matches!(entrance.state, State::On | State::Old);

    let detail = match () {
        () if entrance.busy => t("Waiting for the password", "Жду пароль"),
        () if !entrance.told.is_empty() => entrance.told.as_str(),
        () if on => t("With your wallpaper, clock and picture", "С вашими обоями, часами и аватаркой"),
        () => t("Asks for the password once, from the next start on", "Один раз спросит пароль, заработает со следующего включения"),
    };

    let mut rows = vec![pen.switched("entrance", icons::LOCK_OPEN_RIGHT, name, detail, on, greet::set)];

    if entrance.state == State::Old {
        rows.push(pen.button(
            "entrance renew",
            icons::UPDATE,
            t("It is from another version", "Он от другой версии"),
            t("Renew", "Обновить"),
            Look::Tonal,
            || greet::set(true),
        ));
    }

    if on && entrance.sessions.len() > 1 {
        let chosen = greet::own_session(&lock.session);

        let chips = entrance
            .sessions
            .iter()
            .map(|(id, name)| {
                let wanted = id.clone();

                ui::choice(pen.c, &format!("entrance session {id}"), name, *id == chosen, move || {
                    let wanted = wanted.clone();

                    Settings::change(move |config| config.lock.session = wanted);
                })
            })
            .collect();

        rows.push(pen.chips(icons::MONITOR, t("Starts after that", "Что запускать после входа"), chips));
    }

    rows
}

/// The clock of the lock screen, which has the same looks as the one on the desktop.
struct LockDial;

impl Dial for LockDial {
    const ID: &'static str = "lock";
    const FIELD: &'static str = LOCK_GRADIENT;

    fn face(config: &mut Config) -> &mut ClockFace {
        &mut config.lock.clock
    }

    fn look(look: ClockLook) {
        Settings::change(|config| config.lock.clock.look = look);
    }
}

/// The lock screen itself in small. A click shows it as large as it is.
fn preview(pen: Pen) -> Part {
    let screen = crate::shell::monitors().into_iter().find(|(name, _)| *name == focused_output()).or_else(|| crate::shell::monitors().into_iter().next());

    let (name, size) = screen.unwrap_or_else(|| (String::new(), (1920.0, 1080.0)));

    let sample = lock::sample(pen.c, &name, size, pen.width);

    let height = ui::height_of(&sample);

    let button = ui::button(pen.c, "lock try", Some(icons::PLAY_ARROW), t("Try", "Посмотреть"), Look::Filled, Locking::try_out);

    let button = Rectangle::new().width(pen.width).height(height).padding(14.0).align_child(End, End).child(button);

    Part {
        words: String::from(t("Preview", "Предпросмотр")),
        body: ui::fill_width(height).clip().child(Stack::new(children![sample, button])),
    }
}

fn background(pen: Pen, config: &Config) -> Vec<Part> {
    let c = pen.c;
    let lock = &config.lock;

    let mut rows = vec![drawn(
        pen,
        t("Lock background", "Фон блокировки"),
        5,
        &[
            (LockBack::Wallpaper, t("Wallpaper", "Обои")),
            (LockBack::Picture, t("Picture", "Картинка")),
            (LockBack::Waves, t("Waves", "Волны")),
            (LockBack::Shapes, t("Shapes", "Фигуры")),
            (LockBack::Contours, t("Contours", "Рельеф")),
        ],
        lock.back,
        |back, width| match back {
            LockBack::Wallpaper => scene_drawing(c, config.wallpaper.scene, &config.wallpaper.path, width),
            LockBack::Picture if lock.picture.trim().is_empty() => {
                vec![Box::new(ui::boxed(width, DRAWING, line_icon(icons::IMAGE, 28.0, c.on_surface_variant))) as Box<dyn Widget>]
            }
            LockBack::Picture => scene_drawing(c, Scene::Picture, &lock.picture, width),
            LockBack::Waves => scene_drawing(c, Scene::Waves, "", width),
            LockBack::Shapes => scene_drawing(c, Scene::Shapes, "", width),
            LockBack::Contours => scene_drawing(c, Scene::Contours, "", width),
        },
        |back| Settings::change(|config| config.lock.back = back),
    )];

    if lock.back == LockBack::Picture {
        rows.extend(pictures(pen, config));

        rows.push(pen.line(
            icons::FOLDER_OPEN,
            t("File", "Файл"),
            pen.input(LOCK_PICTURE, "~/Pictures/lock.jpg", pen.beside(), |path| Settings::change(|config| config.lock.picture = path)),
        ));
    }

    let is_picture = match lock.back {
        LockBack::Wallpaper => config.wallpaper.scene == Scene::Picture,
        LockBack::Picture => true,
        _ => false,
    };

    if is_picture {
        rows.push(pen.percent("lock blur", icons::BLUR_ON, t("Blur", "Размытие"), lock.blur.min(100), 0, |config, blur| config.lock.blur = blur));
    }

    rows.push(pen.percent("lock dim", icons::BRIGHTNESS_6, t("Darker by", "Темнее на"), lock.dim.min(90), 0, |config, dim| {
        config.lock.dim = dim.min(90);
    }));

    rows
}

/// Pictures from the folder of the wallpapers, the favourites first.
fn pictures(pen: Pen, config: &Config) -> Option<Part> {
    const APART: f32 = 8.0;
    const LINES: usize = 2;

    let c = pen.c;

    let across = if pen.width >= 620.0 { 6 } else { 4 };

    let wallpapers = Wallpapers::read();

    let mut list: Vec<String> = config.wallpaper.favourites.clone();

    list.extend(wallpapers.list.iter().map(|path| path.to_string_lossy().into_owned()).filter(|path| !config.wallpaper.favourites.contains(path)));

    // the chosen one is always among them, and none of them moves when another is chosen
    if let Some(at) = list.iter().position(|path| *path == config.lock.picture).filter(|at| *at >= across * LINES) {
        let chosen = list.remove(at);

        list.insert(0, chosen);
    }

    list.truncate(across * LINES);

    if list.is_empty() {
        return None;
    }

    let width = ((pen.width - PAD * 2.0 - (across - 1) as f32 * APART) / across as f32).floor();
    let height = (width * 0.6).round();

    let lines: Items = list
        .chunks(across)
        .map(|line| {
            let line = line.iter().map(|path| {
                let id = format!("lock picture {path}");

                let on = glide(format!("{id} chosen"), if *path == config.lock.picture { 1.0 } else { 0.0 }, QUICK);

                let picture = Rectangle::new()
                    .width(width)
                    .height(height)
                    .radius(squeezed(&id, 14.0, 8.0))
                    .border(3.0 * on, c.primary)
                    .fill(Image::cover(scenery::still(std::path::Path::new(path))).thumbnail(240, 144));

                let path = path.clone();

                Box::new(tap(picture, &id, move || {
                    TextInput::set_text(LOCK_PICTURE, &path);

                    Settings::change(|config| config.lock.picture = path.clone());
                })) as Box<dyn Widget>
            });

            Box::new(Row::new(line.collect()).gap(APART)) as Box<dyn Widget>
        })
        .collect();

    let count = lines.len() as f32;

    Some(Part {
        words: String::from(t("Picture", "Картинка")),
        body: pen.cell(count * (height + APART) - APART + PAD * 2.0).child(Column::new(lines).gap(APART)),
    })
}

/// Where the clock, the date and the field are.
fn place_drawing(c: &Scheme, place: LockPlace, width: f32) -> Items {
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Color| {
        Box::new(Rectangle::new().width(w).height(h).radius(Full).fill(color).translate(x, y)) as Box<dyn Widget>
    };

    let middle = |w: f32| (width - w) / 2.0;

    let (ink, soft, field) = (c.on_surface, c.on_surface_variant, c.primary);

    match place {
        LockPlace::Middle => vec![bar(middle(44.0), 13.0, 44.0, 13.0, ink), bar(middle(28.0), 30.0, 28.0, 4.0, soft), bar(middle(20.0), 44.0, 20.0, 8.0, field)],
        LockPlace::Edges => vec![bar(middle(44.0), 7.0, 44.0, 13.0, ink), bar(middle(28.0), 24.0, 28.0, 4.0, soft), bar(middle(20.0), 50.0, 20.0, 8.0, field)],
        LockPlace::Corner => vec![bar(9.0, 22.0, 44.0, 13.0, ink), bar(9.0, 39.0, 28.0, 4.0, soft), bar(9.0, 49.0, 20.0, 8.0, field)],
    }
}

/// The lock screen halfway to the desktop.
fn move_drawing(c: &Scheme, movement: LockMove, form: Form, width: f32) -> Items {
    let (desktop, cover) = (c.surface_container_low, c.primary_container);

    let whole = |color: Color| Rectangle::new().width(width).height(DRAWING).fill(color);

    let mut parts: Items = vec![Box::new(whole(desktop))];

    let middle = (width / 2.0, DRAWING / 2.0);

    match movement {
        LockMove::Bloom => {
            parts.push(Box::new(whole(cover)));

            parts.push(Box::new(amane::Canvas::new().width(width).height(DRAWING).shapes(amane::shapes![
                form_at(form, middle, 58.0, 24.0).fill(c.tertiary),
                form_at(form, middle, 46.0, 0.0).fill(c.primary),
                form_at(form, middle, 32.0, 12.0).fill(desktop),
            ])));
        }
        LockMove::Curtain => {
            parts.push(Box::new(whole(cover).radius(12.0).translate(0.0, -DRAWING * 0.42)));
            parts.push(Box::new(Rectangle::new().width(18.0).height(5.0).radius(Full).fill(c.primary).translate(middle.0 - 9.0, DRAWING * 0.38)));
        }
        LockMove::Doors => {
            let door = |x: f32| Box::new(Rectangle::new().width(width / 2.0).height(DRAWING).radius(12.0).fill(cover).translate(x, 0.0)) as Box<dyn Widget>;

            parts.extend([door(-width * 0.2), door(width * 0.7)]);
        }
        LockMove::Fade => {
            for (inset, part) in [(0.0, 0.3), (7.0, 0.35), (14.0, 0.5)] {
                let layer = Rectangle::new().width(width - inset * 2.0).height(DRAWING - inset * 2.0).radius(10.0).fill(alpha(cover, part));

                parts.push(Box::new(layer.translate(inset, inset)));
            }
        }
        LockMove::None => {
            parts.push(Box::new(Rectangle::new().width(width / 2.0).height(DRAWING).fill(cover)));
        }
    }

    parts
}
