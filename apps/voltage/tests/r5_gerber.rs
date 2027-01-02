//! Through the real program. The files are read back by a reader of its own, written from the Gerber and Excellon rules,
//! which says whether a place is covered. The places were worked out by hand from the board.

use std::collections::BTreeMap;
use std::process::Command;

type P = (f64, f64);

enum Thing {
    Line(P, P, f64),
    /// C, R or O with its sizes.
    Flash(P, char, f64, f64),
    Region(Vec<P>),
}

fn gerber(text: &str) -> Vec<Thing> {
    assert!(text.contains("%FSLAX46Y46*%") && text.contains("%MOMM*%") && text.ends_with("M02*\n"), "{text}");
    let mut tools: BTreeMap<u32, (char, f64, f64)> = BTreeMap::new();
    let (mut out, mut tool, mut at, mut region) = (vec![], 0u32, (0., 0.), None::<Vec<P>>);
    for l in text.lines() {
        if let Some(d) = l.strip_prefix("%ADD") {
            let d = d.trim_end_matches("*%");
            let n = d.find(|c: char| c.is_ascii_uppercase()).unwrap();
            let sizes: Vec<f64> = d[n + 2..].split('X').map(|v| v.parse().unwrap()).collect();
            tools.insert(d[..n].parse().unwrap(), (d[n..].chars().next().unwrap(), sizes[0], *sizes.last().unwrap()));
        } else if l == "G36*" {
            region = Some(vec![]);
        } else if l == "G37*" {
            out.push(Thing::Region(region.take().unwrap()));
        } else if let Some(d) = l.strip_prefix('D') {
            tool = d.trim_end_matches('*').parse().unwrap();
        } else if let Some(c) = l.strip_prefix('X') {
            let (x, rest) = c.split_once('Y').unwrap();
            let (y, op) = rest.trim_end_matches('*').split_once('D').unwrap();
            let to = (x.parse::<f64>().unwrap() / 1e6, y.parse::<f64>().unwrap() / 1e6);
            if let Some(r) = region.as_mut() {
                r.push(to);
            } else {
                let t = tools[&tool];
                match op {
                    "01" => out.push(Thing::Line(at, to, t.1)),
                    "02" => {}
                    "03" => out.push(Thing::Flash(to, t.0, t.1, t.2)),
                    _ => panic!("{l}"),
                }
            }
            at = to;
        }
    }
    out
}

fn from_line(p: P, a: P, b: P) -> f64 {
    let v = (b.0 - a.0, b.1 - a.1);
    let long = v.0 * v.0 + v.1 * v.1;
    let t = if long > 0. { (((p.0 - a.0) * v.0 + (p.1 - a.1) * v.1) / long).clamp(0., 1.) } else { 0. };
    (p.0 - a.0 - t * v.0).hypot(p.1 - a.1 - t * v.1)
}

fn covered(all: &[Thing], p: P) -> bool {
    all.iter().any(|t| match t {
        Thing::Line(a, b, w) => from_line(p, *a, *b) <= w / 2.,
        Thing::Flash(c, 'C', d, _) => (p.0 - c.0).hypot(p.1 - c.1) <= d / 2.,
        Thing::Flash(c, 'R', w, h) => (p.0 - c.0).abs() <= w / 2. && (p.1 - c.1).abs() <= h / 2.,
        Thing::Flash(c, _, w, h) => {
            let half = ((w - h).max(0.) / 2., (h - w).max(0.) / 2.);
            from_line(p, (c.0 - half.0, c.1 - half.1), (c.0 + half.0, c.1 + half.1)) <= w.min(*h) / 2.
        }
        Thing::Region(v) => (0..v.len()).filter(|i| {
            let (a, b) = (v[*i], v[(i + 1) % v.len()]);
            (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
        }).count() % 2 == 1,
    })
}

/// 20 by 10 mm. R1 is turned by 90 degrees, so its pads of 1 by 0.5 mm stand upright; U1 has a square pad turned by 45.
const BOARD: &str = r#"(kicad_pcb (version 20240108)
(general (thickness 1.6))
(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
(setup (pad_to_mask_clearance 0.05) (pcbplotparams (viasonmask no)))
(net 0 "") (net 1 "A") (net 2 "GND")
(footprint "X:R" (layer "F.Cu") (at 5 5 90)
 (property "Reference" "R1" (at 0 -2 90) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
 (property "Value" "HIDDEN?" (at 0 2 90) (layer "F.SilkS") (hide yes) (effects (font (size 1 1) (thickness 0.15))))
 (fp_line (start -1 0.8) (end 1 0.8) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))
 (pad "1" smd rect (at -1 0 90) (size 1 0.5) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "A"))
 (pad "2" smd oval (at 1 0 90) (size 1 0.5) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND")))
(footprint "X:U" (layer "F.Cu") (at 10 5)
 (pad "1" smd rect (at 0 0 45) (size 1 1) (layers "F.Cu" "F.Mask") (net 1 "A"))
 (pad "2" thru_hole oval (at 4 0) (size 3 1.6) (drill oval 2 0.6) (layers "*.Cu" "*.Mask") (net 2 "GND"))
 (pad "" np_thru_hole circle (at 4 3) (size 1.2 1.2) (drill 1.2) (layers "*.Cu" "*.Mask")))
(gr_rect (start 0 0) (end 20 10) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts"))
(segment (start 1 1) (end 4 1) (width 0.2) (layer "F.Cu") (net 1))
(arc (start 17 2) (mid 18.41421356 2.58578644) (end 19 4) (width 0.2) (layer "F.Cu") (net 1))
(via (at 4 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
(zone (net 2) (net_name "GND") (layer "B.Cu") (min_thickness 0.2) (filled_areas_thickness no)
 (fill yes) (polygon (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9)))
 (filled_polygon (layer "B.Cu") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9))))
)
"#;

#[test]
fn row_90_gerber_and_drill_files_of_a_board() {
    let dir = std::env::temp_dir().join(format!("voltage-gerber-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |board: &str, to: &str| {
        std::fs::write(dir.join("b.kicad_pcb"), board).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["gerber", "b.kicad_pcb", "--out", to]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(BOARD, "out");
    assert!(code == 0 && said.contains("11 files in out, 2 plated and 1 unplated holes"), "{code} {said}");
    let read = |folder: &str, layer: &str| std::fs::read_to_string(dir.join(folder).join(format!("b-{layer}"))).unwrap();
    let check = |layer: &str, inside: &[P], outside: &[P]| {
        let all = gerber(&read("out", &format!("{layer}.gbr")));
        inside.iter().for_each(|p| assert!(covered(&all, *p), "{layer}: {p:?} is bare"));
        outside.iter().for_each(|p| assert!(!covered(&all, *p), "{layer}: {p:?} is covered"));
    };
    // R1 pad 1 is at -1, 0 turned by 90 degrees: at 5, 6 on the board, y = -6 here, 0.5 wide and 1 high, with sharp corners.
    // Pad 2 at 5, -4 has round ends. U1 pad 1 reaches 0.707 from 10, -5 along x and y. The via is 0.4 around 4, -1. The arc is
    // 2 around 17, -4, and at 45 degrees its middle is 1.414 from there.
    check("F_Cu",
        &[(5.24, -6.49), (4.76, -5.51), (5., -4.49), (10.69, -5.), (10., -5.69), (2.5, -1.09), (4.39, -1.), (14., -5.79), (15.49, -5.), (18.4142, -2.5858), (18.484, -2.516)],
        &[(5.26, -6.), (5., -6.51), (5.24, -4.49), (10.4, -5.4), (2.5, -1.11), (4.41, -1.), (7., -7.), (15.4, -5.6), (14., -8.), (18.56, -2.44), (18., -3.)]);
    check("B_Cu", &[(7., -7.), (6.01, -8.99), (4.39, -1.), (14., -5.79)], &[(5., -6.), (9.02, -7.), (2.5, -1.), (14., -8.)]);
    // The mask is 0.05 larger, over the unplated hole too, and not over the via. No paste on pads that do not ask for it.
    check("F_Mask", &[(5.29, -6.54), (14., -5.84), (14., -8.64), (10.75, -5.)], &[(5.31, -6.), (4., -1.), (14., -8.66)]);
    check("B_Mask", &[(14., -5.84)], &[(5., -6.), (4., -1.)]);
    check("F_Paste", &[(5.24, -6.49)], &[(5.26, -6.), (10., -5.), (14., -5.)]);
    // The line of R1 from -1, 0.8 to 1, 0.8 stands upright at 5.8. Its name is at -2 to the side: 3, -5, turned to read upwards.
    check("F_SilkS", &[(5.8, -4.1), (5.8, -5.9)], &[(5.9, -5.), (7., -5.)]);
    let silk = gerber(&read("out", "F_SilkS.gbr"));
    let near = |p: P| silk.iter().any(|t| matches!(t, Thing::Line(a, _, w) if *w == 0.15 && (a.0 - p.0).abs() < 0.51 && (a.1 - p.1).abs() < 0.9));
    assert!(near((3., -5.)) && !near((7., -5.)), "the name of R1");
    check("Edge_Cuts", &[(0., 0.), (20., -10.), (10., 0.)], &[(10., -5.)]);
    // The drill files: the via, a slot 2 by 0.6 whose ends are 1.4 apart, and one unplated hole.
    let plated = read("out", "PTH.drl");
    for l in ["METRIC", "T1C0.400", "T2C0.600", "T1\nX4.0000Y-1.0000\n", "T2\nX13.3000Y-5.0000G85X14.7000Y-5.0000\n"] {
        assert!(plated.contains(l), "{l}: {plated}");
    }
    let bare = read("out", "NPTH.drl");
    assert!(bare.contains("T1C1.200") && bare.contains("T1\nX14.0000Y-8.0000\nM30"), "{bare}");
    // The files hold against a board house when they are read back. By hand: lines of 0.2 mm, no gap under 0.5 mm, the via of
    // 0.4 mm, and between the slot (0.6 wide, to y -5) and the hole of 1.2 at 14, -8 there are 3 - 0.3 - 0.6 = 2.1 mm.
    let back = |wall: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["gerber-check", "out", "--track", "0.2", "--gap", "0.2", "--drill", "0.4", "--wall", wall]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), String::from_utf8_lossy(&o.stdout).to_string())
    };
    let (code, said) = back("2.1");
    assert!(code == 0 && said.contains("All 11 checks passed") && said.contains("least wall between two holes: 2.1 mm"), "{code} {said}");
    assert_eq!(back("2.11").0, 3);
    // The folder with files in it is left as it is.
    assert_eq!(say(BOARD, "out").0, 2);
    // What would make another board is refused, and nothing is written.
    let zone = BOARD.replace("(filled_polygon (layer \"B.Cu\") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9)))", "");
    let open = BOARD.replace("(gr_rect (start 0 0) (end 20 10)", "(gr_line (start 0 0) (end 20 10)");
    let words = BOARD.replace("(segment (start 1 1)", "(gr_text \"~\" (at 1 1) (layer \"F.Cu\") (effects (font (size 1 1) (thickness 0.15))))\n(segment (start 1 1)");
    for (k, (board, why)) in [(zone, "a zone has no filled copper"), (open, "the outline is not closed"), (words, "the text \"~\" on F.Cu"), (BOARD.replace("(via (at", "(via blind (at"), "does not go through")].into_iter().enumerate() {
        let to = format!("no{k}");
        let (code, said) = say(&board, &to);
        assert!(code == 2 && said.contains(why) && !dir.join(&to).exists(), "{why}: {code} {said}");
    }
    // A zone that was filled before copper of another net came there is a short circuit in the files: a track that goes into the
    // zone of GND, a via inside of it, and a pad.
    let with = |more: &str| BOARD.replace("(zone (net 2)", &format!("{more}\n(zone (net 2)"));
    let pin = BOARD.replace("(at 10 5)\n", "(at 3.5 6.5)\n");
    let other = pin.replace("(net 2 \"GND\"))\n (pad \"\" np", "(net 1 \"A\"))\n (pad \"\" np");
    assert!(pin != BOARD && other != pin);
    for (k, (board, place)) in [
        (with("(segment (start 5 7) (end 8 7) (width 0.2) (layer \"B.Cu\") (net 1))"), "GND over a track at 5.00, 7.00 (A), B.Cu at 6.00, 7.00"),
        (with("(via (at 7.5 7.5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1))"), "GND over a via at 7.50, 7.50 (A), B.Cu at 7.50, 7.50"),
        // The part has no name in this file. Its pad is 3 by 1.6 mm around 7.5, 6.5, so its round ends are around 6.8 and 8.2.
        (other, "GND over pad 2 (A), B.Cu at 6.80, 6.50"),
    ].into_iter().enumerate() {
        let to = format!("old{k}");
        let (code, said) = say(&board, &to);
        assert!(code == 2 && said.contains("a zone is filled over copper of another net. Fill the zones in KiCad and save") && said.contains(place) && !dir.join(&to).exists(), "{place}: {code} {said}");
    }
    // Copper of its own net in the zone, another net on the other layer and 0.2 mm beside it, a via in a hole of the zone that is
    // cut open to its edge as KiCad writes it, and an area where no copper may be are as they should be.
    let hole = with("(via (at 7.5 7.5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1))").replace("(filled_polygon (layer \"B.Cu\") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9))", "(filled_polygon (layer \"B.Cu\") (pts (xy 6 6) (xy 9 6) (xy 9 9) (xy 6 9) (xy 6 7.5) (xy 7 7.5) (xy 7 8) (xy 8 8) (xy 8 7) (xy 7 7) (xy 7 7.5) (xy 6 7.5))");
    for (k, board) in [
        pin,
        with("(segment (start 5 7) (end 8 7) (width 0.2) (layer \"B.Cu\") (net 2))"),
        with("(segment (start 7 7) (end 8 8) (width 0.2) (layer \"F.Cu\") (net 1))"),
        with("(segment (start 5 9.3) (end 9 9.3) (width 0.2) (layer \"B.Cu\") (net 1))"),
        with("(segment (start 1 3) (end 2 3) (width 0.2) (layer \"B.Cu\") (net 1))\n(zone (net 0) (net_name \"\") (layer \"B.Cu\") (keepout (tracks allowed)) (polygon (pts (xy 0 2) (xy 3 2) (xy 3 4) (xy 0 4))))"),
        hole,
    ].into_iter().enumerate() {
        let (code, said) = say(&board, &format!("good{k}"));
        assert!(code == 0 && said.contains("11 files in"), "{k}: {code} {said}");
    }
    // Four layers. A pin that is on the outer two only would be drawn on the inner ones too, so it is refused. The frame that KiCad
    // keeps around a tuned track is no copper.
    let four = BOARD.replace("(31 \"B.Cu\" signal)", "(1 \"In1.Cu\" signal) (2 \"In2.Cu\" signal) (31 \"B.Cu\" signal)").replace("(gr_rect", "(generated (type tuning_pattern) (layer \"F.Cu\"))\n(gr_rect");
    let (code, said) = say(&four, "four");
    assert!(code == 0 && said.contains("13 files in four"), "{code} {said}");
    let some = four.replace("(drill oval 2 0.6) (layers \"*.Cu\"", "(drill oval 2 0.6) (layers \"F.Cu\" \"B.Cu\"");
    assert!(some != four);
    let (code, said) = say(&some, "some");
    assert!(code == 2 && said.contains("a pad is on some of the inner layers only") && !dir.join("some").exists(), "{code} {said}");
    // What is missing on the silkscreen is said.
    let (code, said) = say(&BOARD.replace("(gr_rect", "(gr_curve (layer \"F.SilkS\"))\n(gr_rect"), "silk");
    assert!(code == 5 && said.contains("F.SilkS: a gr_curve is not understood"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
