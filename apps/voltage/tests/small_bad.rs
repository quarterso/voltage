//! A small bad file never hangs Voltage: a drawing cut off in the middle, a table with one enormous line, a KiCad schematic
//! cut in half. Each is read on a thread that has 60 seconds; a file that is refused or read in part is the right ending, a
//! thread that does not end is the mistake. (Audit hunt, 18 December.)

use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Runs `f` on its own thread and fails when it has not ended after `secs`.
fn ends<T: Send + 'static>(what: &str, secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || _ = tx.send(f()));
    rx.recv_timeout(Duration::from_secs(secs)).unwrap_or_else(|_| panic!("{what} did not end in {secs} s"))
}

/// Every place in a text where it can be cut: about `n` of them, on a letter's edge.
fn cuts(text: &str, n: usize) -> Vec<usize> {
    let step = (text.len() / n).max(1);
    (0..text.len()).step_by(step).filter(|i| text.is_char_boundary(*i)).collect()
}

#[test]
fn a_drawing_cut_off_in_the_middle_is_read_or_refused_and_worked_out_without_hanging() {
    for s in voltage::samples::SAMPLES.iter().take(6) {
        let text = String::from_utf8(s.sheet().bytes()).unwrap();
        let id = s.id;
        let cut = cuts(&text, 25);
        ends(&format!("the drawing {id}, cut"), 60, move || {
            for at in cut {
                if let Ok(sheet) = quarter_schematic::Sheet::read(&text.as_bytes()[..at]) {
                    voltage::work::work(&sheet, "cut", None, &AtomicBool::new(false));
                }
            }
        });
    }
}

#[test]
fn a_table_with_one_enormous_line_is_read_or_refused_without_hanging() {
    let big = |head: &str, cell: &str, n: usize| format!("{head}{}", vec![cell; n].join(","));
    let tables = [
        ("a-line-of-numbers.csv", big("Time (s),CH1 (V),", "1.5", 3_000_000)),
        ("a-header-only.csv", big("Time (s),", "CH (V)", 500_000)),
        ("one-quote.csv", format!("Time (s),CH1 (V)\n0,\"{}", "x".repeat(5_000_000))),
        ("no-break.csv", "0,1;".repeat(1_000_000)),
        ("one-row-of-text.tsv", format!("Time\tCH1\n0\t{}\n", "9".repeat(2_000_000))),
    ];
    // Read as a folder of captures, one file in a folder each, so the one that hangs is named.
    for (name, text) in &tables {
        let dir = std::env::temp_dir().join(format!("voltage-small-bad-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
        let at = dir.clone();
        ends(&format!("the folder with {name}"), 30, move || _ = voltage::bench::read(&at));
        std::fs::remove_dir_all(&dir).ok();
    }
    // One enormous line is refused with a sentence, not read as a million channels.
    let wide = voltage::csv::read_table(&"0,1;".repeat(1_000_000));
    assert!(voltage::scope::read(&wide, None).is_err_and(|e| e.message.contains("cells")), "{:?}", voltage::scope::read(&wide, None).map(|c| c.channels.len()));
    for (name, text) in tables {
        ends(name, 60, move || {
            let rows = voltage::csv::read_table(&text);
            _ = voltage::scope::looks_like_capture(&rows);
            _ = voltage::scope::read(&rows, None);
        });
    }
}

#[test]
fn a_kicad_schematic_cut_in_half_is_read_or_refused_without_hanging() {
    let sheet = format!(r#"(kicad_sch (version 20230121) (label "VCC" (at 0 0 0)) {} (wire (pts (xy 0 0) (xy 10 0))) (symbol (property "Reference" "R1" (at 0 0)) (property "Value" "10k" (at 0 0)) (property "Footprint" "R_0402" (at 0 0))))"#, (0..300).map(|i| format!(r#"(symbol (lib_id "Device:R") (at {i} 0 0) (property "Reference" "R{i}" (at 0 0)) (property "Value" "1k" (at 0 0)))"#)).collect::<String>());
    let cut = cuts(&sheet, 60);
    ends("the KiCad schematic, cut", 60, move || {
        for at in cut {
            let part = &sheet[..at];
            _ = voltage::kicad::read(part);
            _ = voltage::wired::read(part, &|_| None);
        }
    });
}
