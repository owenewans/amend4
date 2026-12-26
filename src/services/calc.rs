//! Sums and unit conversions typed into the launcher.

use std::f64::consts::{E, PI};

struct Parser<'a> {
    rest: &'a str,
    depth: u32,
}

/// Works out an expression like "2*(3+4)^2" or "15% * 80". A comma is a decimal point too.
pub fn evaluate(text: &str) -> Option<f64> {
    let text = text.trim().replace(',', ".").replace('×', "*").replace('÷', "/").to_lowercase();

    let mut parser = Parser { rest: &text, depth: 0 };

    let value = parser.sum()?;

    parser.skip_spaces();

    (parser.rest.is_empty() && value.is_finite()).then_some(value)
}

/// Whether there is something to work out, and not just a number or a word.
pub fn is_sum(text: &str) -> bool {
    text.contains(|letter: char| letter.is_ascii_digit())
        && text.trim_start_matches('-').contains(['+', '-', '*', '/', '^', '%', '(', '×', '÷'])
}

impl Parser<'_> {
    fn skip_spaces(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, sign: char) -> bool {
        self.skip_spaces();

        match self.rest.strip_prefix(sign) {
            Some(rest) => {
                self.rest = rest;

                true
            }
            None => false,
        }
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;

        loop {
            if self.take('+') {
                value += self.added(value)?;
            } else if self.take('-') {
                value -= self.added(value)?;
            } else {
                return Some(value);
            }
        }
    }

    /// What a "+" or "-" adds. "80 + 5%" means five percent of the 80, like on a pocket calculator.
    fn added(&mut self, to: f64) -> Option<f64> {
        let before = self.rest;

        let term = self.product()?;

        let written = before[..before.len() - self.rest.len()].trim();

        let share = written
            .strip_suffix('%')
            .is_some_and(|number| number.trim().chars().all(|sign| sign.is_ascii_digit() || sign == '.'));

        Some(if share { term * to } else { term })
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;

        loop {
            if self.take('*') {
                value *= self.signed()?;
            } else if self.take('/') {
                value /= self.signed()?;
            } else {
                return Some(value);
            }
        }
    }

    // the sign is weaker than a power, so -2^2 is -4
    fn signed(&mut self) -> Option<f64> {
        self.depth += 1;

        if self.depth > 100 {
            return None;
        }

        let value = if self.take('-') { -self.signed()? } else { self.power()? };

        self.depth -= 1;

        Some(value)
    }

    fn power(&mut self) -> Option<f64> {
        let mut value = self.single()?;

        while self.take('%') {
            value /= 100.0;
        }

        if self.take('^') {
            return Some(value.powf(self.signed()?));
        }

        Some(value)
    }

    fn single(&mut self) -> Option<f64> {
        if self.take('(') {
            let value = self.sum()?;

            return self.take(')').then_some(value);
        }

        let end = self.rest.find(|letter: char| !letter.is_ascii_digit() && letter != '.').unwrap_or(self.rest.len());

        if end > 0 {
            let (number, rest) = self.rest.split_at(end);

            self.rest = rest;

            return number.parse().ok();
        }

        let end = self.rest.find(|letter: char| !letter.is_ascii_alphabetic()).unwrap_or(self.rest.len());

        let (name, rest) = self.rest.split_at(end);

        self.rest = rest;

        match name {
            "pi" => return Some(PI),
            "e" => return Some(E),
            "" => return None,
            _ => {}
        }

        if !self.take('(') {
            return None;
        }

        let value = self.sum()?;

        if !self.take(')') {
            return None;
        }

        Some(match name {
            "sqrt" => value.sqrt(),
            "sin" => value.sin(),
            "cos" => value.cos(),
            "tan" => value.tan(),
            "ln" => value.ln(),
            "log" => value.log10(),
            "abs" => value.abs(),
            "round" => value.round(),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Length,
    Mass,
    Temperature,
    Volume,
    Speed,
    Area,
    Data,
    Time,
}

pub struct Unit {
    pub kind: Kind,
    /// How it is shown, in English and Russian.
    pub names: (&'static str, &'static str),
    /// Other ways to type it.
    also: &'static [&'static str],
    /// How many of the kind's base unit it is.
    factor: f64,
}

macro_rules! units {
    ($($kind:ident $english:literal $russian:literal [$($also:literal),*] $factor:expr;)*) => {
        &[$(Unit { kind: Kind::$kind, names: ($english, $russian), also: &[$($also),*], factor: $factor }),*]
    };
}

pub const UNITS: &[Unit] = units! {
    Length "mm" "мм" [] 0.001;
    Length "cm" "см" [] 0.01;
    Length "m" "м" ["meters", "метров"] 1.0;
    Length "km" "км" ["километров"] 1000.0;
    Length "in" "дюйм" ["inch", "inches", "дюймов", "дюйма"] 0.0254;
    Length "ft" "фут" ["feet", "foot", "футов", "фута"] 0.3048;
    Length "yd" "ярд" ["yards", "ярдов"] 0.9144;
    Length "mi" "миля" ["miles", "mile", "миль", "мили"] 1609.344;
    Mass "g" "г" ["грамм", "граммов"] 0.001;
    Mass "kg" "кг" [] 1.0;
    Mass "t" "т" ["тонн"] 1000.0;
    Mass "oz" "унция" ["унций", "унции"] 0.028_349_523_125;
    Mass "lb" "фунт" ["lbs", "pounds", "фунтов", "фунта"] 0.453_592_37;
    Temperature "°C" "°C" ["c", "с", "celsius"] 1.0;
    Temperature "°F" "°F" ["f", "fahrenheit"] 1.0;
    Temperature "K" "K" ["k", "kelvin"] 1.0;
    Volume "ml" "мл" [] 0.001;
    Volume "l" "л" ["liters", "литров"] 1.0;
    Volume "cup" "чашка" ["cups", "чашек"] 0.236_588_236_5;
    Volume "gal" "галлон" ["gallons", "галлонов"] 3.785_411_784;
    Speed "km/h" "км/ч" ["kmh"] 0.277_777_777_777_777_8;
    Speed "m/s" "м/с" [] 1.0;
    Speed "mph" "миль/ч" [] 0.447_04;
    Speed "kn" "узел" ["knots", "узлов"] 0.514_444_444_444_444_4;
    Area "m²" "м²" ["m2", "м2"] 1.0;
    Area "ha" "га" [] 10_000.0;
    Area "ac" "акр" ["acres", "акров"] 4046.856_422_4;
    Area "ft²" "фут²" ["ft2"] 0.092_903_04;
    Data "MB" "МБ" ["mb", "мб"] 1.0;
    Data "GB" "ГБ" ["gb", "гб"] 1000.0;
    Data "TB" "ТБ" ["tb", "тб"] 1_000_000.0;
    Data "MiB" "МиБ" ["mib"] 1.048_576;
    Data "GiB" "ГиБ" ["gib"] 1073.741_824;
    Time "s" "с" ["sec", "сек"] 1.0;
    Time "min" "мин" ["minutes", "минут"] 60.0;
    Time "h" "ч" ["hours", "часов"] 3600.0;
    Time "d" "дн" ["days", "дней"] 86_400.0;
};

impl Unit {
    pub fn name(&self) -> &'static str {
        crate::i18n::t(self.names.0, self.names.1)
    }

    fn answers_to(&self, text: &str) -> bool {
        self.names.0 == text || self.names.1 == text || self.also.contains(&text.to_lowercase().as_str())
    }
}

pub fn convert(value: f64, from: &Unit, to: &Unit) -> f64 {
    if from.kind != Kind::Temperature {
        return value * from.factor / to.factor;
    }

    let celsius = match from.names.0 {
        "°F" => (value - 32.0) / 1.8,
        "K" => value - 273.15,
        _ => value,
    };

    match to.names.0 {
        "°F" => celsius * 1.8 + 32.0,
        "K" => celsius + 273.15,
        _ => celsius,
    }
}

/// Reads "10 km in mi" or "10 км в милях"-like requests: a number, a unit, a word, a unit.
pub fn conversion(text: &str) -> Option<(f64, &'static Unit, f64, &'static Unit)> {
    let text = text.trim();

    let split = text.find(|letter: char| !letter.is_ascii_digit() && !['.', ',', '-', ' '].contains(&letter))?;

    let (number, rest) = text.split_at(split);

    let value: f64 = number.trim().replace(',', ".").parse().ok()?;

    let mut words = rest.split_whitespace();

    let (from, joint, to) = (words.next()?, words.next()?, words.next()?);

    if words.next().is_some() || !["in", "to", "в", "="].contains(&joint) {
        return None;
    }

    let from = UNITS.iter().find(|unit| unit.answers_to(from))?;
    let to = UNITS.iter().find(|unit| unit.kind == from.kind && unit.answers_to(to))?;

    Some((value, from, convert(value, from, to), to))
}

/// A number without a tail of zeros or rounding dust.
pub fn number_text(value: f64) -> String {
    if value != 0.0 && !(1e-6..1e15).contains(&value.abs()) {
        return format!("{value:e}");
    }

    let text = format!("{value:.8}");

    let text = text.trim_end_matches('0').trim_end_matches('.');

    String::from(if text == "-0" { "0" } else { text })
}

/// The same number as it is written in the language of the shell.
pub fn shown_number(value: f64) -> String {
    let text = number_text(value);

    if crate::i18n::russian() { text.replace('.', ",") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_follow_the_usual_order() {
        let answer = |text| evaluate(text).map(number_text);

        assert_eq!(answer("2+2*2").as_deref(), Some("6"));
        assert_eq!(answer("2 * (3 + 4)^2").as_deref(), Some("98"));
        assert_eq!(answer("-2^2").as_deref(), Some("-4"));
        assert_eq!(answer("2^3^2").as_deref(), Some("512"));
        assert_eq!(answer("15% * 80").as_deref(), Some("12"));
        assert_eq!(answer("12*7 + 5%").as_deref(), Some("88.2"));
        assert_eq!(answer("80 - 5% * 2").as_deref(), Some("79.9"));
        assert_eq!(answer("0,1 + 0,2").as_deref(), Some("0.3"));
        assert_eq!(answer("sqrt(16) / 0.5").as_deref(), Some("8"));
    }

    #[test]
    fn nonsense_has_no_answer() {
        for text in ["", "2+", "(2", "2)", "1/0", "firefox", "2 2", &"(".repeat(5000)] {
            assert_eq!(evaluate(text), None, "{text:.20}");
        }
    }

    #[test]
    fn units_convert_both_ways() {
        let answer = |text| conversion(text).map(|(_, _, value, unit)| (number_text(value), unit.names.0));

        assert_eq!(answer("10 km in mi"), Some((String::from("6.21371192"), "mi")));
        assert_eq!(answer("100 f в c").map(|(value, _)| value), Some(String::from("37.77777778")));
        assert_eq!(answer("5 футов в см"), Some((String::from("152.4"), "cm")));
        assert_eq!(answer("5 kg in km"), None);
    }
}
