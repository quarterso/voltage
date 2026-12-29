//! .noise, .four and .tf from a drawing, as the window and the `voltage run` command see them: the plots in the answer,
//! the report of the window, and the words of the command.

use std::process::Command;
use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Placed, Sheet};
use voltage::work::{work, Answer};

fn circuit(parts: &[(&str, &str, &str, &[&str])], command: &str) -> (Sheet, Answer) {
    let mut s = Sheet::default();
    for (k, (sym, name, value, nets)) in parts.iter().enumerate() {
        let p = Placed::new(sym, (k as i32 * 320, 0), Default::default(), name, value);
        s.items.extend(p.pins().into_iter().zip(*nets).map(|(q, n)| Item::Flag(q, (*n).into())));
        s.items.push(Item::Part(p));
    }
    s.items.push(Item::Text { at: (0, 400), text: command.into(), command: true, look: "Left 2".into() });
    let a = work(&s, "noise", None, &AtomicBool::new(false));
    assert!(a.faults.is_empty(), "{:?}", a.faults);
    (s, a)
}

const DIVIDER: &[(&str, &str, &str, &[&str])] = &[("voltage", "V1", "DC 1 AC 1", &["in", "0"]), ("res", "R1", "10k", &["in", "out"]), ("res", "R2", "30k", &["out", "0"])];

#[test]
fn a_drawing_with_noise_and_tf_lines_gives_their_plots() {
    let (_, a) = circuit(DIVIDER, ".noise V(out) V1 dec 10 1 1meg\n.tf V(out) V1");
    let titles: Vec<&str> = a.plots.iter().map(|p| p.title).collect();
    assert_eq!(titles, ["Operating point", "Noise", "Noise totals", "Transfer function"]);
    // 4kT (10k || 30k) at 300.15 K.
    let n = a.plots.iter().find(|p| p.title == "Noise").unwrap().get("onoise").unwrap().values[0];
    assert!((n / (4. * 1.380649e-23 * 300.15 * 7.5e3f64).sqrt() - 1.).abs() < 1e-6, "{n}");
    let t = a.plots.iter().find(|p| p.title == "Transfer function").unwrap();
    assert!((t.series[0].values[0] - 0.75).abs() < 1e-9 && (t.series[1].values[0] - 40e3).abs() < 1e-6 && (t.series[2].values[0] - 7.5e3).abs() < 1e-6);
    // Nothing said that it was not worked out.
    assert!(a.doubts.iter().all(|d| !d.text.contains("not worked out yet")), "{:?}", a.doubts);
}

#[test]
fn the_words_of_the_run_command_have_the_numbers() {
    let dir = std::env::temp_dir().join(format!("voltage-noise-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (s, _) = circuit(DIVIDER, ".noise V(out) V1 dec 10 1 1meg\n.tf V(out) V1");
    let file = dir.join("divider.asc");
    std::fs::write(&file, s.bytes()).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["run", file.to_str().unwrap()]).output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(o.status.success(), "{text} {}", String::from_utf8_lossy(&o.stderr));
    for want in ["Noise, 61 points", "onoise_total", "V(out)/V1 = 750", "Rin(V1) = 40.0 k", "Rout(V(out)) = 7.50 k"] {
        assert!(text.contains(want), "no {want:?} in\n{text}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn four_from_a_drawing_has_its_harmonics_and_thd() {
    let (_, a) = circuit(&[("voltage", "V1", "SIN(0 1 1k)", &["out", "0"]), ("res", "R1", "1k", &["out", "0"])], ".tran 1u 10m 0 1u\n.four 1k V(out)");
    let totals = a.plots.iter().find(|p| p.title == "Fourier totals").unwrap();
    assert!(totals.get("THD(V(out))").unwrap().values[0] < 1e-3);
    let words = voltage::run_says::results_text(&a);
    assert!(words.contains("V(out) harmonic 1:") && words.contains("THD(V(out)) ="), "{words}");
}

/// Writes the drawings of the example folder of a build (with NOISE_EXAMPLES_DIR set), each worked out first: a drawing that
/// does not run is not handed out.
#[test]
fn write_examples() {
    let Some(dir) = std::env::var_os("NOISE_EXAMPLES_DIR") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let rc: &[(&str, &str, &str, &[&str])] = &[("voltage", "V1", "DC 0 AC 1", &["in", "0"]), ("res", "R1", "1k", &["in", "out"]), ("cap", "C1", "1u", &["out", "0"])];
    let rlc: &[(&str, &str, &str, &[&str])] = &[("voltage", "V1", "DC 0 AC 1", &["in", "0"]), ("res", "R1", "10k", &["in", "out"]), ("ind", "L1", "1m", &["out", "0"]), ("cap", "C1", "10n", &["out", "0"])];
    let tone = |wave: &'static str| -> Vec<(&'static str, &'static str, &'static str, &'static [&'static str])> { vec![("voltage", "V1", wave, &["in", "0"][..]), ("res", "R1", "1k", &["in", "out"][..]), ("cap", "C1", "159.154943n", &["out", "0"][..])] };
    let one: [(&str, &[(&str, &str, &str, &[&str])], &str); 3] = [
        ("noise-rc", rc, ".noise V(out) V1 dec 10 1 1meg\n.tf V(out) V1"),
        ("noise-divider-and-tf", DIVIDER, ".noise V(out) V1 dec 10 1 1meg\n.tf V(out) V1"),
        ("noise-parallel-rlc", rlc, ".noise V(out) V1 dec 20 100 1meg"),
    ];
    for (name, parts, command) in one {
        let (s, _) = circuit(parts, command);
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.asc")), s.bytes()).unwrap();
    }
    for (name, wave) in [("four-filtered-sine", "SIN(0 1 1k)"), ("four-square-wave", "PULSE(-1 1 0 1n 1n 0.4999995m 1m)"), ("four-triangle-wave", "PULSE(-1 1 0 0.4999m 0.4999m 0.2u 1m)")] {
        let (s, a) = circuit(&tone(wave), ".tran 1u 30m 0 1u\n.four 1k V(out)");
        assert!(a.plots.iter().any(|p| p.title == "Fourier"), "{name}");
        std::fs::write(std::path::Path::new(&dir).join(format!("{name}.asc")), s.bytes()).unwrap();
    }
}
