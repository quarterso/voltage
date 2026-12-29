//! What one board's folder hands to Entropy: every limit as Voltage held it. Entropy reports these verdicts and never works
//! them out again, so each row carries Voltage's own answer and the doubt it was held with.

use std::path::{Path, PathBuf};

use quarter_link::handover::{self, State, Verdict};
use voltage::bench::{bench, limits, read_limits, Answer, Bench};
use voltage::bench_out::{self, UnitId};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Folder {
        let dir = std::env::temp_dir().join(format!("voltage-hand-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        files.iter().for_each(|(n, t)| std::fs::write(dir.join(n), t).unwrap());
        Folder(dir)
    }

    fn bench(&self) -> Bench {
        bench(&self.0, limits(&read_limits(&self.0).unwrap()).unwrap()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// 1 kHz between 0 and 3.3 V, 5 ms long.
fn square() -> String {
    (0..500).map(|i| format!("{:e},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { 3.3 })).fold("Time (s),CH 1 (V)\n".to_string(), |a, l| a + &l)
}

/// How a DS1054Z wrote a square wave: steps of 40 mV, highest 2.94 V.
fn stepped() -> String {
    (0..400).fold("Time (s),CH1 (V)\n".into(), |a, i| a + &format!("{:e},{:.2}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0.02 + 0.04 * f64::from(i % 3) } else { 2.86 + 0.04 * f64::from(i % 3) }))
}

const LIMITS: &str = "# Clock, board 3\nCH1 highest <= 3.4 V\nCH1 frequency 0.99..1.01 kHz\nCH1 duty 48..52 %\nCH1 highest >= 3.35 V\nCH3 mean 1..2 V\n";

fn id() -> UnitId {
    UnitId::default()
}

#[test]
fn every_limit_is_a_row_with_voltages_verdict_value_and_doubt() {
    let sq = square();
    let f = Folder::new("rows", &[("clk.csv", &sq), ("limits.txt", LIMITS)]);
    let b = f.bench();
    let h = bench_out::handover(&b, &f.0, &id()).unwrap();
    assert_eq!(h.rows.len(), b.verdicts.len());
    let json = bench_out::json(&b);
    for (i, v) in b.verdicts.iter().enumerate() {
        let l = &b.limits.all[v.limit];
        let r = h.rows.iter().find(|r| r.why == v.answer.why() && r.low == l.least && r.high == l.most && r.value.map(f64::to_bits) == v.value.map(f64::to_bits)).unwrap_or_else(|| panic!("no row for {}: {:?}", l.text, h.rows));
        let want = match v.answer { Answer::Held => Verdict::Held, Answer::Crossed => Verdict::Crossed, Answer::NotChecked(_) => Verdict::NotChecked };
        assert_eq!((r.verdict, r.doubt.map(f64::to_bits), r.unit.as_str()), (want, v.doubt.map(f64::to_bits), l.unit.as_str()), "{}", l.text);
        // The number is the one Voltage shows in its JSON, to the last bit.
        assert_eq!(r.value, json["limits"][i]["value"].as_f64(), "{}", l.text);
    }
    let by = |q: &str| h.rows.iter().find(|r| r.quantity == q).unwrap();
    assert_eq!((by("frequency").unit.as_str(), by("duty").unit.as_str()), ("Hz", "%"), "values in the units Voltage reports");
    assert!(by("frequency").doubt.is_some_and(|d| d > 0.));
    // The limit names the signal; the row also names the scope's input and the file.
    assert_eq!((by("duty").signal.as_str(), by("duty").channel.as_str(), by("duty").from.as_str()), ("CH1", "CH 1", "clk.csv"));
    // A limit that finds no channel is a row that is not checked, never a missing row.
    let none = by("mean");
    assert!(none.verdict == Verdict::NotChecked && none.why.contains("no CH3") && none.value.is_none(), "{none:?}");
    assert_eq!(h.not_checked(), b.open());
    assert_eq!((h.by.starts_with("Voltage "), h.for_app.as_str(), h.what.as_str()), (true, "Entropy", "measured"));
}

/// The critic's first point: a value one step inside its limit is not checked in Voltage, and must not pass in Entropy.
#[test]
fn a_value_too_close_to_call_stays_not_checked() {
    let st = stepped();
    let f = Folder::new("close", &[("a.csv", &st), ("limits.txt", "CH1 highest <= 3 V\n")]);
    let h = bench_out::handover(&f.bench(), &f.0, &id()).unwrap();
    let r = &h.rows[0];
    assert_eq!((r.verdict, r.value, r.high), (Verdict::NotChecked, Some(2.94), Some(3.)));
    assert!(r.why.contains("Too close to the limit") && r.doubt.is_some_and(|d| d >= 0.06), "{r:?}");
}

#[test]
fn what_was_not_read_is_skipped_and_summed() {
    let sq = square();
    let f = Folder::new("skipped", &[("a.csv", &sq), ("b.csv", "hello\n"), ("scope.png", "a picture"), ("limits.txt", "CH1 highest <= 3.4 V\n")]);
    std::fs::create_dir(f.0.join("old")).unwrap();
    let h = bench_out::handover(&f.bench(), &f.0, &id()).unwrap();
    let paths: Vec<&str> = h.skipped.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(paths, ["b.csv", "old/", "scope.png"]);
    assert!(h.skipped.iter().find(|s| s.path == "scope.png").unwrap().sha256.is_some());
    assert!(h.skipped.iter().find(|s| s.path == "old/").unwrap().sha256.is_none());
    let sources: Vec<&str> = h.sources.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(sources, ["a.csv", "limits.txt"]);
    assert_eq!((h.captures.len(), h.captures[0].samples, h.captures[0].interval.map(|i| (i * 1e5).round())), (1, 500, Some(1.)));
}

#[test]
fn the_unit_is_named_by_its_folder_unless_it_is_given() {
    let sq = square();
    let f = Folder::new("unit", &[("a.csv", &sq), ("limits.txt", "CH1 highest <= 3.4 V\n")]);
    let b = f.bench();
    let h = bench_out::handover(&b, &f.0, &id()).unwrap();
    assert_eq!((h.unit_name.as_deref(), h.serial.as_deref()), (f.0.file_name().unwrap().to_str(), None));
    let given = UnitId { name: Some("board-03".into()), product: None, serial: Some("SN-0003".into()), revision: Some("B".into()), condition: Some("25 C".into()) };
    let h = bench_out::handover(&b, &f.0, &given).unwrap();
    assert_eq!((h.unit_name.as_deref(), h.serial.as_deref(), h.revision.as_deref(), h.condition.as_deref()), (Some("board-03"), Some("SN-0003"), Some("B"), Some("25 C")));
}

/// A limit with `*` asks every channel: each one is its own signal, named by its file and its channel.
#[test]
fn a_limit_for_every_channel_names_each_one() {
    let sq = square();
    let two = sq.replace("CH 1", "CH 2");
    let f = Folder::new("star", &[("a.csv", &sq), ("b.csv", &two), ("limits.txt", "* highest <= 3.4 V\n")]);
    let h = bench_out::handover(&f.bench(), &f.0, &id()).unwrap();
    let signals: Vec<&str> = h.rows.iter().map(|r| r.signal.as_str()).collect();
    assert_eq!(signals, ["a.csv: CH 1", "b.csv: CH 2"]);
}

#[test]
fn twice_gives_the_same_bytes_and_a_changed_capture_is_named_old() {
    let sq = square();
    let f = Folder::new("twice", &[("a.csv", &sq), ("limits.txt", "CH1 highest <= 3.4 V\n")]);
    let (at, wrote) = bench_out::hand_over(&f.bench(), &f.0, &id()).unwrap();
    assert!(wrote && at == f.0.join("measured.quarter.txt"));
    let first = std::fs::read(&at).unwrap();
    // The handover is no capture of the folder, and the second run finds the same facts.
    let b = f.bench();
    assert!(b.others.is_empty(), "{:?}", b.others);
    assert!(!bench_out::hand_over(&b, &f.0, &id()).unwrap().1);
    assert_eq!(std::fs::read(&at).unwrap(), first);
    assert_eq!(handover::read(&at).unwrap().state, State::Fresh);
    std::fs::write(f.0.join("a.csv"), sq.replace(",3.3\n", ",3.31\n")).unwrap();
    let r = handover::read(&at).unwrap();
    assert_eq!((r.state, r.changed.as_slice()), (State::Old, &["a.csv".to_string()][..]));
}

/// Entropy checks the limits again by their sum, so they have to lie beside the captures.
#[test]
fn without_limits_beside_the_captures_nothing_is_handed_over() {
    let sq = square();
    let f = Folder::new("nolimits", &[("a.csv", &sq)]);
    let b = bench(&f.0, limits("CH1 highest <= 3.4 V\n").unwrap()).unwrap();
    assert!(bench_out::handover(&b, &f.0, &id()).unwrap_err().contains("limits.txt"));
    let g = Folder::new("empty-limits", &[("a.csv", &sq), ("limits.txt", "# nothing yet\n")]);
    assert!(bench_out::handover(&g.bench(), &g.0, &id()).unwrap_err().contains("no limits"));
}

#[test]
fn the_command_hands_over_and_says_where() {
    let sq = square();
    let f = Folder::new("command", &[("a.csv", &sq), ("limits.txt", "CH1 highest <= 3.2 V\n")]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bench", f.0.to_str().unwrap(), "--hand-over", "--serial", "SN-7", "--revision", "C", "--condition", "85 C"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("measured.quarter.txt"), "{text}");
    let h = handover::read(&f.0.join("measured.quarter.txt")).unwrap().handover;
    assert_eq!((h.serial.as_deref(), h.revision.as_deref(), h.condition.as_deref(), h.rows[0].verdict), (Some("SN-7"), Some("C"), Some("85 C"), Verdict::Crossed));
}

/// Three boards of one 3.3 V rail, made up, for Entropy and for a person to try: tests/data/units.
#[test]
fn the_three_example_boards_hand_over() {
    let units = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/units");
    for (i, board) in ["board-01", "board-02", "board-03"].iter().enumerate() {
        let to = std::env::temp_dir().join(format!("voltage-hand-example-{i}-{}", std::process::id())).join(board);
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).unwrap();
        for e in std::fs::read_dir(units.join(board)).unwrap().flatten() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
        let b = bench(&to, limits(&read_limits(&to).unwrap()).unwrap()).unwrap();
        let h = bench_out::handover(&b, &to, &UnitId { revision: Some("B".into()), ..UnitId::default() }).unwrap();
        assert_eq!((h.unit_name.as_deref(), h.rows.len()), (Some(*board), 2), "{:?}", h.rows);
        assert!(h.rows.iter().all(|r| r.signal == "CH1" && r.value.is_some()), "{:?}", h.rows);
        std::fs::remove_dir_all(to.parent().unwrap()).ok();
    }
}

/// Five example boards for a person to try the yield: three pass, board-04 runs its rail too high, and on board-05 the
/// capture was saved without its unit, so its limits are not checked. Entropy then shows a yield below 100 % and keeps the doubt.
#[test]
fn the_five_example_boards_give_a_real_yield() {
    let units = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/units");
    let mut said = vec![];
    for board in ["board-01", "board-02", "board-03", "board-04", "board-05"] {
        let to = std::env::temp_dir().join(format!("voltage-hand-five-{}", std::process::id())).join(board);
        let _ = std::fs::remove_dir_all(&to);
        std::fs::create_dir_all(&to).unwrap();
        for e in std::fs::read_dir(units.join(board)).unwrap().flatten() {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
        let b = bench(&to, limits(&read_limits(&to).unwrap()).unwrap()).unwrap();
        let h = bench_out::handover(&b, &to, &UnitId::default()).unwrap();
        let worst = if h.rows.iter().any(|r| r.verdict == Verdict::Crossed) { "crossed" } else if h.not_checked() > 0 { "not checked" } else { "held" };
        said.push((board, worst));
        std::fs::remove_dir_all(to.parent().unwrap()).ok();
    }
    assert_eq!(said, [("board-01", "held"), ("board-02", "held"), ("board-03", "held"), ("board-04", "crossed"), ("board-05", "not checked")]);
}

/// Voltage and Entropy show a measurement by the same name: the list in the handover is Voltage's own.
#[test]
fn the_names_of_the_measurements_are_the_same_in_both_apps() {
    for w in voltage::bench::What::ALL {
        assert_eq!(handover::quantity_name(w.key()), w.name(), "{}", w.key());
    }
}

/// One handover is one board. A folder with the captures of several boards is refused, in words that say what to do.
#[test]
fn a_folder_of_several_boards_is_not_handed_over() {
    let units = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/units");
    let to = std::env::temp_dir().join(format!("voltage-hand-several-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).unwrap();
    // Two boards' captures side by side, named by their board.
    std::fs::copy(units.join("board-01/limits.txt"), to.join("limits.txt")).unwrap();
    std::fs::copy(units.join("board-01/rail.csv"), to.join("board-01_rail.csv")).unwrap();
    std::fs::copy(units.join("board-02/rail.csv"), to.join("board-02_rail.csv")).unwrap();
    let b = bench(&to, limits(&read_limits(&to).unwrap()).unwrap()).unwrap();
    let e = bench_out::handover(&b, &to, &UnitId::default()).unwrap_err();
    assert!(e.contains("2 boards") && e.contains("folder of its own"), "{e}");
    // The folder above the boards, picked by mistake.
    std::fs::remove_dir_all(&to).unwrap();
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(units.join("board-01/limits.txt"), to.join("limits.txt")).unwrap();
    std::fs::copy(units.join("board-01/rail.csv"), to.join("rail.csv")).unwrap();
    std::fs::create_dir_all(to.join("board-02")).unwrap();
    std::fs::copy(units.join("board-02/rail.csv"), to.join("board-02/rail.csv")).unwrap();
    let b = bench(&to, limits(&read_limits(&to).unwrap()).unwrap()).unwrap();
    let e = bench_out::handover(&b, &to, &UnitId::default()).unwrap_err();
    assert!(e.contains("board-02") && e.contains("its own folder"), "{e}");
    std::fs::remove_dir_all(&to).ok();
}

/// The five boards a person finds on the start page are the five of these tests, one folder for each, and a second put
/// leaves what somebody did in them.
#[test]
fn the_five_boards_of_the_start_page_are_one_folder_each() {
    let place = std::env::temp_dir().join(format!("voltage-five-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&place);
    std::fs::create_dir_all(&place).unwrap();
    let f = voltage::boards_sample::put(&place).unwrap();
    let units = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/units");
    for b in ["board-01", "board-02", "board-03", "board-04", "board-05"] {
        for n in ["limits.txt", "rail.csv"] {
            assert_eq!(std::fs::read(f.join(b).join(n)).unwrap(), std::fs::read(units.join(b).join(n)).unwrap(), "{b}/{n}");
        }
    }
    std::fs::write(f.join("board-01/measured.quarter.txt"), "kept").unwrap();
    assert_eq!(voltage::boards_sample::put(&place).unwrap(), f);
    assert_eq!(std::fs::read_to_string(f.join("board-01/measured.quarter.txt")).unwrap(), "kept");
    std::fs::remove_dir_all(&place).ok();
}

/// The parts of a KiCad drawing, read by the small reader in quarter-board, are a parts list as Voltage reads one.
#[test]
fn the_parts_of_a_drawing_are_a_parts_list() {
    let sch = r##"(kicad_sch (version 20231120)
      (symbol (lib_id "Device:D") (dnp yes) (property "Reference" "D1") (property "Value" "1N5817"))
      (symbol (lib_id "Device:R") (property "Reference" "R1") (property "Value" "1k"))
      (symbol (lib_id "Device:C") (property "Reference" "C1") (property "Value" "1n")))"##;
    let d = voltage::kicad::read(sch).unwrap();
    assert_eq!(voltage::bom::read(&d.rows).unwrap().lines.len(), 3);
}

/// What Voltage writes is the shared result record, `quarter result 1`: who the board is (product and serial), the build
/// that measured it, and each row with the requirement its limit names.
#[test]
fn the_hand_over_is_a_result_record_with_serial_and_requirement() {
    let sq = square();
    let f = Folder::new("result", &[("a.csv", &sq), ("limits.txt", "CH1 highest <= 3.4 V [PWR-001]\nCH1 lowest >= -1 V\n")]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bench", f.0.to_str().unwrap(), "--hand-over", "--product", "flight-computer", "--serial", "SN-0003"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
    let text = std::fs::read_to_string(f.0.join("measured.quarter.txt")).unwrap();
    assert!(text.starts_with("quarter result 1\nwhat\tmeasured\nby\tVoltage\t"), "{text}");
    assert!(text.contains("\nproduct\tflight-computer\nserial\tSN-0003\n"), "{text}");
    assert!(text.contains("\ncolumns\titem\tquantity\tplace\tfrom\tverdict\tvalue\tunit\tlow\thigh\tdoubt\tflags\trequirement\twhy\n"), "{text}");
    let rows: Vec<Vec<&str>> = text.lines().filter(|l| l.starts_with("row\t")).map(|l| l.split('\t').collect()).collect();
    let req: Vec<(&str, &str, &str)> = rows.iter().map(|r| (r[2], r[5], r[12])).collect();
    assert_eq!(req, [("highest", "pass", "PWR-001"), ("lowest", "pass", "-")]);
    // Entropy reads it as before.
    let h = handover::read(&f.0.join("measured.quarter.txt")).unwrap().handover;
    assert_eq!((h.product.as_deref(), h.serial.as_deref(), h.rows[0].requirement.as_deref()), (Some("flight-computer"), Some("SN-0003"), Some("PWR-001")));
}

/// setup.txt says SN-1 and the command is told SN-2. Entropy goes by the file and shows such a handover as changed, so the
/// command says it at once.
#[test]
fn the_command_says_when_setup_txt_has_another_serial() {
    let sq = square();
    let f = Folder::new("two-serials", &[("a.csv", &sq), ("limits.txt", "CH1 highest <= 3.4 V\n"), ("setup.txt", "Unit: SN-1\n")]);
    let run = |serial: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["bench", f.0.to_str().unwrap(), "--hand-over", "--serial", serial]).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stdout));
        (String::from_utf8_lossy(&out.stderr).into_owned(), handover::read(&f.0.join("measured.quarter.txt")).unwrap().state)
    };
    let (said, state) = run("SN-2");
    assert!(said.contains("SN-1") && said.contains("SN-2") && state == State::Old, "{said}");
    let (said, state) = run("SN-1");
    assert!(!said.contains("SN-1") && state == State::Fresh, "{said}");
}
