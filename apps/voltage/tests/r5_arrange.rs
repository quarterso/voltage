//! Through the real program, on a made-up board of 40 by 30 mm. U1 and C1 have courtyards of 4 by 4 mm about their middle, and pads at
//! -1, 0 (net V) and 1, 0 (net G). By hand: C1 at 20, 10 turned by 90 has pad 1 at 20, 11; from U1.1 at 14, 10 that is hypot(6, 1) =
//! 6.08 mm. With C1 at 19, 10 and not turned it is 4 mm.

use std::path::PathBuf;
use std::process::Command;

fn part(name: &str, at: &str) -> String {
    format!(" (footprint \"X:Y\" (layer \"F.Cu\") (at {at})\n  (property \"Reference\" \"{name}\" (at 0 -3 0) (layer \"F.SilkS\"))\n  (property \"Value\" \"x\" (at 0 3) (layer \"F.Fab\"))\n  (fp_rect (start -2 -2) (end 2 2) (layer \"F.CrtYd\"))\n  (pad \"1\" smd rect (at -1 0) (size 1 0.5) (layers \"F.Cu\") (net \"V\"))\n  (pad \"2\" smd rect (at 1 0) (size 1 0.5) (layers \"F.Cu\") (net \"G\")))\n")
}

fn board(more: &str) -> String {
    format!("(kicad_pcb (version 20240108)\n (gr_rect (start 0 0) (end 40 30) (layer \"Edge.Cuts\"))\n{}{} (segment (start 1 1) (end 2 1) (width 0.2) (layer \"F.Cu\") (net \"G\"))\n{more})\n", part("U1", "15 10"), part("C1", "60 50"))
}

struct Dir(PathBuf);
impl Dir {
    fn say(&self, table: &str, args: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("p.csv"), format!("Reference,X mm,Y mm,Turn,Side,Near,Within mm\n{table}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["arrange", "b.kicad_pcb", "p.csv"]).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

#[test]
fn row_77_components_go_to_their_places_and_are_judged() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-arrange-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    std::fs::write(d.0.join("b.kicad_pcb"), board("")).unwrap();
    // As it is, C1 lies beside the board.
    let (code, said) = d.say("C1,,,,,,", &[]);
    assert!(code == 3 && said.contains("C1 is over the edge"), "{code} {said}");
    let (code, said) = d.say("C1,20,10,90,top,U1.1,6.1", &["--to", "n.kicad_pcb"]);
    assert!(code == 0 && said.contains("Moved: C1.") && said.contains("6.08 mm") && said.contains("look at those of G"), "{code} {said}");
    let n = std::fs::read_to_string(d.0.join("n.kicad_pcb")).unwrap();
    // Its place, and the angles of its pads and texts, and nothing of U1.
    assert!(n.contains("(at 20 10 90)") && n.contains("(at -1 0 90)") && n.contains("(at 0 -3 90)") && n.contains(&part("U1", "15 10")), "{n}");
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["measure", "n.kicad_pcb", "--between", "U1.1", "C1.1"]).current_dir(&d.0).output().unwrap();
    assert!(String::from_utf8_lossy(&o.stdout).contains("6.083 mm between the middles"), "{}", String::from_utf8_lossy(&o.stdout));
    // Too far, over each other, at the edge.
    let (code, said) = d.say("C1,20,10,90,top,U1.1,6", &["--to", "a.kicad_pcb"]);
    assert!(code == 3 && said.contains("6.08 mm"), "{code} {said}");
    let (code, said) = d.say("C1,18.9,10,,,U1.1,4", &["--to", "c.kicad_pcb"]);
    assert!(code == 3 && said.contains("U1 and C1") && said.contains("3.90 mm"), "{code} {said}");
    let (code, said) = d.say("C1,19,10,,,U1.1,4", &["--to", "e.kicad_pcb"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = d.say("C1,37.5,10,,,,", &["--to", "f.kicad_pcb", "--edge", "1"]);
    assert!(code == 3 && said.contains("C1 is 0.500 mm from it"), "{code} {said}");
    assert_eq!(d.say("C1,37,10,,,,", &["--to", "g.kicad_pcb", "--edge", "1"]).0, 0);
    // What is refused writes nothing.
    for bad in ["C9,1,1,,,,", "C1,1,,,,,", "C1,1,1,,under,,", "C1,1,1,,,U1.1,", "C1,1,1,x,,,", "C1,1,1,,,,\nC1,2,2,,,,"] {
        assert_eq!(d.say(bad, &["--to", "x.kicad_pcb"]).0, 2, "{bad}");
    }
    assert_eq!(d.say("C1,20,10,,,,", &[]).0, 2);
    assert_eq!(d.say("C1,,,,bottom,,", &[]).0, 2);
    assert_eq!(d.say("C1,20,10,,,,", &["--to", "n.kicad_pcb"]).0, 2);
    std::fs::write(d.0.join("b.kicad_pcb"), board("").replace("(at 60 50)", "(at 60 50) (locked yes)")).unwrap();
    assert_eq!(d.say("C1,20,10,,,,", &["--to", "x.kicad_pcb"]).0, 2);
    assert!(!d.0.join("x.kicad_pcb").exists());
    // A slot of 1 by 10 mm right through C1, with all corners of C1 on the board, and a hole of 1 mm under it.
    for cut in ["(gr_rect (start 27.5 5) (end 28.5 15) (layer \"Edge.Cuts\"))", "(gr_circle (center 28 10) (end 28.5 10) (layer \"Edge.Cuts\"))"] {
        std::fs::write(d.0.join("b.kicad_pcb"), board(cut)).unwrap();
        let (code, said) = d.say("C1,28,10,,,,", &["--to", "s.kicad_pcb", "--force"]);
        assert!(code == 3 && said.contains("C1 is over the edge"), "{code} {said}");
    }
    // A keepout area in a footprint would stay behind.
    std::fs::write(d.0.join("b.kicad_pcb"), board("").replacen("(at 60 50)", "(at 60 50) (zone (layer \"F.Cu\") (keepout (tracks not_allowed)))", 1)).unwrap();
    assert_eq!(d.say("C1,20,10,,,,", &["--to", "x.kicad_pcb"]).0, 2);
    // A part without a courtyard: whether it overlaps is not known.
    std::fs::write(d.0.join("b.kicad_pcb"), board("").replace("F.CrtYd", "F.Fab")).unwrap();
    assert_eq!(d.say("C1,20,10,,,,", &["--to", "h.kicad_pcb"]).0, 5);
    std::fs::remove_dir_all(&d.0).ok();
}

/// By hand: pad 1 of J1 lies at -1, 0.5 in its footprint. With J1 at 20, 10 it is at 19, 10.5 on top. Mirrored it lies at -1, -0.5, so at 19, 9.5; and
/// turned by 90 degrees, which takes x, y to y, -x, at 19.5, 11.
#[test]
fn row_77_a_component_goes_to_the_other_side() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-arrange-side-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let j = |pad: &str| format!("(kicad_pcb (version 20240108)\n (gr_rect (start 0 0) (end 40 30) (layer \"Edge.Cuts\"))\n{} (footprint \"X:J\" (layer \"F.Cu\") (at 20 10)\n  (property \"Reference\" \"J1\" (at 0 -3 0) (layer \"F.SilkS\") (effects (font (size 1 1)) (justify left)))\n  (property \"Value\" \"x\" (at 0 3 0) (layer \"F.Fab\"))\n  (fp_rect (start -2 -1) (end 2 2) (layer \"F.CrtYd\"))\n  (fp_arc (start 0 1) (mid 1 0) (end 0 -1) (layer \"F.SilkS\"))\n  {pad}\n  (pad \"2\" thru_hole oval (at 1 0) (size 1 2) (drill 0.5 (offset 0 0.25)) (layers \"*.Cu\" \"*.Mask\") (net \"G\"))))\n", part("U1", "20 10"));
    let good = "(pad \"1\" smd roundrect (at -1 0.5) (size 1 0.5) (layers \"F.Cu\" \"F.Mask\") (roundrect_rratio 0.2) (chamfer_ratio 0.2) (chamfer top_left) (net \"V\"))";
    let read = |file: &str| voltage::pcb::read(&std::fs::read_to_string(d.0.join(file)).unwrap()).unwrap();
    std::fs::write(d.0.join("b.kicad_pcb"), j(good)).unwrap();
    // On top the two lie over each other. On the two sides they do not.
    let (code, said) = d.say("J1,,,,,,", &[]);
    assert!(code == 3 && said.contains("U1 and J1"), "{code} {said}");
    let (code, said) = d.say("J1,,,,bottom,U1.1,0.8", &["--to", "n.kicad_pcb"]);
    assert!(code == 0 && said.contains("On the other side now: J1.") && said.contains("0.50 mm"), "{code} {said}");
    let n = read("n.kicad_pcb");
    let f = n.feet.iter().find(|f| f.reference == "J1").unwrap();
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    assert!(f.back && f.pads[0].back && !f.pads[0].front && f.pads[0].mask == (false, true) && near(f.pads[0].mid, (19., 9.5)), "{f:?}");
    // The pad through the board stays on both sides, and its copper is off the hole to the other way.
    assert!(f.pads[1].front && f.pads[1].back && near(f.pads[1].drill.unwrap().1, (21., 10.)) && near(f.pads[1].mid, (21., 9.75)), "{f:?}");
    assert!(f.court.0.is_empty() && f.court.1.len() == 4);
    let text = std::fs::read_to_string(d.0.join("n.kicad_pcb")).unwrap();
    for words in ["(at 0 3 180) (layer \"B.SilkS\") (effects (font (size 1 1)) (justify left mirror))", "(at 0 -3 180) (layer \"B.Fab\") (effects (justify mirror))", "(start 0 -1) (mid 1 0) (end 0 1) (layer \"B.SilkS\")", "(chamfer bottom_left)", "(start -2 1) (end 2 -2) (layer \"B.CrtYd\")"] {
        assert!(text.contains(words), "{words}\n{text}");
    }
    assert!(text.contains(&part("U1", "20 10")));
    let (code, said) = d.say("J1,20,10,90,bottom,,", &["--to", "t.kicad_pcb"]);
    assert_eq!(code, 0, "{said}");
    let t = read("t.kicad_pcb");
    let f = t.feet.iter().find(|f| f.reference == "J1").unwrap();
    assert!(near(f.pads[0].mid, (19.5, 11.)) && (f.pads[0].turn - 90.).abs() < 1e-9, "{f:?}");
    // Back on top it is what it was.
    std::fs::rename(d.0.join("t.kicad_pcb"), d.0.join("b.kicad_pcb")).unwrap();
    assert_eq!(d.say("J1,20,10,0,top,,", &["--to", "o.kicad_pcb"]).0, 3);
    let (o, first) = (read("o.kicad_pcb"), voltage::pcb::read(&j(good)).unwrap());
    for (a, b) in o.feet[1].pads.iter().zip(&first.feet[1].pads) {
        assert!(near(a.mid, b.mid) && (a.front, a.back, a.mask) == (b.front, b.back, b.mask) && (a.turn - b.turn).abs() < 1e-9, "{a:?} {b:?}");
    }
    assert!(!std::fs::read_to_string(d.0.join("o.kicad_pcb")).unwrap().split_once("X:J").unwrap().1.contains("mirror"));
    // What is not known to mirror is refused, and nothing is written.
    for bad in ["(pad \"1\" smd trapezoid (at -1 0.5) (size 1 0.5) (rect_delta 0 0.2) (layers \"F.Cu\"))", "(pad \"1\" smd rect (at -1 0.5) (size 1 0.5) (layers \"F.Cu\" \"In1.Cu\"))", "(pad \"1\" smd rect (at -1 0.5) (size 1 0.5) (layers \"F.Cu\") (padstack (mode custom)))", "(image (at 0 0) (layer \"F.SilkS\"))"] {
        std::fs::write(d.0.join("b.kicad_pcb"), j(bad)).unwrap();
        let (code, said) = d.say("J1,,,,bottom,,", &["--to", "x.kicad_pcb"]);
        assert!(code == 2 && said.contains("does not mirror") && !d.0.join("x.kicad_pcb").exists(), "{bad}: {code} {said}");
    }
    std::fs::remove_dir_all(&d.0).ok();
}

/// What a footprint of the real board looks like in its file: its lines, pads and drawn reference, without names and numbers of its own. A line has no
/// direction, and a text that stands upside down is drawn upright.
fn looks(text: &str, name: &str) -> Vec<String> {
    use quarter_board::node::{parse, Node};
    let root = parse(text).unwrap();
    let f = root.all("footprint").find(|f| f.all("fp_text").any(|t| t.at(1) == "reference" && t.at(2) == name)).unwrap();
    let place = |n: &Node| format!("{:.3},{:.3}", n.at(1).parse::<f64>().unwrap(), n.at(2).parse::<f64>().unwrap());
    let angle = |n: &Node, full: f64| n.at(3).parse::<f64>().unwrap_or(0.).rem_euclid(full);
    let layer = |n: &Node| n.one("layer").unwrap().at(1).to_string();
    let mut out: Vec<String> = f.all("fp_line").map(|l| {
        let mut ends = [place(l.one("start").unwrap()), place(l.one("end").unwrap())];
        ends.sort();
        format!("line {} {}", layer(l), ends.join(" "))
    }).collect();
    out.extend(f.all("pad").map(|p| {
        let mut on: Vec<String> = p.one("layers").unwrap().items().iter().skip(1).map(|l| l.text().to_string()).collect();
        on.sort();
        let at = p.one("at").unwrap();
        format!("pad {} {} {} {}", p.at(1), place(at), angle(at, 360.), on.join(" "))
    }));
    out.extend(f.all("fp_text").filter(|t| t.at(1) == "user").map(|t| {
        let at = t.one("at").unwrap();
        let mirror = t.one("effects").and_then(|e| e.one("justify")).is_some_and(|j| j.at(1) == "mirror");
        format!("text {} {} {} {mirror}", layer(t), place(at), angle(at, 180.))
    }));
    out.sort();
    out
}

/// R22 (top) and R25 (bottom) of the Glasgow board have the same footprint and both stand at -90 degrees. KiCad itself mirrored R25, so R22 has to look like
/// it once it is on the bottom.
#[test]
fn row_77_a_part_of_a_real_board_is_mirrored_as_kicad_did_it() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-arrange-real-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let real = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3/glasgow.kicad_pcb")).unwrap();
    std::fs::write(d.0.join("b.kicad_pcb"), &real).unwrap();
    assert_ne!(looks(&real, "R22"), looks(&real, "R25"));
    let (code, said) = d.say("R22,,,-90,bottom,,", &["--to", "n.kicad_pcb"]);
    assert!(code != 2 && said.contains("Moved: R22.") && said.contains("On the other side now: R22."), "{code} {said}");
    let new = std::fs::read_to_string(d.0.join("n.kicad_pcb")).unwrap();
    assert_eq!(looks(&new, "R22"), looks(&real, "R25"));
    assert_eq!(looks(&new, "R23"), looks(&real, "R23"));
    std::fs::remove_dir_all(&d.0).ok();
}
