use amane::{Column, Horizontal, Layer, LayerWindow, Margin, Monitor, Rectangle, Row, Start, Vertical, Zone, children};

use super::toasts::is_here;
use super::{bar, dock};
use crate::i18n::t;
use crate::panels::inset;
use crate::services::counting::{self, Counting};
use crate::services::memory::{Memory, Report};
use crate::services::updates::{self, Step, Updates};
use crate::services::welcome::{self, Reason, Welcome};
use crate::theme::{Scheme, Theme};
use crate::ui::card::{self, Press, Tone};
use crate::ui::{self, BODY, Items, Look, SMALL, height_of, icons, motion, strong, surface, text};
use crate::windows::{memory, settings};

const NAME: &str = "amend4-bubble";

const WIDTH: f32 = 440.0;
const AWAY: f32 = 16.0;

pub fn view(monitor: &Monitor) -> LayerWindow {
    let c = Theme::colors();

    let welcome = Welcome::read();
    let memory = Memory::read();

    let greets = welcome.progress();
    let progress = if greets > 0.0 { greets } else { memory.progress() };

    if progress <= 0.0 || !is_here(monitor) {
        return super::away(NAME, Layer::Overlay);
    }

    let content = match &memory.report {
        Some(report) if greets <= 0.0 => filled(&c, report),
        _ => greeted(&c, welcome.reason),
    };

    let height = height_of(&content) + inset() * 2.0;

    let around = bar::around();

    let (right, bottom) = (around.right + AWAY, around.bottom + dock::reserved() + AWAY);

    let screen = (monitor.width as f32, monitor.height as f32);

    let card = ui::sheet(&c, WIDTH, height, inset()).child(content);

    let spot = surface::Spot { x: screen.0 - WIDTH - right, y: screen.1 - height - bottom, screen };

    let card = surface::mounted(&c, card, spot, ui::SHEET, false)
        .opacity(motion::effects(progress))
        .translate(0.0, (1.0 - motion::spatial(progress)) * 20.0);

    LayerWindow::new()
        .width(WIDTH)
        .height(height)
        .layer(Layer::Overlay)
        .space(Zone::Ignore)
        .namespace(NAME)
        .anchor_horizontal(Horizontal::Right)
        .anchor_vertical(Vertical::Bottom)
        .margin(Margin { top: 0, right: right as i32, bottom: bottom as i32, left: 0 })
        .child(card)
}

fn inside() -> f32 {
    WIDTH - inset() * 2.0
}

fn greeted(c: &Scheme, reason: Reason) -> Column {
    let asks = Counting::read().answer.agreed.is_none();

    let mut items: Items = vec![Box::new(greeting(c, reason))];

    if asks {
        items.push(Box::new(question(c)));
    }

    items.push(Box::new(buttons(c, reason, asks)));

    Column::new(items).gap(ui::APART)
}

fn filled(c: &Scheme, report: &Report) -> Column {
    let more = Press::new("memory more", t("What happened", "Что случилось"), Look::Plain, || {
        Memory::close();
        memory::open();
    });

    let close = Press::new("memory close", t("Got it", "Понятно"), Look::Filled, Memory::close);

    Column::new(children![
        card::hero(c, Tone::Error, icons::MEMORY_ALT, inside(), report.title(), &[&report.about()]),
        card::presses(c, inside(), vec![more, close]),
    ])
    .gap(ui::APART)
}

fn greeting(c: &Scheme, reason: Reason) -> Rectangle {
    let (title, about) = match (reason, updates::release()) {
        (Reason::New, _) => (
            t("Welcome to amend4", "Добро пожаловать в amend4"),
            String::from(t("The gear on the bar opens the settings: colors, widgets, app themes.", "Шестерёнка на панели открывает настройки: цвета, виджеты, темы программ.")),
        ),
        (Reason::Updated, "") => (t("amend4 is updated", "amend4 обновлён"), String::from(t("Good to see you again.", "Рады видеть вас снова."))),
        (Reason::Updated, release) => {
            let last = if Updates::read().step == Step::Latest { t(", the latest one", ", последняя") } else { "" };

            (
                t("amend4 is updated", "amend4 обновлён"),
                format!("{}\u{a0}{release}{last}.", t("Good to see you again. Now it is version", "Рады видеть вас снова. Теперь это\u{a0}версия")),
            )
        }
    };

    card::hero(c, Tone::Accent, icons::CELEBRATION, inside(), title, &[&about])
}

fn question(c: &Scheme) -> Rectangle {
    const PAD: f32 = 16.0;
    const SIGN: f32 = 36.0;
    const GAP: f32 = 14.0;

    let beside = inside() - PAD * 2.0 - SIGN - GAP;

    let about = t(
        "This shows how many people use amend4. The shell downloads one tiny file from GitHub, once, and the number of downloads grows by one. Nothing about you or the computer is sent, GitHub sees the same as with any download.",
        "Так видно, сколько людей пользуется amend4. Shell один раз скачает с\u{a0}GitHub крошечный файл, и\u{a0}число загрузок вырастет на единицу. О\u{a0}вас и\u{a0}компьютере ничего не отправляется, GitHub видит то же, что при любой загрузке.",
    );

    let later = t("It can be changed in the settings, General", "Изменить можно в\u{a0}настройках, «Общие»");

    let words = lines(
        beside,
        vec![
            strong(t("Count this computer?", "Посчитать этот компьютер?"), BODY, c.on_surface),
            text(about, SMALL, c.on_surface_variant),
            text(later, SMALL, c.outline),
        ],
        6.0,
    );

    let tall = height_of(&words) + PAD * 2.0;

    Rectangle::new()
        .width(inside())
        .height(tall)
        .radius(ui::corner())
        .fill(surface::inner(c.surface_container_high))
        .padding(PAD)
        .child(Row::new(children![card::plain_sign(c, icons::GROUP, SIGN), words]).gap(GAP).align(Start))
}

fn buttons(c: &Scheme, reason: Reason, asks: bool) -> Rectangle {
    let mut list = Vec::new();

    if reason == Reason::Updated && !updates::packaged() {
        list.push(Press::new("welcome news", t("What's new", "Что нового"), Look::Plain, settings::open_news));
    }

    if asks {
        list.push(Press::new("count no", t("No, thanks", "Не надо"), Look::Plain, || reply(false)));
        list.push(Press::new("count yes", t("Count", "Посчитать"), Look::Filled, || reply(true)));
    } else {
        list.push(Press::new("welcome close", t("Got it", "Понятно"), Look::Filled, welcome::close));
    }

    card::presses(c, inside(), list)
}

fn reply(agreed: bool) {
    counting::answer(agreed);
    welcome::close();
}

fn lines(width: f32, lines: Vec<amane::Text>, gap: f32) -> Column {
    let lines = lines.into_iter().map(|line| {
        let line = line.wrap().max_lines(9);
        let tall = line.height_in(width);

        Box::new(Rectangle::new().width(width).height(tall).child(line)) as Box<dyn amane::Widget>
    });

    Column::new(lines.collect()).gap(gap)
}
