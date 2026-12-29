//! `voltage gerber-check`, through the real program, on the example folder and on the same folder with one thing wrong. The files
//! were written by hand, so by hand: the tracks at y 5 and y 5.45 are 0.25 mm wide and leave 0.45 - 0.25 = 0.2 mm at y 5.225; the
//! small holes of 0.3 mm are 1 mm apart and leave 0.7 mm; their pads of 0.6 mm leave 0.4 mm on the bottom.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A copy of the example: `files` and `house.csv`.
fn example() -> Dir {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = Dir(std::env::temp_dir().join(format!("voltage-gerber-check-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(d.0.join("files")).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/gerber-check");
    std::fs::copy(from.join("house.csv"), d.0.join("house.csv")).unwrap();
    for e in std::fs::read_dir(from.join("files")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), d.0.join("files").join(e.file_name())).unwrap();
    }
    d
}

fn run(d: &Dir, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("gerber-check").args(args).current_dir(&d.0).output().expect("run voltage");
    (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// Changes one file, and holds the folder against the numbers of the house.
fn with(name: &str, change: impl Fn(String) -> String, more: &[&str]) -> (i32, String) {
    let d = example();
    let p = d.0.join("files").join(name);
    let now = std::fs::read_to_string(&p).unwrap();
    let new = change(now.clone());
    assert!(new != now, "{name} was not changed");
    std::fs::write(&p, new).unwrap();
    run(&d, &[&["files", "house.csv"][..], more].concat())
}

const TOP: &str = "blinker-F_Cu.gbr";
const HOLES: &str = "blinker-PTH.drl";

#[test]
fn a_good_folder_passes_and_says_its_sizes() {
    let d = example();
    let (code, said) = run(&d, &["files", "house.csv"]);
    assert!(code == 0 && said.contains("All 11 checks passed"), "{code} {said}");
    for is in ["6 Gerber files and 2 drill files", "2 copper layers", "30 mm x 20 mm, 1 line closed", "blinker-F_Cu.gbr narrowest drawn track: 0.25 mm", "blinker-F_Cu.gbr narrowest gap: 0.2 mm", "y 5.225 mm", "blinker-B_Cu.gbr narrowest drawn track: no line is drawn, 1 filled areas nowhere narrower than the limit", "blinker-B_Cu.gbr narrowest gap: 0.4 mm", "smallest drill: 0.3 mm", "least wall between two holes: 0.7 mm", "8 holes and 0 slots"] {
        assert!(said.contains(is), "{is}: {said}");
    }
    // The same as typed numbers, each just as large as what is there: on the limit is allowed.
    let on = ["files", "--track", "0.25", "--gap", "0.2", "--drill", "0.3", "--wall", "0.7", "--drill-max", "3.2", "--layers", "2"];
    let (code, said) = run(&d, &on);
    assert!(code == 0 && said.contains("All 12 checks passed"), "{code} {said}");
    // A page and a table, with the sum of each file that was checked.
    let (code, said) = run(&d, &["files", "house.csv", "--json", "--to", "page.html", "--to", "table.xlsx"]);
    let json: serde_json::Value = serde_json::from_str(&said).unwrap();
    assert!(code == 0 && json["exit_code"] == 0 && json["rows"].as_array().unwrap().len() == 11, "{said}");
    let page = std::fs::read_to_string(d.0.join("page.html")).unwrap();
    assert!(page.contains(&quarter_report::sha256(&std::fs::read(d.0.join("files").join(TOP)).unwrap())) && d.0.join("table.xlsx").exists());
}

#[test]
fn each_number_just_over_its_limit_fails() {
    let d = example();
    let good = [("--track", "0.25"), ("--gap", "0.2"), ("--drill", "0.3"), ("--wall", "0.7"), ("--drill-max", "3.2")];
    for (k, (option, value, says)) in [("--track", "0.251", "[FAIL]        blinker-F_Cu.gbr narrowest drawn track: 0.25 mm"), ("--gap", "0.201", "[FAIL]        blinker-F_Cu.gbr narrowest gap: 0.2 mm"), ("--drill", "0.301", "[FAIL]        Holes smallest drill: 0.3 mm"), ("--wall", "0.701", "[FAIL]        Holes least wall between two holes: 0.7 mm"), ("--drill-max", "3.199", "[FAIL]        Holes largest drill: 3.2 mm")].into_iter().enumerate() {
        let mut args = vec!["files"];
        good.iter().enumerate().filter(|(i, _)| *i != k).for_each(|(_, g)| args.extend([g.0, g.1]));
        args.extend([option, value]);
        let (code, said) = run(&d, &args);
        assert!(code == 3 && said.contains(says) && said.matches("[FAIL]").count() == 1, "{option}: {code} {said}");
    }
}

#[test]
fn a_limit_that_is_not_given_is_not_checked() {
    let d = example();
    let (code, said) = run(&d, &["files"]);
    assert!(code == 5 && said.matches("No limit is given").count() == 6 && !said.contains("[FAIL]"), "{code} {said}");
    let (code, said) = run(&d, &["files", "--track", "0.15", "--gap", "0.15", "--drill", "0.3"]);
    assert!(code == 5 && said.matches("[not checked]").count() == 1 && said.contains("add --wall MM"), "{code} {said}");
}

#[test]
fn what_is_not_exact_or_not_whole_is_not_checked() {
    let end = |more: &'static str| move |s: String| s.replace("M02*", &format!("{more}M02*"));
    // Clear shapes, copies, a word that is not known, and a file without its end.
    for (more, why) in [("%LPC*%\nX15000000Y5000000D03*\n", "clear shapes"), ("%SRX2Y1I5.0J0*%\nX15000000Y8000000D03*\n%SR*%\n", "step and repeat"), ("%QQ1*%\n", "a command this reader does not know")] {
        let (code, said) = with(TOP, end(more), &[]);
        assert!(code == 5 && said.contains(why) && !said.contains("[FAIL]"), "{more}: {code} {said}");
    }
    let (code, said) = with(TOP, |s| s.replace("M02*\n", ""), &[]);
    assert!(code == 5 && said.contains("it may have been cut off"), "{code} {said}");
    let (code, said) = with(TOP, |s| s[..s.len() / 2].to_string(), &[]);
    assert!(code == 5, "{code} {said}");
    // Drill files: cut off, without the digits of its numbers, with a line that is not known.
    let (code, said) = with(HOLES, |s| s.replace("M30\n", ""), &[]);
    assert!(code == 5 && said.contains("[not checked] Holes smallest drill"), "{code} {said}");
    let (code, said) = with(HOLES, |s| s.replace("X12.000Y10.000", "X012000Y010000").replace("METRIC", "METRIC,TZ"), &[]);
    assert!(code == 5 && said.contains("how many digits") && said.contains("[PASS]        Holes smallest drill"), "{code} {said}");
    let (code, said) = with(HOLES, |s| s.replace("X12.000Y10.000", "N1X12.000Y10.000"), &[]);
    assert!(code == 5 && said.contains("a line this reader does not know"), "{code} {said}");
    // Not a board file at all, by the name of one.
    let (code, said) = with("blinker-B_Mask.gbr", |_| "hello\n".into(), &[]);
    assert!(code == 5 && said.contains("blinker-B_Mask.gbr has the name of a board file"), "{code} {said}");
}

/// The same folder with the names that Altium gives, without attributes, and the drill drawing, drill guide and second mechanical
/// layer that it writes beside them.
#[test]
fn a_folder_with_drawings_beside_the_layers_passes() {
    let d = example();
    let files = d.0.join("files");
    let bare = |name: &str| -> String { std::fs::read_to_string(files.join(name)).unwrap().lines().filter(|l| !l.starts_with("%TF")).map(|l| format!("{l}\n")).collect() };
    for (old, new) in [(TOP, "b.GTL"), ("blinker-B_Cu.gbr", "b.GBL"), ("blinker-F_Mask.gbr", "b.GTS"), ("blinker-B_Mask.gbr", "b.GBS"), ("blinker-F_Silkscreen.gbr", "b.GTO"), ("blinker-Edge_Cuts.gbr", "b.GKO")] {
        let text = bare(old);
        if new == "b.GTO" {
            ["b.GD1", "b.GG1", "b.GM2"].iter().for_each(|n| std::fs::write(files.join(n), &text).unwrap());
        }
        std::fs::remove_file(files.join(old)).unwrap();
        std::fs::write(files.join(new), text).unwrap();
    }
    let (code, said) = run(&d, &["files", "house.csv", "--layers", "2"]);
    assert!(code == 0 && said.contains("All 11 checks passed") && said.contains("note          b.GD1 is a drawing or a mechanical layer by its name"), "{code} {said}");
    std::fs::remove_file(files.join("b.GKO")).unwrap();
    let (code, said) = run(&d, &["files", "house.csv", "--layers", "2"]);
    assert!(code == 5 && said.contains("If it is on b.GM2"), "{code} {said}");
}

/// Tracks as filled areas on the bottom, while the top has drawn lines: 0.05 mm wide and 5 mm long at y 7, far from everything.
#[test]
fn tracks_that_are_filled_areas_get_no_pass() {
    const BOTTOM: &str = "blinker-B_Cu.gbr";
    let track = |w: &'static str| move |s: String| s.replace("D11*\n", &format!("G36*\nX10000000Y7000000D02*\nX15000000Y7000000D01*\nX15000000Y7{w}D01*\nX10000000Y7{w}D01*\nX10000000Y7000000D01*\nG37*\nD11*\n"));
    let (code, said) = with(BOTTOM, track("050000"), &[]);
    assert!(code == 5 && said.contains("[not checked] blinker-B_Cu.gbr narrowest drawn track: no line is drawn, and 2 filled areas") && said.contains("may be narrower than 0.1500 mm") && !said.contains("[FAIL]"), "{code} {said}");
    let (code, said) = with(BOTTOM, track("200000"), &[]);
    assert!(code == 0 && said.contains("2 filled areas nowhere narrower"), "{code} {said}");
    // A drawn track that is too thin fails, also beside such an area.
    let (code, said) = with(BOTTOM, |s| track("050000")(s).replace("M02*", "%ADD30C,0.1*%\nD30*\nX10000000Y8000000D02*\nX15000000Y8000000D01*\nM02*"), &[]);
    assert!(code == 3 && said.contains("[FAIL]        blinker-B_Cu.gbr narrowest drawn track: 0.1 mm"), "{code} {said}");
}

/// A pad of 3 mm with a hole of 2 mm, and a pad of 1.9 mm in the hole: 0.05 mm of gap, which is not measured. Both lie at x 15,
/// y 13 on the top, away from everything else.
#[test]
fn a_pad_with_a_hole_gets_no_pass() {
    let ring = |hole: &'static str| move |s: String| s.replace("G01*\n", &format!("%ADD20C,3.0{hole}*%\n%ADD21C,1.9*%\nG01*\n")).replace("M02*", "D20*\nX15000000Y13000000D03*\nD21*\nX15000000Y13000000D03*\nM02*");
    let (code, said) = with(TOP, ring("X2.0"), &[]);
    assert!(code == 5 && said.contains("[not checked] blinker-F_Cu.gbr narrowest gap") && said.contains("an aperture with a hole in it"), "{code} {said}");
    let (code, said) = with(TOP, ring(""), &[]);
    assert!(code == 0, "{code} {said}");
}

/// A pad at x 15, y 13 on the top, far from everything: a circle of 0.6 mm, and a line in its macro. A line has its width, two
/// ends and a turn. Cut off behind its first end, it was a line from 0, 0 to 0, 0, and the board passed without that copper.
#[test]
fn a_macro_with_a_piece_that_is_cut_short_leaves_the_copper_not_checked() {
    let pad = |line: &'static str| move |s: String| s.replace("G01*\n", &format!("%AMCUT*1,1,0.6,0,0*{line}*%\n%ADD20CUT*%\nG01*\n")).replace("M02*", "D20*\nX15000000Y13000000D03*\nM02*");
    let (code, said) = with(TOP, pad("20,1,0.3,0,0,1,0,0"), &[]);
    assert!(code == 0 && said.contains("All 11 checks passed"), "{code} {said}");
    let (code, said) = with(TOP, pad("20,1,0.3,0,0"), &[]);
    assert_eq!(code, 5, "{said}");
    for row in ["Folder every file is read whole", COPPER_INSIDE, "blinker-F_Cu.gbr narrowest drawn track", "blinker-F_Cu.gbr narrowest gap"] {
        let line = said.lines().find(|l| l.contains(row)).unwrap_or_else(|| panic!("{row}: {said}"));
        assert!(line.starts_with("[not checked]") && line.contains("an aperture macro with a piece that cannot be read"), "{line}");
    }
}

/// A half circle of 1 mm radius about (2, 8), drawn 0.25 mm wide, and a pad of 0.6 mm to its right at x 3.625: the gap is
/// 1.625 - 1 - 0.125 - 0.3 = 0.2 mm, known to 0.001 mm.
#[test]
fn a_gap_beside_an_arc_is_not_called_closer_than_it_is_known() {
    let arc = |s: String| s.replace("M02*", "D10*\nG75*\nX2000000Y7000000D02*\nG03*\nX2000000Y9000000I0J1000000D01*\nG01*\nD12*\nX3625000Y8000000D03*\nM02*");
    let d = example();
    let p = d.0.join("files").join(TOP);
    std::fs::write(&p, arc(std::fs::read_to_string(&p).unwrap())).unwrap();
    let gap = |g: &str| run(&d, &["files", "--track", "0.15", "--drill", "0.3", "--wall", "0.5", "--gap", g]);
    assert_eq!(gap("0.198").0, 0, "{}", gap("0.198").1);
    let (code, said) = gap("0.2");
    assert!(code == 5 && said.contains("closer to the limit than that"), "{code} {said}");
    assert_eq!(gap("0.202").0, 3);
}

#[test]
fn a_folder_that_is_not_the_whole_board_fails_or_is_open() {
    let without = |name: &str, more: &[&str]| {
        let d = example();
        std::fs::remove_file(d.0.join("files").join(name)).unwrap();
        run(&d, &[&["files", "house.csv"][..], more].concat())
    };
    for (name, more, code, says) in [
        ("blinker-Edge_Cuts.gbr", &[][..], 3, "the outline is missing"),
        ("blinker-B_Cu.gbr", &["--layers", "2"][..], 3, "the copper, bottom is missing"),
        ("blinker-B_Mask.gbr", &[][..], 5, "the solder mask, bottom is missing"),
        ("blinker-F_Silkscreen.gbr", &[][..], 0, "note          no print layer"),
        (HOLES, &[][..], 5, "only holes that are not plated are here"),
    ] {
        let (is, said) = without(name, more);
        assert!(is == code && said.contains(says), "{name}: {is} {said}");
    }
    // The file for plated holes is here, and the board has none.
    let (code, said) = with(HOLES, |_| "M48\n; #@! TF.FileFunction,Plated,1,2,PTH\nFMAT,2\nMETRIC\n%\nG90\nG05\nM30\n".into(), &[]);
    assert!(code == 0 && said.contains("2 holes and 0 slots"), "{code} {said}");
    let d = example();
    let (code, said) = run(&d, &["files", "house.csv", "--layers", "4"]);
    assert!(code == 3 && said.contains("the copper, layer 3 is missing"), "{code} {said}");
    // The outline is open: its last side is gone. A hole beside the board.
    let (code, said) = with("blinker-Edge_Cuts.gbr", |s| s.replace("X0Y0D01*\n", ""), &[]);
    assert!(code == 3 && said.contains("the outline is not closed: 2 line ends meet nothing") && said.contains("[not checked] Holes lie inside the outline"), "{code} {said}");
    let (code, said) = with(HOLES, |s| s.replace("X12.000Y10.000", "X31.000Y10.000"), &[]);
    assert!(code == 3 && said.contains("1 holes lie outside the outline"), "{code} {said}");
}

/// The board ends at x 30. A drill of 0.9 mm at x 29.9 reaches to 30.35, and at x 29.5 to 29.95. The pads of 1.6 mm that would
/// belong to half holes are left out, for only the holes are looked at.
#[test]
fn the_whole_drill_lies_inside_the_outline() {
    let more = |x: &str| { let x = x.to_string(); move |s: String| s.replace("T1C3.200\n", "T1C3.200\nT2C0.900\n").replace("M30", &format!("T2\nX{x}Y10.000\nM30")) };
    let (code, said) = with("blinker-NPTH.drl", more("29.900"), &[]);
    assert!(code == 3 && said.contains("[FAIL]        Holes lie inside the outline: blinker-NPTH.drl has 1 holes that reach over the edge of the board, the furthest by 0.350 mm, at x 30.000 y 10.000 mm") && said.matches("[FAIL]").count() == 1, "{code} {said}");
    // Not plated, so it is no half hole either.
    assert_eq!(with("blinker-NPTH.drl", more("29.900"), &["--half-holes", "1"]).0, 3);
    let (code, said) = with("blinker-NPTH.drl", more("29.500"), &[]);
    assert!(code == 0 && said.contains("All 11 checks passed"), "{code} {said}");
    // Plated, in the other file.
    let half = |s: String| s.replace("M30", "X30.000Y10.000\nX0.000Y10.000\nM30");
    let (code, said) = with(HOLES, half, &[]);
    assert!(code == 3 && said.contains("--half-holes N"), "{code} {said}");
    let (code, said) = with(HOLES, half, &["--half-holes", "2"]);
    assert!(code == 0 && said.contains("2 of them half holes on the edge"), "{code} {said}");
    let (code, said) = with(HOLES, half, &["--half-holes", "3"]);
    assert!(code == 3 && said.contains("2 half holes lie on the edge of the board, and there are to be 3"), "{code} {said}");
}

/// Two plated half holes of 0.9 mm at x 0 and x 30 with their pads of 1.6 mm on both sides, and a track on the top that ends in one.
#[test]
fn a_module_with_half_holes_and_their_pads_passes() {
    let module = |more: &str, n: &str| {
        let d = example();
        let pads = "D11*\nX30000000Y10000000D03*\nX0Y10000000D03*\n";
        let track = "D10*\nX26000000Y10000000D02*\nX30000000Y10000000D01*\n";
        for (name, end, new) in [(TOP, "M02*", format!("{pads}{more}{track}M02*")), ("blinker-B_Cu.gbr", "M02*", format!("{pads}M02*")), (HOLES, "M30", "X30.000Y10.000\nX0.000Y10.000\nM30".to_string())] {
            let p = d.0.join("files").join(name);
            let now = std::fs::read_to_string(&p).unwrap();
            assert!(now.contains(end), "{name}");
            std::fs::write(&p, now.replace(end, &new)).unwrap();
        }
        run(&d, &["files", "house.csv", "--half-holes", n])
    };
    let (code, said) = module("", "2");
    assert!(code == 0 && said.contains("All 11 checks passed") && said.contains("2 of them half holes on the edge"), "{code} {said}");
    // The number is wrong. And one more pad on the edge, at y 15, that has no hole.
    let (code, said) = module("", "3");
    assert!(code == 3 && said.contains("blinker-B_Cu.gbr: copper reaches 0.800 mm beyond"), "{code} {said}");
    let (code, said) = module("X30000000Y15000000D03*\n", "2");
    assert!(code == 5 && said.contains("[not checked] Copper lies inside the box") && said.contains("blinker-F_Cu.gbr: copper reaches 0.800 mm beyond") && !said.contains("blinker-B_Cu.gbr: copper reaches"), "{code} {said}");
}

/// Four holes of 0.5 mm that are not plated, 0.75 mm apart on the right edge, leave 0.25 mm between them.
#[test]
fn a_row_of_small_holes_on_the_edge_is_not_checked() {
    let holes = |body: &str| {
        let d = example();
        let p = d.0.join("files").join("blinker-NPTH.drl");
        let now = std::fs::read_to_string(&p).unwrap();
        std::fs::write(&p, now.replace("T1C3.200\n", "T1C3.200\nT2C0.500\n").replace("M30", &format!("T2\n{body}M30"))).unwrap();
        run(&d, &["files", "--track", "0.15", "--gap", "0.15", "--drill", "0.3", "--wall", "0.2"])
    };
    let (code, said) = holes("X30.000Y8.000\nX30.000Y8.750\nX30.000Y9.500\nX30.000Y10.250\n");
    assert!(code == 5 && said.contains("[not checked] Holes lie inside the outline") && said.contains("blinker-NPTH.drl has 4 small holes in a row") && !said.contains("[FAIL]"), "{code} {said}");
    let (code, said) = holes("X30.000Y8.000\n");
    assert!(code == 3 && said.contains("[FAIL]        Holes lie inside the outline: blinker-NPTH.drl has 1 holes that reach over the edge"), "{code} {said}");
    assert_eq!(holes("X29.000Y8.000\nX29.000Y8.750\nX29.000Y9.500\nX29.000Y10.250\n").0, 0);
}

/// Vias, plated pins and one hole of 2 mm that is not plated at (15, 17), in one file as KiCad writes them when it is told to.
/// The nearest other hole is over 5 mm away.
#[test]
fn a_drill_file_with_both_kinds_of_holes_passes() {
    let of = |s: &str| format!("; #@! TA.AperFunction,{s}\n");
    let merged = |s: String| {
        s.replace("TF.FileFunction,Plated,1,2,PTH", "TF.FileFunction,MixedPlating,1,2")
            .replace("T1C0.300\n", &format!("{}T1C0.300\n", of("Plated,PTH,ViaDrill")))
            .replace("T2C0.900\n", &format!("{}T2C0.900\n{}T3C2.000\n", of("Plated,PTH,ComponentDrill"), of("NonPlated,NPTH,ComponentDrill")))
            .replace("M30", "T3\nX15.000Y17.000\nM30")
    };
    let (code, said) = with(HOLES, merged, &[]);
    assert!(code == 0 && said.contains("All 11 checks passed") && said.contains("9 holes and 0 slots"), "{code} {said}");
    // Two pins of 0.9 mm on the left and the right edge are half holes, for their tool is plated.
    let (code, said) = with(HOLES, |s| merged(s).replace("T3\nX15", "T2\nX30.000Y10.000\nX0.000Y10.000\nT3\nX15"), &["--half-holes", "2"]);
    assert!(code == 0 && said.contains("2 of them half holes on the edge"), "{code} {said}");
}

const COPPER_INSIDE: &str = "Copper lies inside the box around the outline";

/// A file that was not read may have copper anywhere. A mask or a drill file has none.
#[test]
fn copper_that_was_not_read_is_not_called_inside() {
    let refused = |s: String| s.replace("G01*\n", "G91*\n");
    let (_, said) = with("blinker-B_Cu.gbr", refused, &[]);
    assert!(said.contains(&format!("[not checked] {COPPER_INSIDE}")) && said.contains("blinker-B_Cu.gbr could not be read"), "{said}");
    let more = |name: &str, text: &str| {
        let d = example();
        std::fs::write(d.0.join("files").join(name), text).unwrap();
        run(&d, &["files", "house.csv"]).1
    };
    // Refused and without a name that says what it is, read and without a purpose, and no Gerber at all.
    let bare = "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\nX90000000Y0D03*\nM02*\n";
    for (name, text) in [("extra.gbr", bare.replace("D10*\n", "G91*\n")), ("extra.gbr", bare.to_string()), ("extra.g2", "hello\n".to_string())] {
        let said = more(name, &text);
        assert!(said.contains(&format!("[not checked] {COPPER_INSIDE}")), "{name} {text}: {said}");
    }
    for (name, text) in [("extra.gts", bare.replace("D10*\n", "G91*\n")), ("extra.drl", "hello\n".to_string())] {
        let said = more(name, &text);
        assert!(said.contains(&format!("[PASS]        {COPPER_INSIDE}")) && said.contains(name), "{name}: {said}");
    }
}

/// 1201 flashes with 5000 corners each are 6 005 000 edges, more than are kept. The track after them lies 1 m beside the board.
#[test]
fn copper_that_is_too_much_to_measure_is_not_called_inside() {
    let heavy = format!("%AMH*4,1,5000{},0*%\n%ADD40H*%\nD40*\n{}D10*\nX1000000000Y10000000D02*\nX1001000000Y10000000D01*\nM02*", ",1,2".repeat(5001), "X15000000Y10000000D03*\n".repeat(1201));
    let (code, said) = with(TOP, |s| s.replace("M02*", &heavy), &[]);
    assert!(code == 5 && said.contains(&format!("[not checked] {COPPER_INSIDE}")) && said.contains("blinker-F_Cu.gbr has more edges"), "{code} {said}");
}

/// The board is 30 mm wide, and tool 2 drills at x 50 on the line on which it is chosen.
#[test]
fn a_hole_on_the_line_of_its_tool_is_checked() {
    let (code, said) = with(HOLES, |s| s.replace("T2\nX5.000Y5.000", "T2X50.000Y5.000"), &[]);
    assert!(code == 3 && said.contains("[FAIL]        Holes lie inside the outline") && said.contains("1 holes lie outside the outline") && said.contains("8 holes and 0 slots"), "{code} {said}");
}

#[test]
fn a_wrong_call_is_refused() {
    let d = example();
    std::fs::create_dir(d.0.join("empty")).unwrap();
    std::fs::write(d.0.join("board.zip"), b"PK").unwrap();
    std::fs::write(d.0.join("twice.csv"), "Rule,Value,From\nDrill,0.3,Page\nDrill,0.2,Page\n").unwrap();
    std::fs::write(d.0.join("bare.csv"), "Rule,Value,From\nDrill,0.3,\n").unwrap();
    for (args, why) in [
        (&["nowhere"][..], "was not read"),
        (&["empty"][..], "has no Gerber or drill file"),
        (&["board.zip"][..], "Unpack it"),
        (&["files", "--layers", "0"][..], "--layers is a whole number"),
        (&["files", "--half-holes", "0"][..], "--half-holes is a whole number above 0"),
        (&["files", "--half-holes", "2", "--without", "holes"][..], "contradict each other"),
        (&["files", "--track", "0"][..], "--track is a number above 0"),
        (&["files", "--gap", "6"][..], "over 5 mm"),
        (&["files", "--without", "copper"][..], "--without knows"),
        (&["files", "house.csv", "--gap", "0.2"][..], "Give it once"),
        (&["files", "twice.csv"][..], "drill has two rows"),
        (&["files", "bare.csv"][..], "does not say where its number is from"),
        (&["files", "--tracks", "1"][..], "usage: voltage gerber-check"),
    ] {
        let (code, said) = run(&d, args);
        assert!(code == 2 && said.contains(why), "{args:?}: {code} {said}");
    }
}
