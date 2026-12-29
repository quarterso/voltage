//! Words instead of SPICE: what a source gives and what to work out, as a few named fields that become the line the
//! simulator reads, and come back from it.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub label: &'static str,
    pub unit: &'static str,
    /// What an empty field means.
    pub start: &'static str,
}

const fn f(label: &'static str, unit: &'static str, start: &'static str) -> Field {
    Field { label, unit, start }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Steady,
    Sine,
    Pulse,
    Points,
    Op,
    Time,
    Frequency,
    Sweep,
}
use Form::*;

pub const SOURCES: [Form; 4] = [Steady, Sine, Pulse, Points];
pub const ANALYSES: [Form; 4] = [Op, Time, Frequency, Sweep];

impl Form {
    pub fn title(self) -> &'static str {
        match self {
            Steady => "Steady",
            Sine => "Sine",
            Pulse => "Pulse",
            Points => "Points",
            Op => "Rest",
            Time => "Time",
            Frequency => "Frequency",
            Sweep => "Sweep",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Steady => "The same all the time, as a battery.",
            Sine => "A sine wave, as a signal generator gives.",
            Pulse => "Between two values, over and over: a square wave or a clock.",
            Points => "Straight lines between points: time, value, time, value.",
            Op => "Every voltage and current once nothing moves any more.",
            Time => "What a scope would show, from the start.",
            Frequency => "Gain and phase over frequency: a Bode plot. One source needs a small signal of 1.",
            Sweep => "One source turned from a value to another: a curve of output against input.",
        }
    }

    pub fn fields(self) -> &'static [Field] {
        match self {
            Steady => const { &[f("Value", "", "0"), f("Small signal", "", "")] },
            Sine => const { &[f("Amplitude", "", "1"), f("Frequency", "Hz", "1k"), f("Middle", "", "0"), f("Starts at", "s", "0"), f("Small signal", "", "")] },
            Pulse => const { &[f("Low", "", "0"), f("High", "", "5"), f("Period", "s", "1m"), f("High for", "s", "0.5m"), f("Rise and fall", "s", "1u"), f("Starts at", "s", "0"), f("Small signal", "", "")] },
            Points => const { &[f("Points", "", "0 0 1m 5")] },
            Op => &[],
            Time => const { &[f("Stop at", "s", "5m"), f("Record from", "s", "0"), f("Largest step", "s", "")] },
            Frequency => const { &[f("From", "Hz", "10"), f("To", "Hz", "1Meg"), f("Points a decade", "", "50")] },
            Sweep => const { &[f("Source", "", "V1"), f("From", "", "0"), f("To", "", "5"), f("Step", "", "0.05")] },
        }
    }

    /// The text of the source, or the command. Empty fields get their start.
    pub fn write(self, v: &[String]) -> String {
        let fields = self.fields();
        let g = |i: usize| match v.get(i).map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty()) {
            Some(s) => s,
            None => fields[i].start.to_string(),
        };
        let ac = |i: usize| if g(i).is_empty() || g(i) == "0" { String::new() } else { format!(" AC {}", g(i)) };
        match self {
            Steady => format!("{}{}", g(0), ac(1)),
            Sine => format!("SINE({} {} {}{}){}", g(2), g(0), g(1), if g(3) == "0" { String::new() } else { format!(" {}", g(3)) }, ac(4)),
            Pulse => format!("PULSE({} {} {} {} {} {} {}){}", g(0), g(1), g(5), g(4), g(4), g(3), g(2), ac(6)),
            Points => format!("PWL({})", g(0)),
            Op => ".op".into(),
            Time => {
                let (from, step) = (g(1), g(2));
                match (from.as_str(), step.as_str()) {
                    ("0", "") => format!(".tran {}", g(0)),
                    (_, "") => format!(".tran 0 {} {from}", g(0)),
                    _ => format!(".tran 0 {} {from} {step}", g(0)),
                }
            }
            Frequency => format!(".ac dec {} {} {}", g(2), g(0), g(1)),
            Sweep => format!(".dc {} {} {} {}", g(0), g(1), g(2), g(3)),
        }
    }

    /// Reads a source or a command back into fields. `None` is something these forms cannot say; it stays as it is.
    pub fn read(text: &str) -> Option<(Form, Vec<String>)> {
        let t = text.trim();
        let s = |x: &[&str]| x.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        if t.starts_with('.') {
            let w: Vec<&str> = t.split_whitespace().collect();
            return Some(match (w[0].to_lowercase().as_str(), &w[1..]) {
                (".op", []) => (Op, vec![]),
                (".tran", [stop]) => (Time, s(&[stop, "", ""])),
                (".tran", [_, stop]) => (Time, s(&[stop, "", ""])),
                (".tran", [_, stop, from]) => (Time, s(&[stop, from, ""])),
                (".tran", [_, stop, from, step]) => (Time, s(&[stop, from, step])),
                (".ac", [kind, n, from, to]) if kind.eq_ignore_ascii_case("dec") => (Frequency, s(&[from, to, n])),
                (".dc", [what, from, to, step]) => (Sweep, s(&[what, from, to, step])),
                _ => return None,
            });
        }
        let (wave, ac) = match t.to_uppercase().find("AC ").filter(|i| *i == 0 || t.as_bytes()[i - 1] == b' ') {
            Some(i) => (t[..i].trim(), t[i + 3..].trim()),
            None => (t, ""),
        };
        if ac.contains(' ') {
            return None;
        }
        let upper = wave.to_uppercase();
        let inside = |name: &str| upper.strip_prefix(name)?.trim_start().starts_with('(').then(|| wave.trim_end_matches(')').split_once('(').map_or("", |x| x.1).split([' ', ',', '\t']).filter(|x| !x.is_empty()).collect::<Vec<_>>());
        if let Some(v) = inside("SINE").or_else(|| inside("SIN")) {
            return (2..=4).contains(&v.len()).then(|| (Sine, s(&[v[1], v.get(2).unwrap_or(&""), v[0], v.get(3).unwrap_or(&""), ac])));
        }
        if let Some(v) = inside("PULSE") {
            return (v.len() == 7 && v[3] == v[4]).then(|| (Pulse, s(&[v[0], v[1], v[6], v[5], v[3], v[2], ac])));
        }
        if let Some(v) = inside("PWL") {
            return Some((Points, vec![v.join(" ")]));
        }
        let wave = wave.strip_prefix("DC ").unwrap_or(wave).trim();
        (!wave.contains([' ', '('])).then(|| (Steady, s(&[wave, ac])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_form_writes_it_reads_back() {
        let own = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        for (f, v, text) in [
            (Steady, own(&["5", ""]), "5"),
            (Steady, own(&["0", "1"]), "0 AC 1"),
            (Sine, own(&["2", "50", "1", "0", ""]), "SINE(1 2 50)"),
            (Sine, own(&["1", "1k", "0", "2m", "1"]), "SINE(0 1 1k 2m) AC 1"),
            (Pulse, own(&["0", "5", "1m", "0.5m", "1u", "0", ""]), "PULSE(0 5 0 1u 1u 0.5m 1m)"),
            (Points, own(&["0 0 1m 5"]), "PWL(0 0 1m 5)"),
            (Op, vec![], ".op"),
            (Time, own(&["5m", "0", ""]), ".tran 5m"),
            (Time, own(&["5m", "1m", "1u"]), ".tran 0 5m 1m 1u"),
            (Frequency, own(&["10", "1Meg", "20"]), ".ac dec 20 10 1Meg"),
            (Sweep, own(&["V2", "0", "5", "0.1"]), ".dc V2 0 5 0.1"),
        ] {
            assert_eq!(f.write(&v), text);
            let (g, w) = Form::read(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!((g, g.write(&w).as_str()), (f, text));
        }
        assert_eq!(Sine.write(&[]), "SINE(0 1 1k)", "empty fields have a start");
        for odd in ["PULSE(0 5 0 1u 2u 1m 2m)", "EXP(0 1 1m)", ".ac lin 10 1 2", "SINE(0 1 1k 0 0 90)", "5 AC 1 90"] {
            assert_eq!(Form::read(odd), None, "{odd}");
        }
    }
}
