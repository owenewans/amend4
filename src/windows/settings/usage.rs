use amane::{Apps, Arc, Canvas, Cap, Shape};
use chrono::{Days, Local};

use super::*;
use crate::i18n::{month, russian, weekday};
use crate::services::clock::capital;
use crate::services::held::held;
use crate::services::usage::{self, Day, Measure, REST, Spent, Usage};
use crate::services::window_name;
use crate::theme::own_color;
use crate::ui::motion::STEADY;
use crate::ui::shapes::Form;
use crate::ui::{at, meter};

const WEEK: u64 = 7;
const FEW: usize = 8;

const RING: f32 = 176.0;
const STROKE: f32 = 14.0;
const NAMED: usize = 5;

const HUES: [usize; NAMED] = [5, 3, 0, 1, 6];

pub struct Seen {
    measure: Measure,
    weeks: u64,
    day: Option<NaiveDate>,
    program: Option<String>,
    all: bool,
}

shared!(Seen);

impl Service for Seen {
    fn new() -> Self {
        Self { measure: Measure::Time, weeks: 0, day: None, program: None, all: false }
    }

    fn listen() {}
}

impl Seen {
    fn is_chosen(&self, program: &str) -> bool {
        self.program.as_deref() == Some(program)
    }
}

fn name_of(program: &str) -> String {
    if program == REST { String::from(t("Everything else", "Остальное")) } else { window_name(&held::<Apps>(), program, "") }
}

fn picture(c: &Scheme, program: &str, size: f32) -> Rectangle {
    if program == REST {
        ui::badge(icons::DATA_USAGE, Form::Circle, size, c.surface_container_highest, c.on_surface_variant)
    } else {
        ui::app(c, program, size)
    }
}

fn day_name(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => String::from(t("Today", "Сегодня")),
        1 => String::from(t("Yesterday", "Вчера")),
        _ => day_month(day.day(), day.month()),
    }
}

fn span(first: NaiveDate, last: NaiveDate) -> String {
    let short = |day: NaiveDate| {
        let name: String = month(day.month()).chars().take(3).collect();

        format!("{} {}", day.day(), if russian() { name.to_lowercase() } else { name })
    };

    if first.month() == last.month() { format!("{} – {}", first.day(), short(last)) } else { format!("{} – {}", short(first), short(last)) }
}

fn shares(values: &[f32]) -> (Vec<f32>, f32) {
    let whole: f32 = values.iter().sum();

    if whole <= 0.0 {
        return (Vec::new(), 0.0);
    }

    let named: Vec<f32> = values.iter().take(NAMED).map(|value| value / whole).take_while(|share| *share >= 0.03).collect();
    let rest = 1.0 - named.iter().sum::<f32>();

    (named, if rest > 0.005 { rest } else { 0.0 })
}

fn values_of(list: &[(String, Spent)], measure: Measure) -> Vec<f32> {
    list.iter().map(|(_, spent)| measure.of(spent)).collect()
}

fn hue(c: &Scheme, index: usize) -> Color {
    HUES.get(index).map_or(c.outline, |which| own_color(c, *which))
}

fn ring(c: &Scheme, list: &[(String, Spent)], seen: &Seen, (value, caption): (&str, &str)) -> Rectangle {
    let (named, rest) = shares(&values_of(list, seen.measure));

    let count = named.len();
    let shares: Vec<f32> = named.into_iter().chain((rest > 0.0).then_some(rest)).collect();

    let radius = (RING - STROKE) / 2.0;
    let gap = ((STROKE + 4.0) / radius).to_degrees();

    let arc = |start: f32, sweep: f32, color: Color| {
        Box::new(Arc::new().center(RING / 2.0, RING / 2.0).radius(radius).start(start).sweep(sweep).cap(Cap::Round).stroke(STROKE, color)) as Box<dyn Shape>
    };

    let mut drawing = Vec::new();

    if shares.len() < 2 {
        let color = if shares.is_empty() { c.surface_container_highest } else { hue(c, 0) };

        drawing.push(arc(0.0, 360.0, color));
    } else {
        let room = 360.0 - gap * shares.len() as f32;
        let mut start = gap / 2.0;

        for (index, share) in shares.iter().enumerate() {
            let has_chosen = if index < count { seen.is_chosen(&list[index].0) } else { list[count..].iter().any(|(id, _)| seen.is_chosen(id)) };
            let is_quiet = seen.program.is_some() && !has_chosen;

            let color = if index < count { hue(c, index) } else { c.outline };
            let color = if is_quiet { mix(c.surface_container_highest, color, 0.25) } else { color };

            let sweep = (glide(format!("usage ring {index}"), *share, STEADY) * room).max(0.5);

            drawing.push(arc(start, sweep, motion::color(&format!("usage ring color {index}"), color)));

            start += sweep + gap;
        }
    }

    let inside = RING - STROKE * 2.0 - 16.0;
    let large = if width_of(&strong(value, 26.0, c.on_surface)) <= inside { 26.0 } else { 20.0 };

    let words = Column::new(children![
        Rectangle::new().width(inside).height(34.0).align_child(Center, Center).child(strong(value, large, c.on_surface)),
        Rectangle::new().width(inside).height(20.0).align_child(Center, Center).child(text(caption, SMALL, c.on_surface_variant)),
    ]);

    Rectangle::new().width(RING).height(RING).child(Stack::new(children![
        Canvas::new().width(RING).height(RING).shapes(drawing),
        ui::boxed(RING, RING, words),
    ]))
}

fn bars(c: &Scheme, width: f32, days: &[(NaiveDate, f32)], chosen: NaiveDate, (measure, capacity): (Measure, f32)) -> Rectangle {
    const TALL: f32 = 124.0;
    const TOP: f32 = 8.0;
    const NAME: f32 = 30.0;

    let most = measure.top(days.iter().map(|(_, value)| *value).fold(0.0, f32::max), capacity);

    let labels = [most, most / 2.0].map(|value| text(measure.text(value, capacity).replace(",0 ", " ").replace(".0 ", " "), 12.0, c.on_surface_variant));
    let side = labels.iter().map(|label| width_of(label)).fold(0.0, f32::max) + 10.0;

    let room = width - side;
    let slot = room / days.len().max(1) as f32;
    let wide = (slot * 0.62).min(40.0);

    let mut parts: Items = Vec::new();

    for (index, label) in labels.into_iter().enumerate() {
        let y = TOP + TALL * index as f32 / 2.0;

        parts.push(Box::new(at(0.0, y, Rectangle::new().width(room).height(1.0).fill(c.outline_variant))));
        parts.push(Box::new(at(room, y - 9.0, Rectangle::new().width(side).height(18.0).align_child(End, Center).child(label))));
    }

    parts.push(Box::new(at(0.0, TOP + TALL, Rectangle::new().width(room).height(1.0).fill(c.outline_variant))));

    for (index, (day, value)) in days.iter().enumerate() {
        let id = format!("usage day {index}");
        let is_chosen = *day == chosen;

        let part = glide(format!("{id} chosen"), if is_chosen { 1.0 } else { 0.0 }, QUICK);
        let level = glide(format!("{id} level"), (value / most).clamp(0.0, 1.0), STEADY);

        let tall = if *value > 0.0 { (TALL * level).max(4.0) } else { 0.0 };

        let fill = lit(&id, mix(mix(c.surface_container_highest, c.primary, 0.45), c.primary, part), c.on_surface);
        let round = (tall / 2.0).min(10.0);

        let name = strong(capital(weekday(day.weekday().num_days_from_monday())), 13.0, mix(c.on_surface_variant, c.on_primary, part));
        let pill = Rectangle::new().width((width_of(&name) + 16.0).min(slot)).height(22.0).radius(Full).fill(alpha(c.primary, part)).align_child(Center, Center).child(name);

        let column = Rectangle::new().width(slot).height(TOP + TALL + NAME).child(Stack::new(children![
            at((slot - wide) / 2.0, TOP + TALL - tall, ui::Corners(round, round, 0.0, 0.0).on(Rectangle::new().width(wide).height(tall).fill(fill))),
            at(0.0, TOP + TALL + 6.0, ui::boxed(slot, 22.0, pill)),
        ]));

        let day = *day;

        parts.push(Box::new(at(slot * index as f32, 0.0, tap(column, &id, move || Seen::write().day = Some(day)))));
    }

    Rectangle::new().width(width).height(TOP + TALL + NAME).child(Stack::new(parts))
}

fn turning(pen: Pen, seen: &Seen, days: &[(NaiveDate, Day)], battery: bool) -> Part {
    let c = pen.c;

    let mut kinds = vec![(Measure::Time, String::from(t("Time", "Время"))), (Measure::Traffic, String::from(t("Internet", "Интернет")))];

    if battery {
        kinds.push((Measure::Energy, String::from(t("Battery", "Батарея"))));
    }

    let kinds = segmented(c, "usage kind", &kinds, seen.measure, |measure| {
        let mut seen = Seen::write();

        seen.measure = measure;
        seen.all = false;
    });

    let turn = |id: &str, symbol: &str, weeks: Option<u64>| {
        let ink = if weeks.is_some() { c.on_surface } else { alpha(c.on_surface, 0.3) };
        let face = Rectangle::new().width(36.0).height(36.0).radius(Full).align_child(Center, Center).child(icon(symbol, 22.0, ink));

        match weeks {
            Some(weeks) => tap(face.fill(lit(id, alpha(c.on_surface, 0.0), c.on_surface)), id, move || {
                let mut seen = Seen::write();

                (seen.weeks, seen.day) = (weeks, None);
            }),
            None => face,
        }
    };

    let has_earlier = Usage::read().days.keys().next().is_some_and(|first| *first < days[0].0);

    let name = text(span(days[0].0, days[days.len() - 1].0), BODY, c.on_surface);
    let wide = width_of(&name) + 12.0;

    let weeks = Row::new(children![
        turn("usage earlier", icons::CHEVRON_LEFT, has_earlier.then_some(seen.weeks + 1)),
        ui::boxed(wide, 36.0, name),
        turn("usage later", icons::CHEVRON_RIGHT, seen.weeks.checked_sub(1)),
    ]);

    let weeks = Rectangle::new().width(wide + 72.0).height(36.0).child(weeks);

    let inside = pen.width - PAD * 2.0;

    let body = if width_of(&kinds) + width_of(&weeks) + 12.0 <= inside {
        pen.cell(ROW + 4.0).child(ui::spread(kinds, weeks))
    } else {
        pen.cell(100.0).child(Column::new(children![kinds, weeks]).gap(6.0))
    };

    Part { words: String::new(), body }
}

fn drawing(pen: Pen, seen: &Seen, days: &[(NaiveDate, Day)], (chosen, today): (NaiveDate, NaiveDate), list: &[(String, Spent)], capacity: f32) -> Part {
    let c = pen.c;
    let measure = seen.measure;

    let of = |day: &Day| match &seen.program {
        Some(program) => day.programs.get(program).copied().unwrap_or_default(),
        None => day.whole(),
    };

    let values: Vec<(NaiveDate, f32)> = days.iter().map(|(date, day)| (*date, measure.of(&of(day)))).collect();
    let spent = days.iter().find(|(date, _)| *date == chosen).map(|(_, day)| of(day)).unwrap_or_default();

    let used = values.iter().filter(|(_, value)| *value > 0.0).count().max(1) as f32;
    let average = values.iter().map(|(_, value)| value).sum::<f32>() / used;

    let words = match measure {
        Measure::Traffic if spent.traffic() > 0 => format!("↓ {}  ↑ {}", usage::traffic_text(spent.received), usage::traffic_text(spent.sent)),
        _ if average > 0.0 => format!("{} {} {}", t("On average", "В среднем"), measure.text(average, capacity), t("a day", "в день")),
        _ => String::new(),
    };

    let value = measure.text(measure.of(&spent), capacity);
    let ring = ring(c, list, seen, (&value, &day_name(chosen, today)));

    let inside = pen.width - PAD * 2.0;
    let is_wide = inside >= RING + 300.0;

    let room = if is_wide { inside - RING - 28.0 } else { inside };

    let graph = Column::new(children![
        Rectangle::new().width(room).height(24.0).align_child(Start, Start).child(text(words, SMALL, c.on_surface_variant)),
        bars(c, room, &values, chosen, (measure, capacity)),
    ]);

    let body = if is_wide {
        pen.cell(224.0).child(Row::new(children![ring, ui::space(28.0, 1.0), graph]).align(Center))
    } else {
        pen.cell(RING + 230.0).child(Column::new(children![ui::boxed(inside, RING, ring), ui::space(1.0, 16.0), graph]))
    };

    Part { words: String::new(), body }
}

fn program(pen: Pen, seen: &Seen, (color, id, spent): (Color, &str, &Spent), most: f32, capacity: f32) -> Part {
    const NUMBER: f32 = 132.0;
    const PICTURE: f32 = 32.0;

    let c = pen.c;
    let row = format!("usage program {id}");

    let is_chosen = seen.is_chosen(id);
    let part = glide(format!("{row} chosen"), if is_chosen { 1.0 } else { 0.0 }, QUICK);

    let room = pen.width - PAD * 2.0 - PICTURE - 14.0 - NUMBER;
    let value = seen.measure.of(spent);

    let words = Column::new(children![
        Rectangle::new().width(room).height(22.0).align_child(Start, Center).child(strong(name_of(id), BODY, mix(c.on_surface, c.on_secondary_container, part)).elide()),
        meter(value / most, room, 6.0, color, c.surface_container_highest),
    ])
    .gap(5.0);

    let detail = if seen.measure == Measure::Traffic {
        format!("↓ {}  ↑ {}", usage::traffic_text(spent.received), usage::traffic_text(spent.sent))
    } else {
        String::new()
    };

    let mut lines: Items = vec![Box::new(
        Rectangle::new().width(NUMBER).height(20.0).align_child(End, Center).child(strong(seen.measure.text(value, capacity), 15.0, mix(c.on_surface, c.on_secondary_container, part))),
    )];

    if !detail.is_empty() {
        lines.push(Box::new(Rectangle::new().width(NUMBER).height(16.0).align_child(End, Center).child(text(detail, 11.0, c.on_surface_variant))));
    }

    let line = Row::new(children![picture(c, id, PICTURE), ui::space(14.0, 1.0), words, Column::new(lines)]).align(Center);

    let base = mix(surface::inner(c.surface_container), c.secondary_container, part);
    let body = pen.cell(ROW + 2.0).fill(lit(&row, base, c.on_surface)).child(line);

    let id = String::from(id);

    let body = tap(body, &row, move || {
        let mut seen = Seen::write();

        if seen.is_chosen(&id) {
            seen.program = None;
        } else {
            seen.program = Some(id.clone());

            ui::scroll::reveal("settings page Usage", 0.0, 0.0);
        }
    });

    Part { words: String::new(), body }
}

pub fn page(pen: Pen) -> Vec<Section> {
    let seen = Seen::read();
    let usage = Usage::read();

    let today = Local::now().date_naive();
    let last = today.checked_sub_days(Days::new(seen.weeks * WEEK)).unwrap_or(today);

    let days = usage.until(last, WEEK);
    let chosen = seen.day.filter(|day| days.iter().any(|(date, _)| date == day)).unwrap_or(last);

    let measure = seen.measure;
    let capacity = usage.capacity;

    let one: Vec<(NaiveDate, Day)> = days.iter().filter(|(date, _)| *date == chosen).cloned().collect();

    let mut list = usage::programs(&one);

    list.retain(|(_, spent)| measure.is_seen(spent));
    list.sort_by(|(one, first), (other, second)| measure.of(second).total_cmp(&measure.of(first)).then_with(|| one.cmp(other)));

    let mut top = vec![turning(pen, &seen, &days, usage.battery)];

    if let Some(program) = &seen.program {
        let back = ui::button(pen.c, "usage back", None, t("All apps", "Все программы"), Look::Tonal, || Seen::write().program = None);
        let inside = pen.width - PAD * 2.0;
        let words = pen.beside_sign(picture(pen.c, program, 28.0), &name_of(program), "", inside - width_of(&back));

        top.push(Part { words: String::new(), body: pen.cell(ROW).child(Row::new(children![words, back]).align(Center)) });
    }

    top.push(drawing(pen, &seen, &days, (chosen, today), &list, capacity));

    let most = list.first().map_or(1.0, |(_, spent)| measure.of(spent)).max(f32::MIN_POSITIVE);
    let count = list.len();
    let few = if seen.all || count <= FEW + 1 { count } else { FEW };

    let named = shares(&values_of(&list, measure)).0.len();
    let color = |index: usize| if index < named { hue(pen.c, index) } else { pen.c.outline };

    let mut rows: Vec<Part> =
        list.iter().take(few).enumerate().map(|(index, (id, spent))| program(pen, &seen, (color(index), id, spent), most, capacity)).collect();

    if few < count {
        let more = ui::button(pen.c, "usage all", None, format!("{} {}", t("Show all", "Показать все"), count), Look::Plain, || Seen::write().all = true);

        rows.push(Part { words: String::new(), body: pen.cell(ROW - 4.0).align_child(Center, Center).child(more) });
    }

    if rows.is_empty() {
        let is_on = Settings::read().config.count_usage;

        let (title, detail) = match () {
            () if !is_on => (t("Counting is off", "Счётчик выключен"), t("Turn it on below", "Включите его ниже")),
            () if chosen == today => (t("Nothing yet", "Пока пусто"), t("Counted from now on", "Считается с этого момента")),
            () => (t("Nothing on this day", "В этот день ничего"), ""),
        };

        let inside = pen.width - PAD * 2.0;

        rows.push(Part { words: String::new(), body: pen.cell(170.0).child(ui::boxed(inside, 170.0, ui::empty(pen.c, icons::SCHEDULE, title, detail))) });
    }

    let counting = vec![
        pen.switched(
            "count usage",
            icons::SCHEDULE,
            t("Count time, internet and battery of programs", "Считать время, интернет и батарею программ"),
            t("Stays on this computer", "Остаётся на этом компьютере"),
            Settings::read().config.count_usage,
            |on| Settings::change(|config| config.count_usage = on),
        ),
        pen.button("forget usage", icons::DELETE_SWEEP, t("What was counted", "Что насчитано"), t("Clear", "Очистить"), Look::Tonal, usage::forget),
    ];

    vec![section("", top), section(t("Apps", "Программы"), rows), section(t("Counting", "Счётчик"), counting)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_is_always_whole() {
        for values in [vec![5.0, 3.0, 1.0], vec![9.0, 0.01], vec![1.0; 12], vec![4.0]] {
            let (named, rest) = shares(&values);

            assert!((named.iter().sum::<f32>() + rest - 1.0).abs() < 0.01, "{values:?}");
            assert!(named.len() <= NAMED);
        }

        assert_eq!((shares(&[]), shares(&[0.0])), ((Vec::new(), 0.0), (Vec::new(), 0.0)));
    }

    #[test]
    fn a_week_has_a_short_name() {
        let day = |month, day| NaiveDate::from_ymd_opt(2026, month, day).unwrap();

        assert!(span(day(12, 24), day(12, 30)).starts_with("24 – 30 "));
        assert!(span(day(11, 28), day(12, 4)).starts_with("28 ") && span(day(11, 28), day(12, 4)).contains(" – 4 "));
    }
}
