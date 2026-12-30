use amane::{Center, Column, Horizontal, Layer, LayerWindow, Margin, Monitor, Rectangle, Row, Vertical, Zone, children};

use super::toasts::is_here;
use super::{bar, dock};
use crate::i18n::t;
use crate::services::counting::{self, Counting};
use crate::theme::Theme;
use crate::ui::shapes::Form;
use crate::ui::{self, BODY, Look, SMALL, height_of, icons, motion, strong, surface, text, width_of};

const NAME: &str = "amend4-bubble";

const WIDTH: f32 = 400.0;
const PADDING: f32 = 20.0;
const INSIDE: f32 = WIDTH - PADDING * 2.0;
const RADIUS: f32 = 28.0;
const BADGE: f32 = 48.0;
const GAP: f32 = 14.0;
const AWAY: f32 = 16.0;

pub fn view(monitor: &Monitor) -> LayerWindow {
    let progress = Counting::read().progress();

    if progress <= 0.0 || !is_here(monitor) {
        return super::away(NAME, Layer::Overlay);
    }

    let c = Theme::colors();

    let beside = INSIDE - BADGE - GAP;

    let title = strong(t("Count this computer?", "Посчитать этот компьютер?"), BODY + 2.0, c.on_surface).wrap().max_lines(2);

    let about = t(
        "This shows how many people use amend4. The shell downloads one tiny file from GitHub, once, and the number of downloads grows by one. Nothing about you or the computer is sent, GitHub sees the same as with any download.",
        "Так видно, сколько людей пользуется amend4. Shell один раз скачает с GitHub крошечный файл, и число загрузок вырастет на единицу. О\u{a0}вас и\u{a0}компьютере ничего не отправляется, GitHub видит то же, что при любой загрузке.",
    );

    let about = text(about, SMALL, c.on_surface_variant).wrap().max_lines(9);

    let later = text(t("Settings, General: to change it later", "Изменить можно в настройках, «Общие»"), SMALL, c.outline).wrap().max_lines(2);

    let tall = [title.height_in(beside), about.height_in(beside), later.height_in(beside)];

    let words = Column::new(children![
        Rectangle::new().width(beside).height(tall[0]).child(title),
        Rectangle::new().width(beside).height(tall[1]).child(about),
        Rectangle::new().width(beside).height(tall[2]).child(later),
    ])
    .gap(8.0);

    let badge = ui::badge(icons::GROUP, Form::Cookie(9), BADGE, c.secondary_container, c.on_secondary_container);

    let no = ui::button(&c, "count no", None, t("No, thanks", "Не надо"), Look::Tonal, || counting::answer(false));
    let yes = ui::button(&c, "count yes", None, t("Count", "Посчитать"), Look::Filled, || counting::answer(true));

    let room = INSIDE - width_of(&no) - width_of(&yes) - 16.0;

    let content = Column::new(children![
        Row::new(children![badge, words]).gap(GAP),
        Row::new(children![ui::space(room, height_of(&yes)), no, yes]).gap(8.0).align(Center),
    ])
    .gap(16.0);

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
