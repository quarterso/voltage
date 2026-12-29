//! The last independent test of the joined code: `voltage calc`, `voltage converter`, `voltage rf` and the simulator. Written
//! by a tester who wrote none of it. Each expected value is worked out another way: by hand (beside the test), in Python 3, or
//! by ngspice, which the test starts itself. A red test here is a fault that is still open. Red on 21 December: all but the
//! one against ngspice.
//!
//! The one against ngspice needs that program: cargo test -p voltage --test qa_final -- --include-ignored

use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use quarter_report::limits::Answer;
use voltage::calc::cli::{cli, key};
use voltage::calc::{Calc, Out};
use voltage::converter::{converter, Converter, Found};
use voltage::rf::{mask, run};

struct Folder(PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-qa-final-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn bench(spec: &str, file: (&str, &str)) -> Converter {
    converter(&Folder::new(&[("converter.txt", spec), file]).0).unwrap()
}

fn one<'a>(c: &'a Converter, line: &str) -> &'a Found {
    &c.found[c.spec.wants.iter().position(|w| w.text.starts_with(line)).unwrap_or_else(|| panic!("no line {line}"))]
}

const HEAD: &str = "vin 10..14 V nominal 12 V\nvout 5 V ±2 %\nrated 4 A\n";

fn wave(n: usize, dt: f64, cols: &[(&str, &dyn Fn(f64) -> f64)]) -> String {
    let head = cols.iter().fold("Time (s)".to_string(), |a, c| format!("{a},{}", c.0));
    (0..n).fold(head + "\n", |a, i| a + &format!("{:e}", i as f64 * dt) + &cols.iter().map(|c| format!(",{:.6}", (c.1)(i as f64 * dt))).collect::<String>() + "\n")
}

/// A switch node over many periods of 1 us: 0 V, the diode at -0.7 V for 40 ns, 12 V with a ringing of 100 MHz that starts
/// with 3 V. In the period `without` both switches change over with no dead time at all.
fn node(without: usize) -> impl Fn(f64) -> f64 {
    move |t| {
        let (k, n) = ((t * 1e6 + 1e-6).floor() as usize, (t * 1e9 + 1e-3) % 1000.);
        let low = if k == without { 0. } else { -0.7 };
        match n {
            n if n < 200. => 0.,
            n if n < 240. => low,
            n if n < 244. => low + (12. - low) * (n - 240.) / 4.,
            n if n < 800. => 12. + 3. * (-(n - 244.) / 30.).exp() * (2. * PI * 0.1 * (n - 244.)).sin(),
            n if n < 804. => 12. - 3. * (n - 800.),
            _ => 0.,
        }
    }
}

// 1. A sign turned round. A noise far under the carrier is a negative number of dBc. Written without its minus, the limit is
// above the carrier itself, and every file in the world holds it. For S11, a return loss and a stop band the mask refuses that.
#[test]
fn a_limit_on_noise_without_its_minus_is_refused() {
    let file = "Offset (Hz),Phase noise (dBc/Hz),Spur offset (Hz),Spur (dBc)\n1000,-20,2000,-3\n10000,-20,,\n100000,-20,,\n1000000,-20,,\n";
    let mut passed = vec![];
    for line in ["spur <= 80 dBc all", "L <= 95 dBc/Hz 1..1000 kHz", "integrated <= 75 dBc 1..1000 kHz"] {
        if mask::read(line).is_err() {
            continue;
        }
        let r = run(("a.csv", file.as_bytes()), None, Some(("m.txt", line.as_bytes())), None).unwrap();
        passed.push(format!("{line}: {} on an oscillator with -20 dBc/Hz and a spur of -3 dBc", r.found[0].answer.word()));
    }
    assert!(passed.is_empty(), "{passed:#?}");
}

// 2. A damaged file. The list of spurs was cut inside the last number of its second row, and the third row, -40.10 dBc, is
// gone. The table of the converter and the Touchstone reader notice such a cut.
#[test]
fn a_list_of_spurs_that_was_cut_inside_a_number_is_no_pass() {
    let whole = "Spur offset (Hz),Spur (dBc)\n1000,-92.31\n5000,-90.25\n60000,-40.10\n";
    let word = |t: &str| run(("a.csv", t.as_bytes()), None, Some(("m.txt", b"spur <= -80 dBc all")), None).map_or("refused", |r| r.found[0].answer.word());
    assert_eq!(word(whole), "FAIL");
    let cut = &whole[..whole.find("-90.25").unwrap() + 5];
    assert!(cut.ends_with("5000,-90.2"), "{cut}");
    assert_ne!(word(cut), "PASS");
}

// 3. A wrong scale. The probe divides by ten and the scope was set to 1:1, so a node of 12 V reads 1.2 V. The high level of a
// switch node is the input of a buck and the output of a boost: with 12 V in and 5 V out it is never 1.2 V. The start of the
// output is refused for the same mistake.
#[test]
fn a_switch_node_read_through_the_wrong_probe_setting_is_no_pass() {
    let spec = format!("{HEAD}switch rating 14 V\nfile switch s.csv node SW probe x10\n");
    let y = node(99);
    // 12 V and most of the 3 V of the ringing: over 14 V, by the real voltage.
    let real = bench(&spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &y)])));
    assert_eq!(one(&real, "switch rating").answer, Answer::Crossed, "{:?}", one(&real, "switch rating"));
    let tenth = bench(&spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &|t| y(t) / 10.)])));
    let f = one(&tenth, "switch rating");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

// 4. Five periods, and in the third there is no dead time at all: both switches conduct for a moment. The shortest dead time of
// the capture is 0, under the 10 ns that are asked for.
#[test]
fn a_period_without_any_dead_time_is_not_left_out() {
    let spec = format!("{HEAD}dead time 10..60 ns\nfile switch s.csv node SW\n");
    let of = |without: usize| bench(&spec, ("s.csv", &wave(10_000, 0.5e-9, &[("SW (V)", &node(without))])));
    let good = of(99);
    let f = one(&good, "dead time");
    // From the node alone it is an estimate, and the limit is not judged.
    assert!(matches!(&f.answer, Answer::NotChecked(w) if w.contains("add the gate channels")) && f.value.is_some_and(|v| (v - 40e-9).abs() < 1.5e-9), "{f:?}");
    let bad = of(2);
    let f = one(&bad, "dead time");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

// 5. The capture was triggered too late: the highest current is its first sample, 2.9 A and falling with 50 us. One sample
// before, it was 2.9 x e^0.1 = 3.205 A, over the limit of 3 A, and nobody knows how high it was at first.
#[test]
fn an_inrush_that_began_before_the_capture_is_no_pass() {
    let volts = |t: f64| (t / 4e-3).min(1.) * 5.;
    let amps = |t: f64| 2.9 * (-t / 50e-6).exp() + 0.05;
    let text = wave(2000, 5e-6, &[("VOUT (V)", &volts), ("I(VIN) (A)", &amps)]);
    let c = bench(&format!("{HEAD}inrush <= 3 A\nfile start s.csv output VOUT input I(VIN)\n"), ("s.csv", &text));
    let f = one(&c, "inrush");
    assert_ne!(f.answer, Answer::Held, "{f:?}");
}

// 6. Exactly on the limit. By hand: 3.333 V less 3.300 V is 33 mV, 1 % of 3.3 V. 3.3 V x 3.6 A over 12 V x 1.1 A is 11.88 W
// over 13.2 W, 90 %. A gain from 10 dB to -10 dB is at 0 dB half way, where 70 to 50 degrees is 60.
#[test]
fn what_lies_exactly_on_its_limit_does_not_fail() {
    let spec = |reg: &str, eff: &str| format!("vin 10..14 V nominal 12 V\nvout 3.3 V ±2 %\nrated 3.6 A\nload regulation <= {reg} %\nefficiency >= {eff} % at 3.6 A\nfile table t.csv\n");
    let table = "Vin (V),Iin (A),Vout (V),Iout (A)\n12,0.056,3.333,0.1\n12,1.1,3.3,3.6\n";
    let sweep = "Frequency (Hz),Gain (dB),Phase (deg)\n1000,10,70\n100000,-10,50\n";
    let margin = |deg: &str| bench(&format!("{HEAD}phase margin >= {deg} °\nfile loop l.csv phase margin\n"), ("l.csv", sweep));
    let over = bench(&spec("0.999", "90.001"), ("t.csv", table));
    assert_eq!((&one(&over, "load").answer, &one(&over, "eff").answer), (&Answer::Crossed, &Answer::Crossed));
    assert_eq!(one(&margin("60.001"), "phase").answer, Answer::Crossed);
    let on = bench(&spec("1", "90"), ("t.csv", table));
    let on_edge = margin("60");
    let wrong: Vec<&Found> = [one(&on, "load"), one(&on, "eff"), one(&on_edge, "phase")].into_iter().filter(|f| f.answer == Answer::Crossed).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn say(line: &[&str]) -> (String, i32) {
    cli(&line.iter().map(|s| (*s).to_string()).collect::<Vec<_>>())
}

// 7. A radio over 100 km. By hand: 20 log(4 pi 1e5 x 2.44e9 / c) = 140.195 dB lost, -133.195 dBm arrive, and the receiver hears
// -173.975 + 60 + 6 + 10 = -97.975 dBm. It is 35.22 dB short, and an agent reads the exit code.
#[test]
fn a_link_that_does_not_reach_does_not_end_as_fine() {
    let (text, code) = say(&["budget", "frequency=2.44GHz", "distance=100km", "sender=10", "gain=0", "other-losses=3", "noise-figure=6", "bandwidth=1MHz", "signal=10", "--json"]);
    let j: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("{text}"));
    let spare = j["outputs"].as_array().unwrap().iter().find(|o| o["key"] == "to-spare").unwrap()["value"].as_f64().unwrap();
    assert!((spare + 35.22).abs() < 0.01, "{spare}");
    assert_ne!(code, 0, "{text}");
}

fn work(id: &str, set: &[(&str, f64)]) -> Vec<Out> {
    let c = Calc::find(id).unwrap();
    let mut v = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
    for (name, x) in set {
        let i = c.fields.iter().position(|f| key(f.name).starts_with(name)).unwrap_or_else(|| panic!("{id} has no {name}"));
        v[i] = *x;
    }
    c.run(&v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn get(o: &[Out], name: &str) -> f64 {
    o.iter().find(|o| o.name.starts_with(name)).unwrap_or_else(|| panic!("no {name} in {o:#?}")).value
}

/// What ngspice prints for `name = ...` after a netlist and its commands.
fn ngspice(net: &str, commands: &str, name: &str) -> f64 {
    let f = Folder::new(&[("a.cir", &format!("qa\n{net}\n.control\n{commands}\n.endc\n.end\n"))]);
    let r = std::process::Command::new("ngspice").arg("-b").arg(f.0.join("a.cir")).output().expect("this test needs ngspice");
    let text = String::from_utf8_lossy(&r.stdout).into_owned();
    let line = text.lines().find(|l| l.trim_start().to_lowercase().strip_prefix(name).is_some_and(|r| r.trim_start().starts_with('=')));
    line.and_then(|l| l.split_once('=')?.1.split_whitespace().next()?.parse().ok()).unwrap_or_else(|| panic!("no {name} in\n{text}\n{}", String::from_utf8_lossy(&r.stderr)))
}

// 8. The calculators and the simulator beside ngspice, each on a circuit that is built from the numbers they give.
#[test]
#[ignore = "needs ngspice"]
fn the_calculators_and_the_simulator_agree_with_ngspice() {
    let mut off = vec![];
    let mut beside = |what: &str, ours: f64, theirs: f64, part: f64| {
        let d = ours / theirs - 1.;
        println!("BESIDE {what}: Voltage {ours:.7e}, ngspice {theirs:.7e}, {:+.4} %", d * 100.);
        if d.is_nan() || d.abs() > part {
            off.push(format!("{what}: {ours} and {theirs}"));
        }
    };
    let size = |net: &str, hz: f64| ngspice(net, &format!("ac lin 1 {hz:e} {hz:e}\nlet z = vm(out)\nprint z"), "z");

    // Row 5: an op amp of one pole with 1 MHz, a gain of 10.
    let o = work("op-amp-stage", &[("gain", 10.), ("gain-bandwidth", 1e6)]);
    let amp = format!("V1 p 0 AC 1\nRg m 0 1k\nRf m out 9k\nE1 a 0 p m 1e6\nRo a b 1k\nCo b 0 {:e}\nE2 out 0 b 0 1", 1. / (2. * PI * 1e3));
    beside("stage at its band, 10 / sqrt 2", 10. / 2f64.sqrt(), size(&amp, get(&o, "Works up to")), 2e-3);

    // Row 6: both circuits, 1 kHz, a gain of 2, at the corner that is 3 dB down.
    let o = work("filter", &[("gain", 2.)]);
    let g = |n: &str| get(&o, n);
    let net = format!("V1 in 0 AC 1\nR1 in x {:e}\nR2 x p {:e}\nC1 x out {:e}\nC2 p 0 {:e}\nRg m 0 {:e}\nRf m out {:e}\nE1 out 0 p m 1e8", g("R1"), g("R2"), g("C1"), g("C2"), g("Rg"), g("Rf"));
    beside("Sallen-Key at its corner", g("Gain with") / 2f64.sqrt(), size(&net, g("Corner with")), 2e-3);
    let o = work("filter", &[("circuit", 2.), ("gain", 2.)]);
    let g = |n: &str| get(&o, n);
    let net = format!("V1 in 0 AC 1\nR1 in x {:e}\nR2 x out {:e}\nR3 x m {:e}\nC1 m out {:e}\nC2 x 0 {:e}\nE1 out 0 0 m 1e8", g("R1"), g("R2"), g("R3"), g("C1"), g("C2"));
    beside("multiple feedback at its corner", g("Gain with") / 2f64.sqrt(), size(&net, g("Corner with")), 5e-3);

    // Row 18: 12 V at 50 Hz, two diodes of 0.9 V, 1 A. A diode of nearly no drop behind the sine less 1.8 V.
    let o = work("mains-supply", &[("capacitor-may", 0.)]);
    let net = format!("B1 s 0 V = abs(16.970563*sin(314.159265*time)) - 1.8\nD1 s out DI\n.model DI D(IS=1e-9 N=0.05)\nC1 out 0 {:e} IC=15\nI1 out 0 1", get(&o, "Bulk"));
    let low = ngspice(&net, "tran 10u 100m 0 10u uic\nmeas tran low min v(out) from=40m to=99m", "low");
    beside("lowest voltage at the bulk capacitor", get(&o, "Peak at") - get(&o, "Ripple with"), low, 5e-3);

    // Row 27: an op amp whose noise is that of a resistor of 1.5 k at 27 degrees, a gain of 10, a pole at 10 kHz.
    let heat = 4. * 1.380_649e-23 * 300.15;
    let o = work("noise", &[("gain", 10.), ("resistance", 1e3), ("resistor-to", 1e3), ("voltage", (heat * 1.5e3f64).sqrt()), ("current", 0.), ("band", 1e4), ("temperature", 27.)]);
    let net = format!("V1 i 0 AC 1\nRs i j 1k\nRn j p 1.5k\nRg m 0 1k\nRf m a 9k\nE1 a 0 p m 1e8\nE2 b 0 a 0 1\nRb b out 1m\nCb out 0 {:e}", 1. / (2. * PI * 1e4 * 1e-3));
    let all = ngspice(&net, "noise v(out) V1 dec 50 1 100meg\nsetplot noise2\nprint onoise_total", "onoise_total");
    beside("noise at the output", get(&o, "Noise at the output"), all, 3e-3);

    // Row 28: a step of 3.3 V in 0.5 ns through 20 ohm into 0.3354 m of 50 ohm with an open end.
    let o = work("termination", &[("rise", 0.5e-9), ("length", 0.3354)]);
    let line = |r: f64| ngspice(&format!("V1 s 0 PULSE(0 3.3 0 0.5n 0.5n 1 2)\nR1 s a {r}\nT1 a 0 out 0 Z0=50 TD={:e}\nR2 out 0 1meg", get(&o, "Delay")), "tran 10p 12n 0 10p\nmeas tran top max v(out)", "top");
    beside("first step at an open end", get(&o, "First step"), line(20.), 5e-3);
    beside("with the resistor that it names", 3.3, line(20. + get(&o, "Resistor at the driver")), 5e-3);

    // Row 85: the capacitors of a rail at both ends of the band.
    let o = work("rail-impedance", &[]);
    let n = get(&o, "Capacitors");
    let net = format!("I1 0 out AC 1\nR1 out a {:e}\nL1 a b {:e}\nC1 b 0 {:e}\nRx out 0 1g", 5e-3 / n, 1e-9 / n, 10e-6 * n);
    beside("rail at 100 kHz", get(&o, "All of them at the low end"), size(&net, 100e3), 1e-3);
    beside("rail at 20 MHz", get(&o, "All of them at the high end"), size(&net, 20e6), 1e-3);

    // The simulator: sums in .param with blanks, and .temp over .options temp, whichever stands first. The sums stand in
    // braces: of two bare ones on a line ngspice 45 to 47 drops the second half without a word (1k + 500 becomes 1k).
    for (first, second) in [(".options temp=25", ".temp 85"), (".temp 85", ".options temp=25")] {
        let net = format!(".param a = {{1k + 500}} b = {{a * 2 - 1k}}\nV1 i 0 3\nR1 i o {{a}} tc1=0.01\nR2 o 0 {{b}}\nD1 o 0 DX\n.model DX D(IS=1e-14)\n{first}\n{second}");
        let c = quarter_spice::Circuit::parse(&format!("t\n{net}\n.op\n"), &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
        let p = quarter_spice::run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"));
        beside(&format!("{first}, {second}"), p[0].get("V(o)").unwrap().values[0], ngspice(&net, "op\nprint v(o)", "v(o)"), 1e-4);
    }
    assert!(off.is_empty(), "{off:#?}");
}
