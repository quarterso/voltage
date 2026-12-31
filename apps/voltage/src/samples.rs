//! Circuits to begin with, each one a lesson. They are drawn here in code, so every wire ends where its pin is.

use quarter_schematic::{Item, Placed, Point, Sheet, Turn, symbol};

pub struct Sample {
    pub id: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// The curves that tell the story.
    pub show: &'static [&'static str],
    build: fn() -> Sheet,
}

impl Sample {
    pub fn sheet(&self) -> Sheet {
        (self.build)()
    }
}

pub const SAMPLES: &[Sample] = &[
    Sample { id: "divider", title: "Voltage divider", about: "Two resistors share 10 V. Change one and watch.", show: &["V(out)"], build: divider },
    Sample { id: "battery", title: "Measure a battery", about: "Two resistors halve the battery voltage for an ADC input.", show: &["V(in)", "V(out)"], build: battery },
    Sample { id: "rc", title: "RC charge", about: "A capacitor reaches 63 % after one time constant.", show: &["V(in)", "V(out)"], build: rc },
    Sample { id: "rc-limits", title: "RC charge with limits", about: "Two measurements with limits. One passes and one fails: change the pulse so that both pass.", show: &["V(out)"], build: rc_limits },
    Sample { id: "low-pass", title: "Low-pass filter", about: "A Bode plot with its corner at 1 kHz.", show: &["V(out)"], build: low_pass },
    Sample { id: "rlc", title: "RLC ringing", about: "Less resistance, more ringing.", show: &["V(in)", "V(out)"], build: rlc },
    Sample { id: "rectifier", title: "Half-wave rectifier", about: "A diode and a capacitor make DC from AC.", show: &["V(in)", "V(out)"], build: rectifier },
    Sample { id: "inverting-amp", title: "Inverting amplifier", about: "An op amp with a gain of −10. The output clips at the supply rails.", show: &["V(in)", "V(out)"], build: inverting },
    Sample { id: "common-emitter", title: "Transistor amplifier", about: "One transistor, biased and amplifying.", show: &["V(in)", "V(out)"], build: common_emitter },
    Sample { id: "mosfet-switch", title: "MOSFET switch", about: "A logic level turns an LED on and off.", show: &["V(gate)", "I(D1)"], build: mosfet_switch },
    Sample { id: "loop-gain", title: "Loop gain and phase margin", about: "A gain of 1000 and two poles. The phase margin is small: move the second pole up.", show: &["V(out)"], build: loop_gain },
];

/// The worked example that the start page opens in one press.
pub const WORKED: &str = "rc-limits";

/// Puts parts down and joins them.
#[derive(Default)]
struct Draw(Sheet);

const R0: Turn = Turn { mirror: false, quarters: 0 };
const R90: Turn = Turn { mirror: false, quarters: 1 };
const R270: Turn = Turn { mirror: false, quarters: 3 };

impl Draw {
    /// Puts a part so that its first pin is at `at`, and gives back the places of all its pins.
    fn part(&mut self, sym: &str, name: &str, value: &str, at: Point, turn: Turn) -> Vec<Point> {
        let first = turn.point(symbol(sym).expect("a known part").pins[0].at);
        let p = Placed::new(sym, (at.0 - first.0, at.1 - first.1), turn, name, value);
        let pins = p.pins();
        self.0.items.push(Item::Part(p));
        pins
    }

    /// A wire through these places, across first and then down where they are not in line.
    fn wire(&mut self, p: &[Point]) {
        for w in p.windows(2) {
            let corner = (w[1].0, w[0].1);
            for (a, b) in [(w[0], corner), (corner, w[1])] {
                if a != b {
                    self.0.items.push(Item::Wire(a, b));
                }
            }
        }
    }

    fn name(&mut self, at: Point, name: &str) {
        self.0.items.push(Item::Flag(at, name.into()));
    }

    fn ground(&mut self, at: Point) {
        self.name(at, "0");
    }

    fn text(&mut self, at: Point, text: &str, command: bool) {
        self.0.items.push(Item::Text { at, text: text.into(), command, look: "Left 2".into() });
    }
}

/// A source at the left, something in line, something to ground: most first circuits.
fn chain(source: &str, line: &[(&str, &str, &str)], down: (&str, &str, &str), command: &str, note: &str) -> Sheet {
    let mut d = Draw::default();
    let v = d.part("voltage", "V1", source, (96, 160), R0);
    let mut at = (96, 112);
    d.wire(&[v[0], at]);
    d.name(at, "in");
    for (sym, name, value) in line {
        let next = (at.0 + 80, at.1);
        d.wire(&[at, next]);
        // Turned so that current runs left to right.
        let p = d.part(sym, name, value, next, R270);
        at = *p.last().expect("two pins");
    }
    let out = (at.0 + 80, at.1);
    d.wire(&[at, out]);
    d.name(out, "out");
    let p = d.part(down.0, down.1, down.2, (out.0, 160), R0);
    d.wire(&[out, p[0]]);
    for (q, level) in [(v[1], 272), (p[1], 272)] {
        d.wire(&[q, (q.0, level)]);
        d.ground((q.0, level));
    }
    d.text((96, 336), command, true);
    d.text((96, 384), note, false);
    d.0
}

fn divider() -> Sheet {
    chain("10", &[("res", "R1", "1k")], ("res", "R2", "2.2k"), ".op", "V(out) = 10 V × R2 / (R1 + R2)")
}

fn battery() -> Sheet {
    chain("3.7", &[("res", "R1", "100k")], ("res", "R2", "100k"), ".dc V1 3 4.2 0.05", "The chip may see 3.3 V at the most. Both resistors together take 19 µA all the time")
}

fn rc() -> Sheet {
    chain("PULSE(0 5 0 1u 1u 5m 10m)", &[("res", "R1", "1k")], ("cap", "C1", "1u"), ".tran 20m", "After one RC, here 1 ms, the output is at 63 %")
}

/// The RC charge with two `.meas` lines and a limit for each, written in the drawing as SPICE comments that LTspice ignores.
/// The time to 63 % is 1 ms and passes. After 5 ms the output is at 99.3 % of 5 V, 4.97 V, and the limit asks for 4.99 V.
fn rc_limits() -> Sheet {
    let mut d = Draw(rc());
    for (k, line) in [".meas tran t63 WHEN V(out)=3.1606", ".meas tran vtop MAX V(out)", "* limit t63 value 0.9..1.1 ms", "* limit vtop value >= 4.99 V"].iter().enumerate() {
        d.text((96, 432 + 48 * k as i32), line, true);
    }
    d.text((96, 624), "vtop fails: in 5 ms the output reaches 4.97 V, not 4.99 V.\nTo fix it, click V1 and set High for to 7m.\nThen open the Limits tab and press Try an example capture.", false);
    d.0
}

fn low_pass() -> Sheet {
    chain("SINE(0 1 1k) AC 1", &[("res", "R1", "1k")], ("cap", "C1", "159n"), ".ac dec 50 10 100k", "The corner is at 1 / (2π R C), 1 kHz")
}

fn rlc() -> Sheet {
    chain("PULSE(0 1 0 10n 10n 1m 2m)", &[("res", "R1", "100"), ("ind", "L1", "10m")], ("cap", "C1", "10n"), ".tran 600u", "It rings at 1 / (2π √(L C)), about 16 kHz")
}

/// A loop gain T by itself: 1000 at DC, a pole at 100 Hz (R1, C1) and one at 16 kHz (L1, R1). By hand it crosses 0 dB near
/// 40 kHz with about 22 degrees of phase margin. The sine is for Time, where a source with only an AC value stands still.
fn loop_gain() -> Sheet {
    chain("SINE(0 1 1k) AC 1000", &[("res", "R1", "10k"), ("ind", "L1", "100m")], ("cap", "C1", "159n"), ".ac dec 50 1 1meg", "Read the margins beside the curve. A smaller L1 moves the second pole up")
}

/// The RC charge a hundred times with parts of 5 % and 10 %: the spread of the time to 63 % and how many are in the limit.
/// By hand: 1 ms nominal; R and C at their ends give 0.855 to 1.155 ms. It is not one of the SAMPLES, since a run of
/// `.step` says what it did.
pub fn tolerance_run() -> Sheet {
    let mut d = Draw(chain("PULSE(0 5 0 1u 1u 5m 10m)", &[("res", "R1", "{mc(1k,0.05)}")], ("cap", "C1", "{mc(1u,0.1)}"), ".tran 3m", "A hundred runs. Click an empty place to see the spread and the yield at the right"));
    for (k, line) in [".step param run 1 100 1", ".meas tran t63 WHEN V(out)=3.1606", "* limit t63 value 0.93..1.07 ms"].iter().enumerate() {
        d.text((96, 432 + 48 * k as i32), line, true);
    }
    d.0
}

fn rectifier() -> Sheet {
    let mut s = chain("SINE(0 10 60)", &[("diode", "D1", "1N4007")], ("cap", "C1", "100u"), ".tran 100m", "The capacitor holds the voltage between two peaks");
    let mut d = Draw(std::mem::take(&mut s));
    let out = d.0.parts().find(|p| p.1.name() == "C1").map(|p| p.1.pins()[0]).expect("the capacitor is there");
    let top = (out.0 + 144, 112);
    d.wire(&[(out.0, 112), top]);
    let r = d.part("res", "R1", "1k", (top.0, 160), R0);
    d.wire(&[top, r[0]]);
    d.wire(&[r[1], (r[1].0, 272)]);
    d.ground((r[1].0, 272));
    d.0
}

fn inverting() -> Sheet {
    let mut d = Draw::default();
    let v = d.part("voltage", "V1", "SINE(0 0.5 1k)", (96, 256), R0);
    d.wire(&[v[0], (96, 208)]);
    d.name((96, 208), "in");
    let r1 = d.part("res", "R1", "1k", (176, 208), R270);
    d.wire(&[(96, 208), r1[0]]);
    let minus = (352, 208);
    d.wire(&[r1[1], minus]);
    // plus, minus, supply +, supply −, out
    let u = Placed::new("OpAmps\\opamp2", (384, 160), R0, "U1", "opamp_rails");
    let pins = u.pins();
    d.0.items.push(Item::Part(u));
    let r2 = d.part("res", "R2", "10k", (336, 96), R270);
    d.wire(&[(304, 208), (304, 96), r2[0]]);
    let out = (480, pins[4].1);
    d.wire(&[r2[1], (out.0, 96), out]);
    d.wire(&[pins[4], out, (560, out.1)]);
    d.name((560, out.1), "out");
    d.wire(&[pins[0], (336, pins[0].1), (336, 336)]);
    d.ground((336, 336));
    d.wire(&[pins[2], (pins[2].0, 160)]);
    d.name((pins[2].0, 160), "VP");
    d.wire(&[pins[3], (pins[3].0, 288)]);
    d.name((pins[3].0, 288), "VN");
    let p = d.part("voltage", "V2", "9", (640, 144), R0);
    d.name(p[0], "VP");
    d.ground(p[1]);
    let n = d.part("voltage", "V3", "-9", (640, 288), R0);
    d.name(n[0], "VN");
    d.ground(n[1]);
    d.wire(&[v[1], (96, 368)]);
    d.ground((96, 368));
    d.text((96, 432), ".tran 3m", true);
    d.text((96, 480), "The gain is −R2 / R1. Raise the input to 1 V and it clips at the supplies", false);
    d.0
}

fn common_emitter() -> Sheet {
    let mut d = Draw::default();
    let rail = 64;
    let q = Placed::new("npn", (352, 224), R0, "Q1", "2N3904");
    let [c, b, e] = q.pins()[..] else { unreachable!("a transistor has three pins") };
    d.0.items.push(Item::Part(q));
    let rc = d.part("res", "RC", "4.7k", (c.0, 96), R0);
    d.wire(&[(c.0, rail), rc[0]]);
    d.wire(&[rc[1], c]);
    let r1 = d.part("res", "R1", "47k", (288, 96), R0);
    d.wire(&[(288, rail), r1[0]]);
    d.wire(&[r1[1], (288, b.1)]);
    d.wire(&[(288, b.1), b]);
    let r2 = d.part("res", "R2", "10k", (288, 320), R0);
    d.wire(&[(288, b.1), r2[0]]);
    let re = d.part("res", "RE", "1k", (e.0, 352), R0);
    d.wire(&[e, re[0]]);
    let ce = d.part("cap", "CE", "100u", (e.0 + 112, 368), R0);
    d.wire(&[(e.0, 336), (ce[0].0, 336), ce[0]]);
    let c1 = d.part("cap", "C1", "10u", (160, b.1), R270);
    d.wire(&[c1[1], (288, b.1)]);
    let v = d.part("voltage", "V1", "SINE(0 10m 1k)", (80, 320), R0);
    d.wire(&[v[0], (80, b.1), c1[0]]);
    d.name((80, b.1), "in");
    let c2 = d.part("cap", "C2", "10u", (c.0 + 64, 208), R270);
    d.wire(&[(c.0, 208), c2[0]]);
    let out = (c.0 + 208, 208);
    d.wire(&[c2[1], out]);
    d.name(out, "out");
    let rl = d.part("res", "RL", "10k", (out.0, 256), R0);
    d.wire(&[out, rl[0]]);
    let v2 = d.part("voltage", "V2", "12", (out.0 + 112, 96), R0);
    d.wire(&[(288, rail), (v2[0].0, rail), v2[0]]);
    for p in [v[1], r2[1], re[1], ce[1], rl[1], v2[1]] {
        d.wire(&[p, (p.0, p.1 + 32)]);
        d.ground((p.0, p.1 + 32));
    }
    d.text((80, 544), ".tran 5m", true);
    d.text((80, 592), "R1 and R2 set the base. The gain is about −RC‖RL over the emitter's own resistance", false);
    d.0
}

fn mosfet_switch() -> Sheet {
    let mut d = Draw::default();
    let m = Placed::new("nmos", (304, 272), R0, "M1", "2N7000");
    let [drain, gate, source] = m.pins()[..] else { unreachable!("a MOSFET has three pins") };
    d.0.items.push(Item::Part(m));
    let r = d.part("res", "R1", "330", (drain.0, 80), R0);
    let led = d.part("LED", "D1", "LED_red", (drain.0, 192), R0);
    d.wire(&[r[1], led[0]]);
    d.wire(&[led[1], drain]);
    let v = d.part("voltage", "V1", "PULSE(0 5 1m 1u 1u 2m 4m)", (128, 384), R0);
    let rg = d.part("res", "R2", "100", (176, gate.1), R270);
    d.wire(&[v[0], (128, gate.1), rg[0]]);
    d.wire(&[rg[1], gate]);
    d.name((gate.0 - 16, gate.1), "gate");
    let v2 = d.part("voltage", "V2", "5", (560, 128), R0);
    d.wire(&[r[0], (r[0].0, 48), (v2[0].0, 48), v2[0]]);
    for p in [v[1], source, v2[1]] {
        d.wire(&[p, (p.0, p.1 + 48)]);
        d.ground((p.0, p.1 + 48));
    }
    d.text((128, 560), ".tran 10m", true);
    d.text((128, 608), "R1 sets the current of the LED: (5 V − its drop) / R1", false);
    d.0
}

const _: Turn = R90;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::{Answer, work};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn every_sample_is_whole_and_tells_its_story() {
        for s in SAMPLES {
            let sheet = s.sheet();
            assert_eq!(Sheet::parse(&sheet.write()).as_ref(), Ok(&sheet));
            let Answer { plots, faults, doubts, .. } = work(&sheet, s.id, None, &AtomicBool::new(false));
            assert_eq!(faults, vec![], "{}:\n{}", s.id, quarter_schematic::netlist(&sheet, s.id).0);
            assert_eq!(doubts, vec![], "{}", s.id);
            let last = plots.last().unwrap();
            for n in s.show {
                assert!(last.get(n).is_some(), "{} has no {n}: {:?}", s.id, last.series.iter().map(|s| &s.name).collect::<Vec<_>>());
            }
        }
    }

    /// The note of the worked example says how to fix it. By hand: after 7 ms, 5 V × (1 − e^−7) is 4.995 V, over 4.99 V, and
    /// the time to 63 % stays 1 ms.
    #[test]
    fn the_worked_example_passes_when_its_note_is_followed() {
        let mut s = SAMPLES.iter().find(|s| s.id == WORKED).unwrap().sheet();
        for i in &mut s.items {
            match i {
                Item::Part(p) if p.name() == "V1" => p.set("Value", "PULSE(0 5 0 1u 1u 7m 10m)"),
                _ => {}
            }
        }
        let a = work(&s, WORKED, None, &AtomicBool::new(false));
        let (all, bad) = crate::sim_check::in_drawing(&a.netlist);
        assert!(bad.is_empty(), "{bad:?}");
        let v = crate::sim_check::check(&a, &quarter_report::limits::Limits { title: String::new(), all });
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["PASS", "PASS"], "{v:?}");
    }

    #[test]
    fn the_samples_do_what_they_say() {
        let of = |id: &str| {
            let s = SAMPLES.iter().find(|s| s.id == id).unwrap();
            work(&s.sheet(), id, None, &AtomicBool::new(false))
        };
        let span = |a: &Answer, n: &str| {
            let v = &a.plots.last().unwrap().get(n).unwrap().values;
            (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        };
        assert!((of("divider").plots[0].get("V(out)").unwrap().values[0] - 6.875).abs() < 1e-6);
        let (low, high) = span(&of("inverting-amp"), "V(out)");
        assert!((low + 5.).abs() < 0.05 && (high - 5.).abs() < 0.05, "{low} {high}");
        let (_, led) = span(&of("mosfet-switch"), "I(D1)");
        assert!((5e-3..12e-3).contains(&led), "{led}");
        let (low, high) = span(&of("common-emitter"), "V(out)");
        assert!(high - low > 0.8, "{low} {high}");
    }
}
