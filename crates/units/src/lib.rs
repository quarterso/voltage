//! Numbers with units, for every Quarter app. "3.2 kN", "1/4 in" and "2.7 g/cm3" are read as a person writes them. A
//! number in a unit that does not fit is refused, so a force never ends up where a length belongs.

mod work;

pub mod typed;

pub use work::{Names, names_in, work, work_to};

/// What a quantity is made of: kilograms, metres, seconds, kelvins, amperes, each to a power.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind(pub [i8; 5]);

impl Kind {
    pub const NUMBER: Kind = Kind([0, 0, 0, 0, 0]);
    pub const LENGTH: Kind = Kind([0, 1, 0, 0, 0]);
    pub const AREA: Kind = Kind([0, 2, 0, 0, 0]);
    pub const VOLUME: Kind = Kind([0, 3, 0, 0, 0]);
    pub const INERTIA: Kind = Kind([0, 4, 0, 0, 0]);
    pub const MASS: Kind = Kind([1, 0, 0, 0, 0]);
    pub const TIME: Kind = Kind([0, 0, 1, 0, 0]);
    pub const SPEED: Kind = Kind([0, 1, -1, 0, 0]);
    pub const ACCELERATION: Kind = Kind([0, 1, -2, 0, 0]);
    pub const FORCE: Kind = Kind([1, 1, -2, 0, 0]);
    pub const PRESSURE: Kind = Kind([1, -1, -2, 0, 0]);
    pub const MOMENT: Kind = Kind([1, 2, -2, 0, 0]);
    pub const LINE_LOAD: Kind = Kind([1, 0, -2, 0, 0]);
    pub const DENSITY: Kind = Kind([1, -3, 0, 0, 0]);
    pub const POWER: Kind = Kind([1, 2, -3, 0, 0]);
    pub const RATE: Kind = Kind([0, 0, -1, 0, 0]);
    pub const HEAT: Kind = Kind([0, 0, 0, 1, 0]);
    pub const EXPANSION: Kind = Kind([0, 0, 0, -1, 0]);
    /// Thermal conductivity, W/(m·K).
    pub const CONDUCTIVITY: Kind = Kind([1, 1, -3, -1, 0]);
    /// Heat transfer coefficient and U-value, W/(m²·K).
    pub const TRANSFER: Kind = Kind([1, 0, -3, -1, 0]);
    /// Thermal resistance of a part, K/W: the rise of temperature for each watt that passes through it.
    pub const RESISTANCE: Kind = Kind([-1, -2, 3, 1, 0]);

    pub fn times(self, o: Kind, n: i8) -> Kind {
        let mut k = self.0;
        (0..5).for_each(|i| k[i] = k[i].saturating_add(o.0[i].saturating_mul(n)));
        Kind(k)
    }

    /// What it is, for a person who typed something else.
    pub fn word(self) -> &'static str {
        match self {
            Kind::NUMBER => "a plain number",
            Kind::LENGTH => "a length",
            Kind::AREA => "an area",
            Kind::VOLUME => "a volume",
            Kind::INERTIA => "a second moment of area",
            Kind::MASS => "a mass",
            Kind::TIME => "a time",
            Kind::SPEED => "a speed",
            Kind::ACCELERATION => "an acceleration",
            Kind::FORCE => "a force",
            Kind::PRESSURE => "a pressure or stress",
            Kind::MOMENT => "a torque or an energy",
            Kind::LINE_LOAD => "a stiffness, or a force along a length",
            Kind::DENSITY => "a density",
            Kind::POWER => "a power",
            Kind::RATE => "a frequency or a speed of turning",
            Kind::HEAT => "a temperature difference",
            Kind::EXPANSION => "an expansion with heat",
            Kind::CONDUCTIVITY => "a thermal conductivity",
            Kind::TRANSFER => "a heat transfer coefficient",
            Kind::RESISTANCE => "a thermal resistance in K/W",
            _ => "something else",
        }
    }
}

/// A unit by its name: how many of the basic ones it is.
fn unit(name: &str) -> Option<(f64, Kind)> {
    const IN: f64 = 0.0254;
    const LBF: f64 = 4.448_221_615_260_5;
    let whole: &[(&str, f64, Kind)] = &[
        ("mm", 1e-3, Kind::LENGTH),
        ("cm", 1e-2, Kind::LENGTH),
        ("in", IN, Kind::LENGTH),
        ("\"", IN, Kind::LENGTH),
        ("ft", 0.3048, Kind::LENGTH),
        ("mil", IN / 1000., Kind::LENGTH),
        ("thou", IN / 1000., Kind::LENGTH),
        ("lb", 0.453_592_37, Kind::MASS),
        ("lbm", 0.453_592_37, Kind::MASS),
        ("oz", 0.028_349_523_125, Kind::MASS),
        ("lbf", LBF, Kind::FORCE),
        ("ozf", LBF / 16., Kind::FORCE),
        ("kgf", 9.806_65, Kind::FORCE),
        ("psi", LBF / IN / IN, Kind::PRESSURE),
        ("ksi", 1000. * LBF / IN / IN, Kind::PRESSURE),
        ("bar", 1e5, Kind::PRESSURE),
        ("atm", 101_325., Kind::PRESSURE),
        ("min", 60., Kind::TIME),
        ("h", 3600., Kind::TIME),
        ("rpm", 1. / 60., Kind::RATE),
        ("hp", 745.699_871_582_27, Kind::POWER),
        ("kt", 1852. / 3600., Kind::SPEED),
        ("kn", 1e3, Kind::FORCE),
        ("mph", 0.447_04, Kind::SPEED),
        ("G", 9.806_65, Kind::ACCELERATION),
        ("g0", 9.806_65, Kind::ACCELERATION),
        ("%", 0.01, Kind::NUMBER),
        // Angles are told in degrees.
        ("°", 1., Kind::NUMBER),
        ("deg", 1., Kind::NUMBER),
        ("°C", 1., Kind::HEAT),
        ("C", 1., Kind::HEAT),
        ("°F", 5. / 9., Kind::HEAT),
        ("l", 1e-3, Kind::VOLUME),
        ("L", 1e-3, Kind::VOLUME),
        ("ml", 1e-6, Kind::VOLUME),
        ("t", 1000., Kind::MASS),
        ("Nm", 1., Kind::MOMENT),
        ("Nmm", 1e-3, Kind::MOMENT),
        ("kNm", 1e3, Kind::MOMENT),
    ];
    if let Some(u) = whole.iter().find(|u| u.0 == name) {
        return Some((u.1, u.2));
    }
    let base = |n: &str| Some(match n {
        "m" => (1., Kind::LENGTH),
        "g" => (1e-3, Kind::MASS),
        "s" => (1., Kind::TIME),
        "K" => (1., Kind::HEAT),
        "A" => (1., Kind([0, 0, 0, 0, 1])),
        "N" => (1., Kind::FORCE),
        "Pa" => (1., Kind::PRESSURE),
        "J" => (1., Kind::MOMENT),
        "W" => (1., Kind::POWER),
        "Hz" => (1., Kind::RATE),
        _ => return None,
    });
    if let Some(u) = base(name) {
        return Some(u);
    }
    let first = name.chars().next()?;
    let by = match first {
        'G' => 1e9,
        'M' => 1e6,
        'k' => 1e3,
        'd' => 0.1,
        'c' => 1e-2,
        'm' => 1e-3,
        'u' | 'µ' | 'μ' => 1e-6,
        'n' => 1e-9,
        _ => return None,
    };
    base(&name[first.len_utf8()..]).map(|(f, k)| (f * by, k))
}

/// A unit made of others: "g/cm3", "N·m", "m/s^2", "1/K".
pub fn units(s: &str) -> Option<(f64, Kind)> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().replace('²', "2").replace('³', "3").replace('⁴', "4").replace("**", "^").replace('⋅', "·");
    let (mut f, mut k, mut sign, mut rest) = (1., Kind::NUMBER, 1i8, s.as_str());
    if rest.is_empty() {
        return Some((1., k));
    }
    loop {
        let end = rest.find(['*', '·', '/']).unwrap_or(rest.len());
        let one = &rest[..end];
        // "g0" is a unit with a digit in its name, and not grams to the power of 0.
        let name = if unit(one).is_some() { one } else { one.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(['^', '-']) };
        let power: i8 = match &one[name.len()..] {
            "" => 1,
            p => p.trim_start_matches('^').parse().ok()?,
        };
        if !(name.is_empty() && one == "1") {
            let (a, b) = unit(name)?;
            let power = power.saturating_mul(sign);
            f *= a.powi(power.into());
            k = k.times(b, power);
        }
        if end == rest.len() {
            return Some((f, k));
        }
        // "N/m/s" divides by both.
        sign = if rest[end..].starts_with('/') { -1 } else { sign };
        rest = &rest[end + rest[end..].chars().next()?.len_utf8()..];
    }
}

/// Whether spaces stand only between groups of three digits, as in "10 000" and "0.000 1". "0 5" and "0 500" may have lost a point.
fn grouped(number: &str) -> bool {
    let digits = number.trim_start_matches(['+', '-']).split(['e', 'E']).next().unwrap_or_default().trim();
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let groups = |s: &str| s.split([' ', '\u{a0}']).map(str::len).collect::<Vec<_>>();
    let (whole_groups, part_groups) = (groups(whole), groups(part));
    let whole_fits = whole_groups.len() == 1 || (!whole.starts_with('0') && (1..=3).contains(&whole_groups[0]) && whole_groups[1..].iter().all(|n| *n == 3));
    let last = part_groups.len() - 1;
    whole_fits && (last == 0 || ((1..=3).contains(&part_groups[last]) && part_groups[..last].iter().all(|n| *n == 3)))
}

/// Reads what a person typed. Without a unit it is taken in the one that stands beside the box.
/// A speed of turning in 1/s is refused: ω is written so too, and is then in radians.
pub fn read(text: &str, kind: Kind, plain: &str) -> Result<f64, String> {
    let (value, unit) = with_unit(text, kind, plain)?;
    if kind == Kind::RATE && !["rpm", "Hz", "min"].iter().any(|u| unit.contains(u)) {
        return Err(format!("{unit} does not say whether turns or radians are meant. Write rpm, 1/min or Hz."));
    }
    Ok(value)
}

/// The same for a limit in a person's own formulas, where 1/s is only a unit and can be a rate of anything.
pub fn read_in_formula(text: &str, kind: Kind, plain: &str) -> Result<f64, String> {
    with_unit(text, kind, plain).map(|v| v.0)
}

/// The value, and the unit that it was taken in.
fn with_unit(text: &str, kind: Kind, plain: &str) -> Result<(f64, String), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("A number is needed here.".into());
    }
    let numeric = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-' | '/' | ' ' | '\u{a0}');
    let mut end = text.find(|c| !numeric(c)).unwrap_or(text.len());
    // "1e-3" has an e in it, and "5 ft" must not lose its space.
    if text[end..].starts_with(['e', 'E']) && text[end + 1..].starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '+') {
        let more = text[end + 2..].find(|c: char| !c.is_ascii_digit()).map_or(text.len(), |i| end + 2 + i);
        end = more;
    }
    let (number, unit) = text.split_at(end);
    if typed::two_ways(number) {
        return Err(format!("{}.", typed::COMMA));
    }
    // A slash at the end belongs to the unit, and the 1 before it too: "5 1/K" is 5 times 1/K.
    let (number, unit) = match number.trim().strip_suffix('/') {
        Some(n) => {
            let n = n.trim_end();
            let n = n.strip_suffix('1').filter(|n| n.ends_with([' ', '\u{a0}'])).unwrap_or(n);
            (n.trim_end(), format!("1/{}", unit.trim()))
        }
        None => (number.trim(), unit.trim().to_string()),
    };
    let number = number.replace(',', ".");
    let value = match number.split_once('/') {
        Some((a, b)) => {
            let (whole, a) = a.trim().rsplit_once(' ').unwrap_or(("0", a.trim()));
            let n = |s: &str| s.trim().parse::<f64>().ok();
            // "-1 1/2" is one and a half below zero. "1 000/2" and "1 3/2" can be read in two ways.
            let mixed = whole != "0";
            n(whole).zip(n(a)).zip(n(b)).filter(|((_, a), b)| *b != 0. && (!mixed || 0. < *a && a < b)).map(|((w, a), b)| w + if whole.trim_start().starts_with('-') { -a / b } else { a / b })
        }
        None if !grouped(&number) => return Err(format!("\"{text}\" can be read in two ways. A space may only stand between thousands, as in 10 000.")),
        None => number.replace([' ', '\u{a0}'], "").parse().ok(),
    }
    .filter(|v: &f64| v.is_finite())
    .ok_or_else(|| format!("\"{text}\" does not begin with a number."))?;
    let (f, k) = units(if unit.is_empty() { plain } else { &unit }).ok_or_else(|| format!("\"{unit}\" is not a unit that is known here."))?;
    if k != kind {
        return Err(format!("This has to be {}. {unit} is {}.", kind.word(), k.word()));
    }
    Ok((value * f, if unit.is_empty() { plain.to_string() } else { unit }))
}

pub(crate) fn first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A number with no more digits than mean something.
pub fn number(v: f64) -> String {
    if v == 0. {
        return "0".into();
    }
    if !v.is_finite() {
        return "no number".into();
    }
    let a = v.abs();
    if !(1e-4..1e7).contains(&a) {
        return format!("{v:.3e}");
    }
    let places = (3 - a.log10().floor() as i32).clamp(0, 8) as usize;
    let s = format!("{v:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

/// A quantity as an engineer writes it: 4.25 kN and not 4250 kg·m/s².
pub fn write(v: f64, kind: Kind) -> String {
    let in_ = |u: &str| { let f = units(u).map_or(1., |x| x.0); format!("{} {u}", number(v / f)) };
    let a = v.abs();
    match kind {
        Kind::NUMBER => number(v),
        Kind::LENGTH => in_(if a < 1e-5 && a > 0. { "µm" } else if a < 1. { "mm" } else if a < 1000. { "m" } else { "km" }),
        Kind::AREA => in_(if a < 1e-2 { "mm²" } else { "m²" }),
        Kind::VOLUME => in_(if a < 1e-5 { "mm³" } else if a < 1e-3 { "cm³" } else { "m³" }),
        Kind::INERTIA => in_(if a < 1e-6 { "mm⁴" } else { "cm⁴" }),
        Kind::MASS => in_(if a < 1. { "g" } else { "kg" }),
        Kind::TIME => in_(if a < 1. { "ms" } else if a < 3600. { "s" } else { "h" }),
        Kind::SPEED => in_("m/s"),
        Kind::ACCELERATION => in_("m/s²"),
        Kind::FORCE => in_(if a < 1000. { "N" } else if a < 1e6 { "kN" } else { "MN" }),
        Kind::PRESSURE => in_(if a < 1e3 { "Pa" } else if a < 1e5 { "kPa" } else if a < 1e10 { "MPa" } else { "GPa" }),
        Kind::MOMENT => in_(if a < 1000. { "N·m" } else { "kN·m" }),
        Kind::LINE_LOAD => in_(if a < 1e3 { "N/m" } else { "N/mm" }),
        Kind::DENSITY => in_("g/cm³"),
        Kind::POWER => in_(if a < 1000. { "W" } else { "kW" }),
        Kind::RATE => in_(if a < 1000. { "Hz" } else { "kHz" }),
        Kind::HEAT => in_("K"),
        Kind::EXPANSION => format!("{} µm/m·K", number(v * 1e6)),
        Kind::CONDUCTIVITY => format!("{} W/m·K", number(v)),
        Kind::TRANSFER => format!("{} W/m²·K", number(v)),
        Kind::RESISTANCE => format!("{} K/W", number(v)),
        _ => number(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() <= b.abs() * 1e-9, "{a} is not {b}");
    }

    #[test]
    fn what_a_person_types_is_read() {
        for (text, kind, want) in [
            ("3.2 kN", Kind::FORCE, 3200.),
            ("3,2kN", Kind::FORCE, 3200.),
            ("1/4 in", Kind::LENGTH, 0.00635),
            ("1 1/2 in", Kind::LENGTH, 0.0381),
            ("-1 1/2 in", Kind::LENGTH, -0.0381),
            ("-1/4 in", Kind::LENGTH, -0.00635),
            ("-0 1/4 in", Kind::LENGTH, -0.00635),
            ("1e-3 m", Kind::LENGTH, 0.001),
            ("2.7 g/cm3", Kind::DENSITY, 2700.),
            ("5 N·m", Kind::MOMENT, 5.),
            ("5 Nm", Kind::MOMENT, 5.),
            ("9.81 m/s^2", Kind::ACCELERATION, 9.81),
            ("70 GPa", Kind::PRESSURE, 70e9),
            ("145.0377377302092 psi", Kind::PRESSURE, 1e6),
            ("6000 rpm", Kind::RATE, 100.),
            ("23 µm/m/K", Kind::EXPANSION, 23e-6),
            // A thermal resistance of a heat sink: K/W is kelvin over watt, and °C/W is the same step.
            ("1.5 K/W", Kind::RESISTANCE, 1.5),
            ("0.25 K/W", Kind::RESISTANCE, 0.25),
            ("2 °C/W", Kind::RESISTANCE, 2.),
            ("12 lbf/in", Kind::LINE_LOAD, 12. * 4.4482216152605 / 0.0254),
            ("10 000 N", Kind::FORCE, 10_000.),
            ("1 000 000 N", Kind::FORCE, 1e6),
            ("10\u{a0}000,5 N", Kind::FORCE, 10_000.5),
            ("0.000 1 m", Kind::LENGTH, 1e-4),
            ("- 5 mm", Kind::LENGTH, -0.005),
            ("5 e-3 m", Kind::LENGTH, 0.005),
            // One over a unit: 1200 turns in a minute are 20 in a second.
            ("1200 1/min", Kind::RATE, 20.),
            ("1 200 1/min", Kind::RATE, 20.),
            ("1200 /min", Kind::RATE, 20.),
            ("0.5 1/K", Kind::EXPANSION, 0.5),
            ("23e-6 1/K", Kind::EXPANSION, 23e-6),
            ("1/K", Kind::EXPANSION, 1.),
        ] {
            near(read(text, kind, "").unwrap_or_else(|e| panic!("{text}: {e}")), want);
        }
        near(read("40", Kind::LENGTH, "mm").unwrap(), 0.04);
    }

    #[test]
    fn a_fraction_below_nothing_keeps_all_of_its_size() {
        // −1 1/2 in is −(1 + 1/2) in = −1.5·25.4 mm = −38.1 mm, and not −1 + 1/2.
        near(read("-1 1/2 in", Kind::LENGTH, "").unwrap(), -0.0381);
        near(read("-2 3/4", Kind::LENGTH, "mm").unwrap(), -0.00275);
        near(read("-1/4 in", Kind::LENGTH, "").unwrap(), -0.00635);
        near(read("-0 1/2 in", Kind::LENGTH, "").unwrap(), -0.0127);
    }

    #[test]
    fn a_unit_with_a_digit_in_its_name_is_read() {
        // Standard gravity is 9.806 65 m/s² exactly (3rd CGPM, 1901: https://www.bipm.org/en/committees/cg/cgpm/3-1901/resolution-2).
        near(read("2 g0", Kind::ACCELERATION, "").unwrap(), 19.6133);
        near(read("2 G", Kind::ACCELERATION, "").unwrap(), 19.6133);
        near(crate::work("3 g0", Kind::ACCELERATION, "m/s2", &|_| None).unwrap(), 29.41995);
        // A power is still a power.
        near(read("2 cm3", Kind::VOLUME, "").unwrap(), 2e-6);
        near(read("2 g/cm3", Kind::DENSITY, "").unwrap(), 2000.);
    }

    #[test]
    fn what_does_not_fit_is_refused_in_words() {
        assert_eq!(read("5 N", Kind::LENGTH, "mm").unwrap_err(), "This has to be a length. N is a force.");
        assert_eq!(read("5 xy", Kind::LENGTH, "mm").unwrap_err(), "\"xy\" is not a unit that is known here.");
        assert!(read("abc", Kind::LENGTH, "mm").is_err() && read("", Kind::LENGTH, "mm").is_err() && read("1/0", Kind::NUMBER, "").is_err());
        assert!(read("1 000/2 N", Kind::FORCE, "").is_err(), "500 to one person, and 1 to this program before");
        assert!(read("5 m^100*m^100", Kind::LENGTH, "").is_err());
    }

    #[test]
    fn a_lost_point_or_a_lost_part_of_a_fraction_is_not_guessed() {
        for text in ["0 5 mm", "1 5 mm", "0 500 mm", "-0 500 mm", "1\u{a0}5 mm", "10 00 mm", "1000 000 mm", "1.5 1 mm", "1. 5 mm", "0 5e1 mm", "0 5"] {
            assert!(read(text, Kind::LENGTH, "mm").is_err_and(|e| e.contains("two ways")), "{text}");
        }
        // These were 11 mm, 11 in, 5 mm and 11 mm.
        for text in ["1 1/mm", "1 1/ in", "5 /mm", "1 1/"] {
            assert!(read(text, Kind::LENGTH, "mm").is_err(), "{text}");
        }
    }

    #[test]
    fn a_speed_in_one_over_seconds_may_be_in_radians() {
        for text in ["157.08 1/s", "157.08 /s", "157.08 s^-1", "157.08 s-1", "0.15708 1/ms"] {
            assert!(read(text, Kind::RATE, "rpm").is_err_and(|e| e.contains("turns or radians")), "{text}");
        }
        assert!(read("157.08", Kind::RATE, "1/s").is_err_and(|e| e.contains("turns or radians")), "the unit of a heading");
        near(read("1500", Kind::RATE, "rpm").unwrap(), 25.);
        near(read("25 Hz", Kind::RATE, "").unwrap(), 25.);
        near(read("1500 min^-1", Kind::RATE, "").unwrap(), 25.);
        near(read_in_formula("25 1/s", Kind::RATE, "1/min").unwrap(), 25.);
    }

    #[test]
    fn it_is_written_as_an_engineer_would() {
        assert_eq!(write(4250., Kind::FORCE), "4.25 kN");
        assert_eq!(write(0.0032, Kind::LENGTH), "3.2 mm");
        assert_eq!(write(276e6, Kind::PRESSURE), "276 MPa");
        assert_eq!(write(1.23456789, Kind::NUMBER), "1.235");
        assert_eq!(write(2700., Kind::DENSITY), "2.7 g/cm³");
    }
}
