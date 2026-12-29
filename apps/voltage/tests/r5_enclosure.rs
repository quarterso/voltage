//! Through the real program, on a made-up board of 40 by 30 mm with one corner of 10 by 10 mm cut out, 1.6 mm thick. By hand: the
//! board is (1200 - 100) * 1.6 = 1760 mm³; U1 is a box of 4 by 4 by 3 mm on top, 48 mm³, and C1 one of 4 by 4 by 5 mm below, 80 mm³.
//! That is what the drawing in three dimensions has to hold: 1888 mm³, from -5 to 4.6 mm.

use std::path::PathBuf;
use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20240108)
 (general (thickness 1.6))
 (gr_poly (pts (xy 0 0) (xy 40 0) (xy 40 20) (xy 30 20) (xy 30 30) (xy 0 30)) (layer "Edge.Cuts"))
 (footprint "X:U" (layer "F.Cu") (at 10 10) (property "Reference" "U1") (property "Value" "x")
  (fp_rect (start -2 -2) (end 2 2) (layer "F.CrtYd"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu")))
 (footprint "X:C" (layer "B.Cu") (at 20 10) (property "Reference" "C1") (property "Value" "x")
  (fp_rect (start -2 -2) (end 2 2) (layer "B.CrtYd"))
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu")))
 (footprint "X:H" (layer "F.Cu") (at 4 26) (property "Reference" "H1") (property "Value" "x") (attr exclude_from_pos_files exclude_from_bom)
  (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu")))
)
"#;
const PARTS: &str = "U1,3,,\nC1,5,1,\n";
const CASE: &str = "inside,-1,-1,41,31,8,7,\nlow,15,5,25,15,3,6,\nscrew,4,26,,,,,3\n";

struct Dir(PathBuf);
impl Dir {
    fn say(&self, board: &str, parts: &str, case: &str, args: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(self.0.join("p.csv"), format!("Reference,Height mm,Through mm,Opening\n{parts}")).unwrap();
        std::fs::write(self.0.join("c.csv"), format!("Kind,X1,Y1,X2,Y2,Above mm,Below mm,Hole mm\n{case}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["enclosure", "b.kicad_pcb", "p.csv", "c.csv"]).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}

#[test]
fn row_75_a_board_in_three_dimensions_and_in_its_case() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-enclosure-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let (code, said) = d.say(BOARD, PARTS, CASE, &["--clear", "1", "--stl", "b.stl"]);
    assert!(code == 0 && said.contains("5.00 mm, 3 mm high in 8 mm") && said.contains("1.00 mm, 5 mm high in 6 mm") && said.contains("a hole of 3.2 mm, 0.00 mm beside it"), "{code} {said}");
    // The volume inside of all faces: the sum over them of a . (b x c) / 6. A face that looks the wrong way would spoil it.
    let stl = std::fs::read_to_string(d.0.join("b.stl")).unwrap();
    let v: Vec<[f64; 3]> = stl.lines().filter_map(|l| l.strip_prefix("vertex ")).map(|l| { let n: Vec<f64> = l.split(' ').map(|n| n.parse().unwrap()).collect(); [n[0], n[1], n[2]] }).collect();
    let volume: f64 = v.chunks(3).map(|t| (t[0][0] * (t[1][1] * t[2][2] - t[1][2] * t[2][1]) - t[0][1] * (t[1][0] * t[2][2] - t[1][2] * t[2][0]) + t[0][2] * (t[1][0] * t[2][1] - t[1][1] * t[2][0])) / 6.).sum();
    assert!((volume - 1888.).abs() < 1e-3, "{volume}");
    let (low, high) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |b, p| (b.0.min(p[2]), b.1.max(p[2])));
    assert!((low + 5.).abs() < 1e-9 && (high - 4.6).abs() < 1e-9 && stl.starts_with("solid board") && stl.trim_end().ends_with("endsolid board"));

    // What does not fit, one thing at a time.
    for (parts, case, clear, why) in [
        (PARTS.replace("U1,3", "U1,7.5"), CASE.to_string(), "1", "[FAIL]        U1 has 1 mm over it: 0.50 mm"),
        (PARTS.replace("C1,5", "C1,5.5"), CASE.into(), "1", "[FAIL]        C1 has 1 mm over it: 0.50 mm"),
        (PARTS.replace("C1,5,1", "C1,5,2.5"), CASE.into(), "1", "[FAIL]        C1 has 1 mm under its leads: 0.50 mm"),
        (PARTS.into(), CASE.replace("41,31", "40.5,31"), "1", "[FAIL]        Board is at least 1 mm from the walls: 0.50 mm"),
        (PARTS.into(), CASE.replace("screw,4,26", "screw,4,25.8"), "1", "0.20 mm beside it"),
        (PARTS.into(), CASE.replace("screw,4,26", "screw,30,5"), "1", "there is no hole there"),
    ] {
        let (code, said) = d.say(BOARD, &parts, &case, &["--clear", clear]);
        assert!(code == 3 && said.contains(why), "{why}: {code} {said}");
    }
    // A round board is no hole for a screw, and a round cutout in it is one.
    let circle = |r: f64| format!("(gr_circle (center 50 50) (end {} 50) (layer \"Edge.Cuts\"))", 50. + r);
    let round = |more: &str| format!("(kicad_pcb (version 20240108) (general (thickness 1.6)) {}{more}\n (footprint \"X:U\" (layer \"F.Cu\") (at 60 50) (property \"Reference\" \"U1\") (property \"Value\" \"x\") (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\"))))\n", circle(20.));
    let around = "inside,0,0,100,100,8,7,\nscrew,50,50,,,,,3\n";
    let (code, said) = d.say(&round(""), "U1,3,,\n", around, &[]);
    assert!(code == 3 && said.contains("there is no hole there"), "{code} {said}");
    assert_eq!(d.say(&round(&circle(1.6)), "U1,3,,\n", around, &[]).0, 0);
    // A component beside the case is one that reaches out of it, when that is said.
    let out = BOARD.replace("(at 10 10)", "(at 0 10)");
    assert_eq!(d.say(&out, PARTS, CASE, &[]).0, 3);
    assert_eq!(d.say(&out, &PARTS.replace("U1,3,,", "U1,3,,yes"), CASE, &[]).0, 0);
    // A courtyard with a curve in it was taken for as large as its straight lines.
    let curve = BOARD.replacen("(pad \"1\" smd", "(fp_curve (pts (xy 2 -2) (xy 30 -2) (xy 30 2) (xy 2 2)) (layer \"F.CrtYd\"))\n  (pad \"1\" smd", 1);
    let (code, said) = d.say(&curve, PARTS, CASE, &[]);
    assert!(code == 5 && said.contains("U1 fits into the case") && said.contains("not understood"), "{code} {said}");
    // Without a height, or without how far the leads reach, there is no pass.
    let (code, said) = d.say(BOARD, "U1,3,,\n", CASE, &[]);
    assert!(code == 5 && said.contains("C1 fits into the case"), "{code} {said}");
    assert_eq!(d.say(BOARD, &PARTS.replace("C1,5,1", "C1,5,"), CASE, &[]).0, 5);
    assert_eq!(d.say(&BOARD.replace("Edge.Cuts", "Dwgs.User"), PARTS, CASE, &[]).0, 5);
    for (p, c) in [("U9,1,,\n", CASE), ("U1,-1,,\n", CASE), (PARTS, "low,0,0,1,1,1,1,\n"), (PARTS, "inside,0,0,0,30,8,7,\n")] {
        assert_eq!(d.say(BOARD, p, c, &[]).0, 2, "{p} {c}");
    }
    std::fs::remove_dir_all(&d.0).ok();
}

type Tri = [[f64; 3]; 3];

/// A box of twelve triangles that look outwards, or inwards when it is a hollow.
fn cuboid(a: [f64; 3], b: [f64; 3], hollow: bool) -> Vec<Tri> {
    let ([x, y, z], [u, v, w]) = (a, b);
    let faces = [
        [[x, y, w], [u, y, w], [u, v, w], [x, v, w]],
        [[x, v, z], [u, v, z], [u, y, z], [x, y, z]],
        [[x, y, z], [u, y, z], [u, y, w], [x, y, w]],
        [[u, y, z], [u, v, z], [u, v, w], [u, y, w]],
        [[u, v, z], [x, v, z], [x, v, w], [u, v, w]],
        [[x, v, z], [x, y, z], [x, y, w], [x, v, w]],
    ];
    faces.iter().flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]]).map(|t| if hollow { [t[0], t[2], t[1]] } else { t }).collect()
}

fn stl(all: &[Tri]) -> String {
    let facets: String = all.iter().map(|t| format!("facet normal 0 0 0\nouter loop\n{}endloop\nendfacet\n", t.iter().map(|p| format!("vertex {} {} {}\n", p[0], p[1], p[2])).collect::<String>())).collect();
    format!("solid case\n{facets}endsolid case\n")
}

fn binary(all: &[Tri]) -> Vec<u8> {
    let mut out = vec![b' '; 80];
    out.extend((all.len() as u32).to_le_bytes());
    for t in all {
        out.extend([0u8; 12]);
        t.iter().flatten().for_each(|v| out.extend((*v as f32).to_le_bytes()));
        out.extend([0u8; 2]);
    }
    out
}

/// The board of above in a closed case with walls of 2 mm. In the file of the case y goes up, so the board lies from 0 to 40 and from -30 to 0, and from 0 to
/// 1.6 in height. By hand: the hollow goes from -1 to 41, from -31 to 1 and from -7 to 9.6. That leaves 1 mm around the board, 5 mm over
/// U1, whose top is at 4.6, and 2 mm under C1, whose end is at -5.
#[test]
fn row_75_a_board_in_the_model_of_its_case_and_on_a_page_that_turns() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-enclosure-model-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    let shell = [cuboid([-3., -33., -9.], [43., 3., 11.6], false), cuboid([-1., -31., -7.], [41., 1., 9.6], true)].concat();
    let say = |board: &str, parts: &str, files: &[&str], args: &[&str]| {
        std::fs::write(d.0.join("b.kicad_pcb"), board).unwrap();
        std::fs::write(d.0.join("p.csv"), format!("Reference,Height mm,Through mm,Opening,X1 mm,Y1 mm,X2 mm,Y2 mm\n{parts}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["enclosure", "b.kicad_pcb", "p.csv"]).args(files).args(args).current_dir(&d.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let model = |all: &[Tri]| std::fs::write(d.0.join("case.stl"), stl(all)).unwrap();
    let parts = "U1,3,,,,,,\nC1,5,1,,,,,\n";
    let one = ["case.stl"];
    let near = ["--clear", "1"];
    model(&shell);
    let (code, said) = say(BOARD, parts, &one, &["--clear", "1", "--view", "v.html"]);
    assert!(code == 0 && said.contains("[PASS]        U1 is 1 mm clear of the case") && said.contains("[PASS]        C1 leads is 1 mm clear"), "{code} {said}");
    // The page has the box of U1 in its place, the case, and what draws them.
    let page = std::fs::read_to_string(d.0.join("v.html")).unwrap();
    let u1 = page.split_once("\"name\":\"U1\"").unwrap().1.split_once("\"body\":[").unwrap().1.split_once(']').unwrap().0;
    let n: Vec<f64> = u1.split(',').map(|v| v.parse().unwrap()).collect();
    let reach = |k: usize| n.iter().skip(k).step_by(3).fold((f64::INFINITY, f64::NEG_INFINITY), |b, v| (b.0.min(*v), b.1.max(*v)));
    assert!(n.len() == 108 && reach(0) == (8., 12.) && reach(1) == (-12., -8.) && reach(2) == (1.6, 4.6), "{u1}");
    assert!(page.contains("\"name\":\"case.stl\"") && page.contains("function scene(") && !page.contains("http"));
    // The same case in numbers and not in words.
    std::fs::write(d.0.join("case.stl"), binary(&shell)).unwrap();
    let (code, said) = say(BOARD, parts, &one, &near);
    assert_eq!(code, 0, "{said}");
    model(&shell);
    // The case half a millimetre too near, on top and at the side, and beside the board.
    for (shift, why) in [("0,0,-4.5", "[FAIL]        U1 is 1 mm clear of the case: case.stl comes too near"), ("0,0,1.5", "[FAIL]        C1 is 1 mm clear of the case"), ("0.5,0,0", "[FAIL]        Board is 1 mm clear of the case around its edge, and in it: case.stl comes too near"), ("100,0,0", "it reaches out of the case")] {
        let (code, said) = say(BOARD, parts, &one, &["--clear", "1", "--shift", shift]);
        assert!(code == 3 && said.contains(why), "{shift}: {code} {said}");
    }
    // A post of its own under C1, 0.5 mm away; a support that touches the board; and a pin through the hole of H1, whose corners are 1.41 mm from its
    // middle at 4, 26, and then beside it.
    let post = |a: [f64; 3], b: [f64; 3]| std::fs::write(d.0.join("post.stl"), stl(&cuboid(a, b, false))).unwrap();
    let two = ["case.stl", "post.stl"];
    post([19., -11., -7.], [21., -9., -5.5]);
    let (code, said) = say(BOARD, parts, &two, &near);
    assert!(code == 3 && said.contains("C1 is 1 mm clear of the case: post.stl comes too near"), "{code} {said}");
    assert_eq!(say(BOARD, parts, &two, &["--clear", "0.4"]).0, 0);
    post([1., -3., -7.], [3., -1., 0.]);
    let (code, said) = say(BOARD, parts, &two, &near);
    assert_eq!(code, 0, "{said}");
    post([3., -27., -7.], [5., -25., 3.]);
    let (code, said) = say(BOARD, parts, &two, &near);
    assert_eq!(code, 0, "{said}");
    post([4., -27., -7.], [6., -25., 3.]);
    let (code, said) = say(BOARD, parts, &two, &near);
    assert!(code == 3 && said.contains("[FAIL]        Board is 1 mm clear"), "{code} {said}");
    // A block without a hollow, a case with a facet missing, and a floor with a roof and no walls.
    model(&cuboid([-3., -33., -9.], [43., 3., 11.6], false));
    let (code, said) = say(BOARD, parts, &one, &near);
    assert!(code == 3 && said.contains("it lies in the material of the case"), "{code} {said}");
    model(&shell[1..]);
    let (code, said) = say(BOARD, parts, &one, &near);
    assert!(code == 5 && said.contains("has gaps"), "{code} {said}");
    let floor = cuboid([-3., -33., -9.], [43., 3., -7.], false);
    model(&[floor.clone(), cuboid([-3., -33., 9.6], [43., 3., 11.6], false)].concat());
    let (code, said) = say(BOARD, parts, &one, &near);
    assert!(code == 5 && said.contains("no wall on one side"), "{code} {said}");
    // A tray whose walls end at 4 mm: U1 stands out of it, and may when the table says so.
    model(&[floor, cuboid([-3., -33., -7.], [-1., 3., 4.], false), cuboid([41., -33., -7.], [43., 3., 4.], false), cuboid([-1., -33., -7.], [41., -31., 4.], false), cuboid([-1., 1., -7.], [41., 3., 4.], false)].concat());
    let (code, said) = say(BOARD, parts, &one, &near);
    assert!(code == 3 && said.contains("[FAIL]        U1 is 1 mm clear of the case: it reaches out of the case"), "{code} {said}");
    assert_eq!(say(BOARD, &parts.replace("U1,3,,,", "U1,3,,yes,"), &one, &near).0, 0);
    // U1 at the edge: its courtyard goes 1 mm into the wall, and its true body stays 0.5 mm away, also when the footprint is turned.
    model(&shell);
    let slim = ["--clear", "0.4"];
    let edge = BOARD.replace("(at 10 10)", "(at 0 10)");
    let turned = BOARD.replace("(at 10 10)", "(at 0 10 90)");
    let body = |b: &str| parts.replace("U1,3,,,,,,", &format!("U1,3,,,{b}"));
    assert_eq!(say(&edge, parts, &one, &slim).0, 3);
    let (code, said) = say(&edge, &body("-0.5,-2,2,2"), &one, &slim);
    assert_eq!(code, 0, "{said}");
    assert_eq!(say(&edge, &body("-2,-0.5,2,2"), &one, &slim).0, 3);
    let (code, said) = say(&turned, &body("-2,-0.5,2,2"), &one, &slim);
    assert_eq!(code, 0, "{said}");
    assert_eq!(say(&edge, &body("-2,,2,2"), &one, &slim).0, 2);
    // A plug that is 9 mm high over the board, where there are 8 mm, against the model and against the table of the free room.
    let plug = |high: &str| std::fs::write(d.0.join("a.csv"), format!("Name,X1,Y1,X2,Y2,From mm,To mm\nPlug,30,5,35,9,0,{high}\n")).unwrap();
    std::fs::write(d.0.join("c.csv"), format!("Kind,X1,Y1,X2,Y2,Above mm,Below mm,Hole mm\n{CASE}")).unwrap();
    let with = ["--clear", "1", "--also", "a.csv"];
    plug("9");
    let (code, said) = say(BOARD, parts, &one, &with);
    assert!(code == 3 && said.contains("[FAIL]        Plug is 1 mm clear of the case"), "{code} {said}");
    let (code, said) = say(BOARD, parts, &["c.csv"], &with);
    assert!(code == 3 && said.contains("[FAIL]        Plug has 1 mm over and under it: -1.00 mm"), "{code} {said}");
    plug("5");
    let (code, said) = say(BOARD, parts, &["c.csv", "case.stl"], &with);
    assert_eq!(code, 0, "{said}");
    // What is no model, a shift of nothing, and no case at all.
    std::fs::write(d.0.join("bad.stl"), "solid case\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\n").unwrap();
    let none: [&str; 0] = [];
    for (files, args) in [(&["bad.stl"][..], &none[..]), (&["c.csv"][..], &["--shift", "1,1,1"][..]), (&["case.stl"][..], &["--shift", "1,1"][..]), (&none[..], &none[..]), (&["case.stl"][..], &["--view", "v.txt"][..])] {
        assert_eq!(say(BOARD, parts, files, args).0, 2, "{files:?} {args:?}");
    }
    std::fs::remove_dir_all(&d.0).ok();
}
