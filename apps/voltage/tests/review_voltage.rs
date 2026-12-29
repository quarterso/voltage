//! Adversarial review of the Voltage work of 20 December 2026 (noise-thd, vendor-models, annotate, scope-files-2).
//! Each test here failed when it was written. Each says the physics or the file layout it holds the code to, and the one
//! line of code that breaks it. None of them is a fix.

use std::sync::atomic::AtomicBool;

use quarter_board::Doc;
use quarter_spice::{Circuit, Plot, run};
use voltage::isf;

fn plots(text: &str) -> Vec<Plot> {
    let c = Circuit::parse(text, &|_| None).unwrap_or_else(|f| panic!("{f:#?}"));
    run(&c, &AtomicBool::new(false)).unwrap_or_else(|f| panic!("{f:#?}"))
}

/// A Tektronix header that says NR_PT is 1e19 two-byte points. Malformed input must be an error, not a panic.
/// Cause: isf.rs `len != n * width` multiplies a count taken from the file without a check, so it overflows.
#[test]
fn isf_huge_nr_pt_is_an_error_not_a_panic() {
    let mut bytes = b":WFMPRE:BYT_NR 2;BIT_NR 16;ENCDG BIN;BN_FMT RI;BYT_OR MSB;NR_PT 1e19;PT_FMT Y;XUNIT \"s\";XINCR 1e-5;XZERO 0;PT_OFF 0;YUNIT \"V\";YMULT 1;YOFF 0;YZERO 0;:CURVE #14".to_vec();
    bytes.extend([0u8, 1, 0, 2]);
    let r = std::panic::catch_unwind(|| isf::read(&bytes));
    assert!(matches!(r, Ok(Err(_))), "a header with NR_PT 1e19 must be refused with a reason, it panicked or was read");
}

/// PT_FMT ENV means the curve is min/max pairs (envelope mode), not one sample a point. Reading it as Y gives a wrong
/// waveform: it must be Not checked. Cause: isf.rs never reads PT_FMT.
#[test]
fn isf_envelope_point_format_is_not_read_as_samples() {
    let raw: Vec<i32> = (0..100).map(|i| if i % 2 == 0 { -100 } else { 100 }).collect();
    let good = isf::write("CH1", 1e-5, 0., 1e-3, 0., 0., 2, true, &raw);
    let head_len = good.windows(5).position(|w| w == b"CURVE").unwrap();
    let head = String::from_utf8_lossy(&good[..head_len]).into_owned();
    assert!(head.contains("PT_FMT Y;"), "the writer changed");
    assert!(isf::read(&good).is_ok(), "the Y file itself must read");
    let mut out = head.replacen("PT_FMT Y;", "PT_FMT ENV;", 1).into_bytes();
    out.extend(&good[head_len..]);
    assert!(isf::read(&out).is_err(), "an envelope (PT_FMT ENV) curve was read as plain samples");
}

/// .noise of a MOSFET whose model has KF: SPICE adds flicker noise KF*Id^AF/(f*Cox*L^2). At 1 Hz, with KF=1e-24, Id about
/// 2 mA, TOX 100 nm and L 1 um, that is about 6e-12 A^2/Hz against about 2e-23 A^2/Hz of channel thermal noise.
/// Cause: sim/noise.rs `noisy()` for Kind::M adds only thermal noise and never reads m.kf, and no note says so.
#[test]
fn mosfet_flicker_noise_is_counted_or_said() {
    let base = "NMOS with flicker\nVdd d 0 5\nV1 g 0 DC 3 AC 1\nRd d out 1k\nM1 out g 0 0 N W=10u L=1u\n";
    let quiet = format!("{base}.model N NMOS(Vto=1 Kp=100u Tox=100n)\n.noise V(out) V1 dec 10 1 1meg\n");
    let loud = format!("{base}.model N NMOS(Vto=1 Kp=100u Tox=100n Kf=1e-24 Af=1)\n.noise V(out) V1 dec 10 1 1meg\n");
    let at_1hz = |t: &str| {
        let p = plots(t);
        let n = p.iter().find(|p| p.title == "Noise").unwrap();
        n.get("onoise").unwrap().values[0]
    };
    let c = Circuit::parse(&loud, &|_| None).unwrap();
    let said = c.notes.iter().any(|f| f.message.to_lowercase().contains("flicker") || f.message.to_lowercase().contains("kf"));
    let (q, l) = (at_1hz(&quiet), at_1hz(&loud));
    assert!(said || l > 2. * q, "KF=1e-24 changed nothing at 1 Hz ({q:e} vs {l:e} V/sqrt(Hz)) and no note says it is left out");
}

/// A model parameter in braces with brackets inside: Is={1n*(1+1)} is 2 nA, the same diode as Is=2n.
/// Cause: netlist.rs gather `.model` does `l.text.replace(['(', ')'], " ")`, so the formula becomes {1n* 1+1 } = 1 A,
/// silently. The same happens to every `.func` call in a .model line, as expand() writes it out with brackets.
#[test]
fn model_formula_with_brackets_keeps_its_brackets() {
    let circuit = |is: &str| format!("diode on a resistor\nV1 in 0 1\nR1 in a 1k\nD1 a 0 DX\n.model DX D(Is={is})\n.op\n");
    let va = |t: &str| {
        let p = plots(t);
        p[0].get("V(a)").unwrap().values[0]
    };
    let (plain, formula) = (va(&circuit("2n")), va(&circuit("{1n*(1+1)}")));
    assert!((plain - formula).abs() < 1e-6, "Is=2n gives V(a) {plain} V, Is={{1n*(1+1)}} gives {formula} V");
}

/// Annotate: an existing R18446744073709551615 and one R?. The next number does not exist; that must be refused, not
/// panic in a debug build or wrap to R0 in a release one. Cause: crates/board/src/annotate.rs `*n += 1` on u64.
#[test]
fn annotate_next_number_after_u64_max_does_not_panic_or_wrap() {
    let mut d = Doc::new();
    d.say("place R at 25.4,25.4 reference R18446744073709551615").unwrap();
    d.say("place R at 50.8,25.4 reference R?").unwrap();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| quarter_board::annotate::plan(&[d], &["a.kicad_sch".to_string()], false)));
    let Ok(p) = r else { panic!("annotate panicked on a reference taken from the file") };
    assert!(!p.changes.iter().any(|c| c.to == "R0"), "R? was numbered R0");
}
