//! Interface text in English and Russian, side by side where it is used.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::Language;

static RUSSIAN: AtomicBool = AtomicBool::new(false);

pub fn choose(language: Language) {
    let russian = match language {
        Language::English => false,
        Language::Russian => true,
        Language::Auto => ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
            .is_some_and(|value| value.starts_with("ru")),
    };

    RUSSIAN.store(russian, Ordering::Relaxed);
}

pub fn russian() -> bool {
    RUSSIAN.load(Ordering::Relaxed)
}

pub fn t(english: &'static str, russian_text: &'static str) -> &'static str {
    if russian() { russian_text } else { english }
}

/// Picks the Russian plural form for a number: 1 файл, 2 файла, 5 файлов.
pub fn plural(count: u64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match (count % 10, count % 100) {
        (_, 11..=14) => many,
        (1, _) => one,
        (2..=4, _) => few,
        _ => many,
    }
}

const WEEKDAYS: [(&str, &str); 7] =
    [("Mon", "пн"), ("Tue", "вт"), ("Wed", "ср"), ("Thu", "чт"), ("Fri", "пт"), ("Sat", "сб"), ("Sun", "вс")];

const MONTHS: [(&str, &str, &str); 12] = [
    ("January", "Январь", "января"),
    ("February", "Февраль", "февраля"),
    ("March", "Март", "марта"),
    ("April", "Апрель", "апреля"),
    ("May", "Май", "мая"),
    ("June", "Июнь", "июня"),
    ("July", "Июль", "июля"),
    ("August", "Август", "августа"),
    ("September", "Сентябрь", "сентября"),
    ("October", "Октябрь", "октября"),
    ("November", "Ноябрь", "ноября"),
    ("December", "Декабрь", "декабря"),
];

const WHOLE_WEEKDAYS: [(&str, &str); 7] = [
    ("Monday", "Понедельник"),
    ("Tuesday", "Вторник"),
    ("Wednesday", "Среда"),
    ("Thursday", "Четверг"),
    ("Friday", "Пятница"),
    ("Saturday", "Суббота"),
    ("Sunday", "Воскресенье"),
];

/// A weekday in full, counted from Monday.
pub fn whole_weekday(from_monday: u32) -> &'static str {
    let (english, russian_text) = WHOLE_WEEKDAYS[from_monday as usize % 7];

    t(english, russian_text)
}

/// A short weekday, counted from Monday.
pub fn weekday(from_monday: u32) -> &'static str {
    let (english, russian_text) = WEEKDAYS[from_monday as usize % 7];

    t(english, russian_text)
}

/// A month on its own, as a calendar heading.
pub fn month(month: u32) -> &'static str {
    let (english, russian_text, _) = MONTHS[(month as usize + 11) % 12];

    t(english, russian_text)
}

/// A day and month, as in "17 November" or "17 ноября".
pub fn day_month(day: u32, month: u32) -> String {
    let (english, _, russian_text) = MONTHS[(month as usize + 11) % 12];

    format!("{day} {}", t(english, russian_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_plurals() {
        let days = |count| plural(count, "день", "дня", "дней");

        assert_eq!([days(1), days(3), days(5), days(11), days(21), days(112)], ["день", "дня", "дней", "дней", "день", "дней"]);
    }
}
