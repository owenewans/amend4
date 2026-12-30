use amane::{Center, Column, Horizontal, Layer, LayerWindow, Margin, Monitor, Rectangle, Row, Start, Vertical, Zone, children};

use super::toasts::is_here;
use super::{bar, dock};
use crate::i18n::t;
use crate::services::counting::{self, Counting};
use crate::services::memory::{Memory, Report};
use crate::services::updates::{self, Step, Updates};
use crate::services::welcome::{self, Reason, Welcome};
use crate::theme::{Scheme, Theme};
use crate::ui::shapes::Form;
use crate::ui::{self, BODY, Items, Look, SMALL, height_of, icon, icons, motion, strong, surface, text, width_of};
use crate::windows::{memory, settings};

const NAME: &str = "amend4-bubble";

const WIDTH: f32 = 420.0;
const PADDING: f32 = 20.0;
const INSIDE: f32 = WIDTH - PADDING * 2.0;
const RADIUS: f32 = 28.0;
const BADGE: f32 = 56.0;
const GAP: f32 = 14.0;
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

    let height = height_of(&content) + PADDING * 2.0;

    let around = bar::around();

    let (right, bottom) = (around.right + AWAY, around.bottom + dock::reserved() + AWAY);

    let screen = (monitor.width as f32, monitor.height as f32);

    let card = Rectangle::new()
        .width(WIDTH)
        .height(height)
        .radius(RADIUS)
        .fill(surface::paint(&c, c.surface_container_low))
        .border(1.0, ui::rim(&c))
        .padding(PADDING)
        .child(content);

    let spot = surface::Spot { x: screen.0 - WIDTH - right, y: screen.1 - height - bottom, screen };

    let card = surface::mounted(&c, card, spot, RADIUS, false)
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

fn greeted(c: &Scheme, reason: Reason) -> Column {
    let asks = Counting::read().answer.agreed.is_none();

    let mut items: Items = vec![Box::new(greeting(c, reason))];

    if asks {
        items.push(Box::new(question(c)));
    }

    items.push(Box::new(buttons(c, reason, asks)));

    Column::new(items).gap(16.0)
}

fn filled(c: &Scheme, report: &Report) -> Column {
    let beside = INSIDE - BADGE - GAP;

    let badge = ui::badge(icons::MEMORY_ALT, Form::Clover(4), BADGE, c.error_container, c.on_error_container);

    let words = lines(beside, vec![strong(report.title(), 18.0, c.on_surface), text(report.about(), BODY, c.on_surface_variant)], 4.0);

    let more = ui::button(c, "memory more", None, t("What happened", "Что случилось"), Look::Tonal, || {
        Memory::close();
        memory::open();
    });

    let close = ui::button(c, "memory close", None, t("Got it", "Понятно"), Look::Filled, Memory::close);

    let wide = width_of(&more) + width_of(&close) + 16.0;

    let buttons = Row::new(children![ui::space((INSIDE - wide).max(0.0), 1.0), more, close]).gap(8.0).align(Center);

    Column::new(children![Row::new(children![badge, words]).gap(GAP).align(Center), buttons]).gap(16.0)
}

fn greeting(c: &Scheme, reason: Reason) -> Row {
    let beside = INSIDE - BADGE - GAP;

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

    let badge = ui::badge(icons::CELEBRATION, Form::Cookie(9), BADGE, c.primary_container, c.on_primary_container);

    let words = lines(beside, vec![strong(title, 18.0, c.on_surface), text(about, BODY, c.on_surface_variant)], 4.0);

    Row::new(children![badge, words]).gap(GAP).align(Center)
}

fn question(c: &Scheme) -> Rectangle {
    const PAD: f32 = 16.0;
    const SIGN: f32 = 24.0;

    let beside = INSIDE - PAD * 2.0 - SIGN - GAP;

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
        .width(INSIDE)
        .height(tall)
        .radius(ui::corner())
        .fill(surface::inner(c.surface_container))
        .padding(PAD)
        .child(Row::new(children![icon(icons::GROUP, SIGN, c.primary), words]).gap(GAP).align(Start))
}

fn buttons(c: &Scheme, reason: Reason, asks: bool) -> Row {
    let mut right: Items = Vec::new();
    let mut wide = 0.0;

    let mut add = |button: Rectangle| {
        wide += width_of(&button) + 8.0;

        right.push(Box::new(button));
    };

    if asks {
        add(ui::button(c, "count no", None, t("No, thanks", "Не надо"), Look::Tonal, || reply(false)));
        add(ui::button(c, "count yes", None, t("Count", "Посчитать"), Look::Filled, || reply(true)));
    } else {
        add(ui::button(c, "welcome close", None, t("Got it", "Понятно"), Look::Filled, welcome::close));
    }

    let mut all: Items = Vec::new();

    if reason == Reason::Updated && !updates::packaged() {
        let news = ui::button(c, "welcome news", None, t("What's new", "Что нового"), Look::Plain, settings::open_news);

        wide += width_of(&news) + 8.0;

        all.push(Box::new(news));
    }

    all.push(Box::new(ui::space((INSIDE - wide).max(0.0), 1.0)));
    all.extend(right);

    Row::new(all).gap(8.0).align(Center)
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
