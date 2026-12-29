//! End to end through the Engine trait, on fixtures written at test time.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use quarter_engine::{CompareRequest, Engine, ExitCode};
use voltage::bom::ChangeKind;
use voltage::engine::{Detail, VoltageEngine};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p = std::env::temp_dir().join(format!("voltage-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }

    fn write(&self, name: &str, body: &str) -> String {
        let p = self.0.join(name);
        fs::write(&p, body).unwrap();
        p.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn req(a: String, b: String, key: &[&str]) -> CompareRequest {
    CompareRequest { a, b, key: key.iter().map(|s| s.to_string()).collect(), show_values: true }
}

// A small sensor board, KiCad-style grouped export.
const BOM_A: &str = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"MPN\"\n\
\"C1,C2,C3\",\"100nF\",\"Capacitor_SMD:C_0402_1005Metric\",\"3\",\"GRM155R71C104KA88D\"\n\
\"C4\",\"10uF\",\"Capacitor_SMD:C_0805_2012Metric\",\"1\",\"GRM21BR61C106KE15L\"\n\
\"R1-R2\",\"10k\",\"Resistor_SMD:R_0402_1005Metric\",\"2\",\"RC0402FR-0710KL\"\n\
\"R3\",\"4k7\",\"Resistor_SMD:R_0402_1005Metric\",\"1\",\"RC0402FR-074K7L\"\n\
\"U1\",\"LM358\",\"Package_SO:SOIC-8_3.9x4.9mm_P1.27mm\",\"1\",\"LM358DR\"\n\
\"D1\",\"LED_Green\",\"LED_SMD:LED_0603_1608Metric\",\"1\",\"150060GS75000\"\n";

// Rev B: C3 removed, C5 added, C1 spelled 0.1uF, R3 value change, U1 to TSSOP, D1 part swap.
const BOM_B: &str = "\"Refs\",\"Value\",\"Footprint\",\"Qty\",\"MPN\"\n\
\"C1\",\"0.1uF\",\"Capacitor_SMD:C_0402_1005Metric\",\"1\",\"GRM155R71C104KA88D\"\n\
\"C2,C5\",\"100nF\",\"Capacitor_SMD:C_0402_1005Metric\",\"2\",\"GRM155R71C104KA88D\"\n\
\"C4\",\"10uF\",\"Capacitor_SMD:C_0805_2012Metric\",\"1\",\"GRM21BR61C106KE15L\"\n\
\"R1-R2\",\"10k\",\"Resistor_SMD:R_0402_1005Metric\",\"2\",\"RC0402FR-0710KL\"\n\
\"R3\",\"2k2\",\"Resistor_SMD:R_0402_1005Metric\",\"1\",\"RC0402FR-072K2L\"\n\
\"U1\",\"LM358\",\"Package_SO:TSSOP-8_4.4x3mm_P0.65mm\",\"1\",\"LM358PWR\"\n\
\"D1\",\"LED_Green\",\"LED_SMD:LED_0603_1608Metric\",\"1\",\"LTST-C191KGKT\"\n";

#[test]
fn bom_by_designator() {
    let t = TempDir::new("bom-des");
    let e = VoltageEngine::default();
    let out = e.compare_full(&req(t.write("a.csv", BOM_A), t.write("b.csv", BOM_B), &["designator"]));
    assert_eq!(out.exit, ExitCode::Different);
    let Detail::Bom(d) = out.detail else { panic!("not a BOM compare") };
    assert_eq!(d.added.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["C5"]);
    assert_eq!(d.removed.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["C3"]);
    assert_eq!(d.spelling_only, 1, "C1 100nF -> 0.1uF is the same value");
    let kinds: Vec<(&str, ChangeKind)> = d.changes.iter().map(|c| (c.key.as_str(), c.kind)).collect();
    assert_eq!(
        kinds,
        [
            ("D1", ChangeKind::PartSwap),
            ("R3", ChangeKind::ValueChanged),
            ("R3", ChangeKind::PartSwap),
            ("U1", ChangeKind::FootprintSwap),
            ("U1", ChangeKind::PartSwap),
        ]
    );
    // Part counts: 100nF stays at 3, the old R3 and U1 and D1 parts go, new ones come.
    assert!(d.quantity_changes.iter().all(|q| q.part != "GRM155R71C104KA88D"));
    assert!(d.quantity_changes.iter().any(|q| q.part == "LM358DR" && q.a == 1.0 && q.b == 0.0));
    assert!(d.notes.is_empty());
    assert_eq!(out.report.added.len(), 1);
    assert_eq!(out.report.changed[0]["column"], "part_number");
    assert_eq!(out.report.changed[0]["b"], "LTST-C191KGKT");
}

#[test]
fn bom_by_part_number_altium_style() {
    let a = "Comment,Description,Designator,Footprint,Manufacturer Part Number,Quantity\n\
10k,Resistor,\"R1, R2, R3\",0402,RC0402FR-0710KL,3\n\
100nF,Capacitor,\"C1, C2\",0402,GRM155R71C104KA88D,2\n";
    let b = "Comment,Description,Designator,Footprint,Manufacturer Part Number,Quantity\n\
10k,Resistor,\"R1, R2, R3, R4\",0402,RC0402FR-0710KL,4\n\
100nF,Capacitor,\"C1, C2\",0603,GRM155R71C104KA88D,2\n\
1uF,Capacitor,C3,0402,GRM155R61A105KE15D,1\n";
    let t = TempDir::new("bom-pn");
    let out = VoltageEngine::default().compare_full(&req(t.write("a.csv", a), t.write("b.csv", b), &["part_number"]));
    let Detail::Bom(d) = out.detail else { panic!("not a BOM compare") };
    assert_eq!(d.added.len(), 1);
    assert_eq!(d.count(ChangeKind::QuantityChanged), 1);
    assert_eq!(d.count(ChangeKind::DesignatorsMoved), 1);
    assert_eq!(d.count(ChangeKind::FootprintSwap), 1);
    let q = d.changes.iter().find(|c| c.kind == ChangeKind::QuantityChanged).unwrap();
    assert_eq!((q.key.as_str(), q.a.as_str(), q.b.as_str()), ("RC0402FR-0710KL", "3", "4"));
    assert_eq!(out.report.key, ["part_number"]);
}

#[test]
fn identical_boms_are_fine_through_the_trait() {
    let t = TempDir::new("bom-same");
    let e: Box<dyn Engine> = Box::new(VoltageEngine::default());
    let r = e.compare(&req(t.write("a.csv", BOM_A), t.write("b.csv", BOM_A), &[])).unwrap();
    assert_eq!(r.exit_code(), ExitCode::Fine);
    assert_eq!(r.verdict(), "same");
}

#[test]
fn values_hidden_unless_asked() {
    let t = TempDir::new("bom-hidden");
    let mut r = req(t.write("a.csv", BOM_A), t.write("b.csv", BOM_B), &[]);
    r.show_values = false;
    let out = VoltageEngine::default().compare_full(&r);
    assert!(out.report.changed.iter().all(|c| c.get("a").is_none() && c.get("b").is_none()));
}

#[test]
fn duplicate_designator_refused_with_code_2() {
    let t = TempDir::new("bom-dup");
    let a = t.write("a.csv", "Reference,Value\nR1,10k\n\"R1,R2\",4k7\n");
    let out = VoltageEngine::default().compare_full(&req(a.clone(), a, &[]));
    assert_eq!(out.exit, ExitCode::Error);
    assert_eq!(out.report.error.unwrap().kind, "duplicate_key");
}

/// A Keysight-style capture: 1 kHz sine on channel 1, a 3.3 V rail with ripple on 2.
fn capture(n: usize, dt: f64, glitch_at: Option<usize>, rail_offset: f64) -> String {
    let mut s = String::from("x-axis,1,2\nsecond,Volt,Volt\n");
    for i in 0..n {
        let t = i as f64 * dt;
        let mut ch1 = (2.0 * std::f64::consts::PI * 1000.0 * t).sin();
        if glitch_at == Some(i) {
            ch1 += 0.8;
        }
        let ch2 = 3.3 + rail_offset + 0.01 * (2.0 * std::f64::consts::PI * 100_000.0 * t).sin();
        s.push_str(&format!("{t:.9e},{ch1:.6},{ch2:.6}\n"));
    }
    s
}

#[test]
fn scope_finds_the_glitch_and_its_time() {
    let t = TempDir::new("scope-glitch");
    let mut e = VoltageEngine::default();
    e.tolerance.abs = 0.05;
    let out = e.compare_full(&req(t.write("a.csv", &capture(2000, 1e-6, None, 0.0)), t.write("b.csv", &capture(2000, 1e-6, Some(500), 0.0)), &[]));
    assert_eq!(out.exit, ExitCode::Different);
    let Detail::Scope(d) = out.detail else { panic!("not a scope compare") };
    assert_eq!(d.alignment, "index");
    let ch1 = d.channels.iter().find(|c| c.name == "1").unwrap();
    assert!(ch1.exceeds);
    assert!((ch1.max_abs_diff - 0.8).abs() < 1e-6, "{}", ch1.max_abs_diff);
    assert!((ch1.at_time - 500e-6).abs() < 1e-12, "{}", ch1.at_time);
    assert_eq!(ch1.unit.as_deref(), Some("Volt"));
    let ch2 = d.channels.iter().find(|c| c.name == "2").unwrap();
    assert!(!ch2.exceeds);
    assert!((ch2.a.mean - 3.3).abs() < 1e-3);
    assert_eq!(out.report.changed.len(), 1);
    assert_eq!(out.report.changed[0]["key"][0], "1");
}

#[test]
fn scope_rail_shift_within_and_beyond_tolerance() {
    let t = TempDir::new("scope-rail");
    let a = t.write("a.csv", &capture(500, 2e-6, None, 0.0));
    let b = t.write("b.csv", &capture(500, 2e-6, None, 0.03));
    let mut e = VoltageEngine::default();
    e.tolerance.abs = 0.05;
    assert_eq!(e.compare_full(&req(a.clone(), b.clone(), &[])).exit, ExitCode::Fine);
    e.tolerance.per_channel.insert("2".into(), 0.01);
    let out = e.compare_full(&req(a, b, &[]));
    assert_eq!(out.exit, ExitCode::Different);
    let Detail::Scope(d) = out.detail else { panic!() };
    let ch2 = d.channels.iter().find(|c| c.name == "2").unwrap();
    assert!(ch2.exceeds && (ch2.b.mean - ch2.a.mean - 0.03).abs() < 1e-3);
}

#[test]
fn scope_different_rates_are_interpolated_and_edges_not_checked() {
    let t = TempDir::new("scope-rate");
    // B samples twice as often but stops early: A's tail is outside B's range.
    let a = t.write("a.csv", &capture(1000, 2e-6, None, 0.0));
    let b = t.write("b.csv", &capture(1500, 1e-6, None, 0.0));
    let mut e = VoltageEngine::default();
    e.tolerance.abs = 0.01;
    let out = e.compare_full(&req(a, b, &[]));
    let Detail::Scope(d) = &out.detail else { panic!() };
    assert_eq!(d.alignment, "interpolated");
    assert!(d.channels.iter().all(|c| c.max_abs_diff < 0.01), "{:?}", d.channels);
    assert!(!d.not_checked.is_empty());
    // Stats differ (B covers less of the sine), so this run differs; the gap is noted either way.
    assert!(matches!(out.exit, ExitCode::Different | ExitCode::Unchecked));
}

#[test]
fn scope_unreadable_samples_give_code_5() {
    let t = TempDir::new("scope-5");
    let a = "Time,CH1\n0,1.0\n1e-3,1.0\n2e-3,1.0\n3e-3,1.0\n";
    let b = "Time,CH1\n0,1.0\n1e-3,9.9E+37\n2e-3,1.0\n3e-3,1.0\n";
    let out = VoltageEngine::default().compare_full(&req(t.write("a.csv", a), t.write("b.csv", b), &[]));
    assert_eq!(out.exit, ExitCode::Unchecked);
    assert_eq!(out.report.exit_code(), ExitCode::Fine);
}

#[test]
fn scope_channel_added_and_removed() {
    let t = TempDir::new("scope-ch");
    let a = "Time,CH1,CH2\n0,1,2\n1,1,2\n";
    let b = "Time,CH1,CH3\n0,1,5\n1,1,5\n";
    let out = VoltageEngine::default().compare_full(&req(t.write("a.csv", a), t.write("b.csv", b), &[]));
    assert_eq!(out.exit, ExitCode::Different);
    assert_eq!(out.report.added[0]["key"][0], "CH3");
    assert_eq!(out.report.removed[0]["key"][0], "CH2");
}

#[test]
fn neither_bom_nor_capture_is_refused_without_fallback() {
    let t = TempDir::new("neither");
    let a = t.write("a.txt", "hello\nworld\n");
    let out = VoltageEngine::default().compare_full(&req(a.clone(), a, &[]));
    assert_eq!(out.exit, ExitCode::Error);
    assert_eq!(out.report.error.unwrap().kind, "unsupported_format");
}

#[test]
fn cli_prints_json_and_exits_with_the_engine_code() {
    let t = TempDir::new("cli");
    let (a, b) = (t.write("a.csv", BOM_A), t.write("b.csv", BOM_B));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["compare", &a, &b]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["key"][0], "designator");
    assert_eq!(report["added"][0]["key"][0], "C5");
    let same = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["compare", &a, &a, "--text"]).output().unwrap();
    assert_eq!(same.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&same.stdout).starts_with("same"));
}

/// Audit A12: two BOMs that differ only in a column that is not compared were "the same". They are Not checked.
#[test]
fn boms_that_differ_in_a_column_that_is_not_compared_are_not_called_the_same() {
    let t = TempDir::new("bom-unknown-col");
    let e = VoltageEngine::default();
    let out = e.compare_full(&req(t.write("a.csv", "Reference,Value,Supplier\nR1,10k,Mouser\n"), t.write("b.csv", "Reference,Value,Supplier\nR1,10k,Farnell\n"), &[]));
    assert_eq!(out.exit, ExitCode::Unchecked);
    let Detail::Bom(d) = out.detail else { panic!("not a BOM compare") };
    assert!(d.not_checked.iter().any(|n| n.contains("Supplier")), "{:?}", d.not_checked);
}

/// The maker is compared. With the column on one side only it is not, and that is said.
#[test]
fn boms_that_differ_in_the_manufacturer_are_different() {
    let t = TempDir::new("bom-maker");
    let e = VoltageEngine::default();
    let out = e.compare_full(&req(t.write("a.csv", "Reference,Value,Manufacturer\nR1,10k,Yageo\n"), t.write("b.csv", "Reference,Value,Mfr\nR1,10k,Vishay\n"), &[]));
    assert_eq!(out.exit, ExitCode::Different);
    assert_eq!(out.report.changed[0]["column"], "manufacturer");
    let out = e.compare_full(&req(t.write("c.csv", "Reference,Value,Manufacturer\nR1,10k,Yageo\n"), t.write("d.csv", "Reference,Value\nR1,10k\n"), &[]));
    assert_eq!(out.exit, ExitCode::Unchecked);
    let Detail::Bom(d) = out.detail else { panic!("not a BOM compare") };
    assert!(d.not_checked.iter().any(|n| n.contains("Manufacturer")), "{:?}", d.not_checked);
}

/// b.csv goes on for two seconds after a.csv ends. The mean and RMS of all of b are within 0.1 V of those of a, and the two
/// samples after the end of a were held against nothing.
#[test]
fn samples_of_the_second_capture_outside_the_first_are_not_checked() {
    let t = TempDir::new("b-longer");
    let a = "Time (s),CH1 (V)\n0,1\n1,2\n2,1\n";
    let mut e = VoltageEngine::default();
    e.tolerance.abs = 0.1;
    let out = e.compare_full(&req(t.write("a.csv", a), t.write("b.csv", &format!("{a}3,2\n4,1\n")), &[]));
    let Detail::Scope(d) = &out.detail else { panic!("{:?}", out.report) };
    assert_eq!(d.not_checked, ["2 samples of file b fall outside file a's time range"]);
    assert_eq!(out.exit, ExitCode::Unchecked);
}

#[test]
fn a_parts_list_of_semicolons_with_lists_of_parts_is_read() {
    let t = TempDir::new("semi-bom");
    let list = |r: &str| format!("Reference;Value;Footprint;Qty\nR1, R2, R3, R4, R5, R6;{r};0603;6\nC1, C2, C3, C4, C5, C6, C7;100nF;0402;7\n");
    let out = VoltageEngine::default().compare_full(&req(t.write("a.csv", &list("10k")), t.write("b.csv", &list("4k7")), &[]));
    let Detail::Bom(d) = &out.detail else { panic!("{:?}", out.report) };
    assert_eq!((d.count(ChangeKind::ValueChanged), d.unchanged, d.not_checked.len()), (6, 7, 0), "{d:?}");
}

/// A header and no part in both files, as an export with a wrong filter gives, was "same" and exit 0. One part in both is the same.
#[test]
fn two_parts_lists_without_a_part_are_not_the_same() {
    let t = TempDir::new("bom-empty");
    let (none, one) = ("Reference,Value,Footprint\n", "Reference,Value,Footprint\nR1,10k,0603\n");
    let mut e = VoltageEngine::default();
    e.kind = Some(voltage::engine::Kind::Bom);
    let of = |a: &str, b: &str| e.compare_full(&req(t.write("a.csv", a), t.write("b.csv", b), &[])).exit;
    assert_eq!((of(none, none), of(one, one), of(none, one)), (ExitCode::Unchecked, ExitCode::Fine, ExitCode::Different));
}

/// 3.3 without a unit is 3.3 V or 3.3 mV. Beside a channel in V the same numbers were "same", exit 0. The words and the JSON say what
/// the exit code says.
#[test]
fn a_channel_that_lost_its_unit_is_not_the_same() {
    let t = TempDir::new("no-unit");
    let of = |head: &str| (0..40).fold(format!("Time (s),{head}\n"), |s, i| s + &format!("{:e},3.3\n", f64::from(i) * 1e-6));
    let (volts, word, bare) = (t.write("a.csv", &of("CH1 (V)")), t.write("b.csv", &of("CH1 (volts)")), t.write("c.csv", &of("CH1")));
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).arg("compare").args(args).output().unwrap();
        (out.status.code().unwrap(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    assert_eq!((run(&[volts.as_str(), word.as_str()]).0, run(&[bare.as_str(), bare.as_str()]).0), (0, 0));
    let (code, said) = run(&[volts.as_str(), bare.as_str(), "--text"]);
    assert!(code == 5 && said.starts_with("not checked") && said.contains("CH1: V in file a and no unit in file b"), "{code} {said}");
    let (code, said) = run(&[volts.as_str(), bare.as_str()]);
    let j: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(code == 5 && j["exit_code"] == 5 && j["not_checked"][0].as_str().unwrap().contains("no unit") && j["verdict"].as_str().unwrap().starts_with("not checked"), "{code} {said}");
}
