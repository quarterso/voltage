//! Through the real program: the symbol and the footprint of one part, both from what its data sheet gives. By hand, for eight
//! pins with a pitch of 1.27, a span of 5.4 and pads of 1.55 by 0.6 mm: pin 1 at -2.7, -1.905, pin 4 at -2.7, 1.905, pin 5 across from it at
//! 2.7, 1.905 and pin 8 at 2.7, -1.905; the copper is 5.4 + 1.55 = 6.95 mm across and 3 * 1.27 + 0.6 = 4.41 mm down.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn land(&self, name: &str, table: &str, more: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("d.csv"), format!("Item,Value\n{}\n", table.replace("; ", "\n"))).unwrap();
        let mut args = vec!["land", "My.pretty", name, "d.csv"];
        args.extend(more);
        self.say(&args)
    }
    /// The middle and the size of each pad of a footprint that was made.
    fn pads(&self, name: &str) -> BTreeMap<String, ((f64, f64), (f64, f64))> {
        let text = std::fs::read_to_string(self.0.join(format!("My.pretty/{name}.kicad_mod"))).unwrap();
        let b = voltage::pcb::read(&format!("(kicad_pcb (version 20240108) {})", text.replacen("(layer \"F.Cu\")", "(layer \"F.Cu\") (at 0 0)", 1))).unwrap();
        b.feet[0].pads.iter().map(|p| (p.number.clone(), (p.mid, p.size))).collect()
    }
    /// Number, shape, place and size of each pad, from the lines of the file and without the reader of the program.
    fn lines(&self, name: &str) -> Vec<(String, String, [f64; 4])> {
        let text = std::fs::read_to_string(self.0.join(format!("My.pretty/{name}.kicad_mod"))).unwrap();
        let all: Vec<&str> = text.lines().map(str::trim).collect();
        let two = |line: &str, name: &str| -> [f64; 2] {
            let n: Vec<f64> = line.strip_prefix(name).and_then(|l| l.strip_suffix(')')).unwrap_or_else(|| panic!("{line}")).split_whitespace().map(|v| v.parse().unwrap()).collect();
            [n[0], n[1]]
        };
        all.iter().enumerate().filter(|(_, l)| l.starts_with("(pad ")).map(|(i, l)| {
            let words: Vec<&str> = l.split_whitespace().collect();
            let (at, size) = (two(all[i + 1], "(at "), two(all[i + 2], "(size "));
            (words[1].trim_matches('"').to_string(), words[3].to_string(), [at[0], at[1], size[0], size[1]])
        }).collect()
    }
}

const SOIC: &str = "Kind,dual; Pins,8; Pitch,1.27; Span,5.4; Pad length,1.55; Pad width,0.6; Body length,4.9; Body width,3.9; Courtyard,0.25; Source,Data sheet page 20";

#[test]
fn row_36_symbol_and_footprint_from_a_data_sheet() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-land-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    std::fs::write(d.0.join("pins.csv"), "Pin,Name,Type,Side,Shape\n1,OUTA,output,right,\n2,-INA,input,left,\n3,+INA,input,left,\n4,V-,power_in,bottom,\n5,+INB,input,left,\n6,-INB,input,left,\n7,OUTB,output,right,\n8,V+,power_in,top,\n").unwrap();
    let (code, said) = d.say(&["symbol", "My.kicad_sym", "AMP", "--pins", "pins.csv", "--footprint", "My:SO8"]);
    assert_eq!(code, 0, "{said}");
    let (code, said) = d.land("SO8", SOIC, &["--symbol", "My.kicad_sym:AMP"]);
    assert!(code == 0 && said.contains("8 pads, read back") && said.contains("6.95 mm across, 4.41 mm down") && said.contains("[PASS]"), "{code} {said}");
    let p = d.pads("SO8");
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
    for (n, at) in [("1", (-2.7, -1.905)), ("4", (-2.7, 1.905)), ("5", (2.7, 1.905)), ("8", (2.7, -1.905))] {
        assert!(near(p[n].0, at) && near(p[n].1, (1.55, 0.6)), "{n}: {:?}", p[n]);
    }
    let text = std::fs::read_to_string(d.0.join("My.pretty/SO8.kicad_mod")).unwrap();
    // The courtyard: 6.95 / 2 + 0.25 = 3.725, up to 3.73; 4.9 / 2 + 0.25 = 2.7.
    assert!(text.contains("(start -3.73 -2.7)") && text.contains("(end 3.73 2.7)") && text.contains("Data sheet page 20"), "{text}");

    // A part with a pad under it has one more than the symbol.
    let exposed = format!("{SOIC}; Exposed length,3.3; Exposed width,2.4");
    let (code, said) = d.land("SO8EP", &exposed, &["--symbol", "My.kicad_sym:AMP"]);
    assert!(code == 3 && said.contains("No pin of My.kicad_sym:AMP for pad 9"), "{code} {said}");
    let (code, said) = d.land("SO6", &SOIC.replace("Pins,8", "Pins,6"), &["--symbol", "My.kicad_sym:AMP"]);
    assert!(code == 3 && said.contains("No pad for pin 7, 8"), "{code} {said}");

    // Four sides, 16 pins at 0.5 mm: pin 5 is the first at the bottom, 9 at the right from below, 13 at the top from the right.
    let (code, said) = d.land("QFN16", "Kind,quad; Pins,16; Pitch,0.5; Span,2.9; Pad length,0.8; Pad width,0.25; Body length,3; Body width,3; Courtyard,0.25; Exposed length,1.7; Exposed width,1.7; Corner,0.25", &[]);
    assert_eq!(code, 0, "{said}");
    let q = d.pads("QFN16");
    assert!(q.len() == 17 && near(q["1"].0, (-1.45, -0.75)) && near(q["5"].0, (-0.75, 1.45)) && near(q["5"].1, (0.25, 0.8)) && near(q["9"].0, (1.45, 0.75)) && near(q["13"].0, (0.75, -1.45)) && near(q["17"].1, (1.7, 1.7)), "{q:?}");
    // A header, and a part of two pads.
    let (code, said) = d.land("H3", "Kind,row; Pins,3; Pitch,2.54; Hole,1; Pad length,1.7; Pad width,1.7; Body length,7.62; Body width,2.54; Courtyard,0.5", &[]);
    assert_eq!(code, 0, "{said}");
    assert!(near(d.pads("H3")["3"].0, (0., 2.54)) && std::fs::read_to_string(d.0.join("My.pretty/H3.kicad_mod")).unwrap().matches("(drill 1)").count() == 3);
    assert_eq!(d.land("H4", "Kind,row; Pins,3; Pitch,2.54; Hole,1; Pad length,1.7; Pad width,1.7; Body length,7.62; Body width,2.54; Courtyard,0.5; Exposed length,2; Exposed width,2", &[]).0, 2);
    assert_eq!(d.land("R0603", "Kind,dual; Pins,2; Span,1.65; Pad length,0.8; Pad width,0.95; Body length,0.85; Body width,1.6; Courtyard,0.25", &[]).0, 0);

    // What cannot be a land pattern, and a file that is there.
    for (from, to) in [("Pins,8", "Pins,7"), ("Pitch,1.27", "Pitch,0.5"), ("Span,5.4", "Span,1.5"), ("Span,5.4; ", ""), ("Kind,dual", "Kind,round"), ("Pad width,0.6", "Pad width,0"), ("Courtyard,0.25", "Courtyard,0.25; Hole,1"), ("Pitch,1.27", "Pitch,1.27 mm"), ("Span,5.4", "Span,5.4; Exposed length,2; Exposed width,4.5")] {
        let (code, said) = d.land("BAD", &SOIC.replace(from, to), &[]);
        assert_eq!(code, 2, "{to} {said}");
    }
    assert_eq!(d.land("SO8", SOIC, &[]).0, 2);
    assert!(!d.0.join("My.pretty/BAD.kicad_mod").exists());
    std::fs::remove_dir_all(&d.0).ok();
}

/// A fresh folder for one test.
fn dir(name: &str) -> Dir {
    let d = Dir(std::env::temp_dir().join(format!("voltage-land-{name}-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(&d.0).unwrap();
    d
}

fn same(is: &[f64; 4], want: [f64; 4]) -> bool {
    is.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// SOT-23: the pads are 0.95 mm apart where a side has three, and the sides are not the same. By hand, for a span of 2 mm: the left
/// pads are at x -1 and the right ones at 1; with 3 pins they are at y -0.95 and 0.95 on the left and 0 on the right, with 5 pins
/// the right ones are pin 4 at 0.95 and pin 5 at -0.95, and with 6 pins they are at 0.95, 0 and -0.95.
#[test]
fn row_36_a_sot_23_with_unequal_sides() {
    let d = dir("sot");
    let sot = |pins: usize| format!("Kind,sot; Pins,{pins}; Pitch,0.95; Span,2; Pad length,0.9; Pad width,0.6; Body length,2.9; Body width,1.3; Courtyard,0.25");
    for (pins, places) in [
        (3, &[(-1., -0.95), (-1., 0.95), (1., 0.)][..]),
        (5, &[(-1., -0.95), (-1., 0.), (-1., 0.95), (1., 0.95), (1., -0.95)][..]),
        (6, &[(-1., -0.95), (-1., 0.), (-1., 0.95), (1., 0.95), (1., 0.), (1., -0.95)][..]),
    ] {
        let name = format!("SOT{pins}");
        let (code, said) = d.land(&name, &sot(pins), &[]);
        // 2 + 0.9 = 2.9 mm across, 1.9 + 0.6 = 2.5 mm down.
        assert!(code == 0 && said.contains(&format!("{pins} pads, read back")) && said.contains("2.9 mm across, 2.5 mm down"), "{pins}: {code} {said}");
        let pads = d.lines(&name);
        assert_eq!(pads.len(), pins);
        for (k, (x, y)) in places.iter().enumerate() {
            assert!(pads[k].0 == (k + 1).to_string() && pads[k].1 == "rect" && same(&pads[k].2, [*x, *y, 0.9, 0.6]), "{pins}: {:?}", pads[k]);
        }
    }
    // Held against a transistor: its three pins have their pads, and those of a part with 5 pins do not.
    std::fs::write(d.0.join("pins.csv"), "Pin,Name,Type,Side,Shape\n1,B,input,left,\n2,E,passive,bottom,\n3,C,passive,top,\n").unwrap();
    assert_eq!(d.say(&["symbol", "My.kicad_sym", "NPN", "--pins", "pins.csv", "--reference", "Q"]).0, 0);
    let (code, said) = d.land("Q3", &sot(3), &["--symbol", "My.kicad_sym:NPN"]);
    assert!(code == 0 && said.contains("[PASS]"), "{code} {said}");
    let (code, said) = d.land("Q5", &sot(5), &["--symbol", "My.kicad_sym:NPN"]);
    assert!(code == 3 && said.contains("No pin of My.kicad_sym:NPN for pad 4, 5"), "{code} {said}");
    // Pads as wide as the pitch touch with 5 pins. With 3 pins the left ones are 1.9 mm apart and do not.
    assert_eq!(d.land("WIDE3", &sot(3).replace("Pad width,0.6", "Pad width,1"), &[]).0, 0);
    for bad in [sot(5).replace("Pad width,0.6", "Pad width,1"), sot(4), sot(7), sot(3).replace("Span,2", "Span,0.9"), sot(3).replace("; Pitch,0.95", ""), sot(3) + "; Rows,2"] {
        assert_eq!(d.land("BAD", &bad, &[]).0, 2, "{bad}");
    }
    assert!(!d.0.join("My.pretty/BAD.kicad_mod").exists());
    std::fs::remove_dir_all(&d.0).ok();
}

/// Balls. The last one of a full grid of 22 by 22 is AB22, as the data sheets of parts in such a package have it: 20 letters without
/// I, O, Q, S, X and Z, then AA and AB. By hand, 1 mm apart, the outer ones are 21 mm apart, so A1 is at -10.5, -10.5; J is the 9th
/// row, at 8 - 10.5 = -2.5, T the 16th, at 4.5, and AA the 21st, at 9.5.
#[test]
fn row_36_a_ball_grid_with_places_that_have_no_ball() {
    let d = dir("bga");
    const FULL: &str = "Kind,bga; Pins,484; Rows,22; Columns,22; Pitch,1; Pad diameter,0.5; Body length,23; Body width,23; Courtyard,1";
    let (code, said) = d.land("BGA484", FULL, &[]);
    assert!(code == 0 && said.contains("484 pads, read back") && said.contains("21.5 mm across, 21.5 mm down") && said.contains("ball A1 is at the upper left"), "{code} {said}");
    let all: BTreeMap<String, (String, [f64; 4])> = d.lines("BGA484").into_iter().map(|p| (p.0, (p.1, p.2))).collect();
    assert_eq!(all.len(), 484);
    for (name, x, y) in [("A1", -10.5, -10.5), ("A22", 10.5, -10.5), ("J9", -2.5, -2.5), ("T1", -10.5, 4.5), ("AA2", -9.5, 9.5), ("AB22", 10.5, 10.5)] {
        assert!(all[name].0 == "circle" && same(&all[name].1, [x, y, 0.5, 0.5]), "{name}: {:?}", all[name]);
    }
    assert!(!all.keys().any(|k| k.contains(['I', 'O', 'Q', 'S', 'X', 'Z'])), "{:?}", all.keys());

    // 4 rows and 6 columns, 0.5 mm apart: x from -1.25 to 1.25, y from -0.75 to 0.75. Without A1 and the block of 4 in the middle
    // there are 24 - 1 - 4 = 19 balls.
    const FEW: &str = "Kind,bga; Pins,19; Rows,4; Columns,6; Pitch,0.5; Pad diameter,0.25; Body length,2.2; Body width,3.2; Courtyard,0.5; Without,A1 B3..C4";
    let (code, said) = d.land("BGA19", FEW, &[]);
    assert_eq!(code, 0, "{said}");
    let few = d.lines("BGA19");
    let names: Vec<&str> = few.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(names, ["A2", "A3", "A4", "A5", "A6", "B1", "B2", "B5", "B6", "C1", "C2", "C5", "C6", "D1", "D2", "D3", "D4", "D5", "D6"]);
    assert!(same(&few[0].2, [-0.75, -0.75, 0.25, 0.25]) && same(&few[18].2, [1.25, 0.75, 0.25, 0.25]), "{few:?}");

    // Held against a symbol with the balls A1, A2, B1 and B2.
    std::fs::write(d.0.join("pins.csv"), "Pin,Name,Type,Side,Shape\nA1,IN,input,left,\nA2,OUT,output,right,\nB1,EN,input,left,\nB2,GND,power_in,bottom,\n").unwrap();
    assert_eq!(d.say(&["symbol", "My.kicad_sym", "SW", "--pins", "pins.csv"]).0, 0);
    let four = "Kind,bga; Pins,4; Rows,2; Columns,2; Pitch,0.4; Pad diameter,0.2; Body length,0.8; Body width,0.8; Courtyard,0.2";
    let (code, said) = d.land("BGA4", four, &["--symbol", "My.kicad_sym:SW"]);
    assert!(code == 0 && said.contains("[PASS]"), "{code} {said}");
    let (code, said) = d.land("BGA3", &(four.replace("Pins,4", "Pins,3") + "; Without,B2"), &["--symbol", "My.kicad_sym:SW"]);
    assert!(code == 3 && said.contains("No pad for pin B2"), "{code} {said}");

    // Tables that contradict themselves, and names that no ball has.
    for (from, to, why) in [
        ("Pins,19", "Pins,20", "are 19 balls, and Pins says 20"),
        ("A1 B3", "I1 B3", "\"I1\" is not a place"),
        ("A1 B3", "A7 B3", "\"A7\" is not a place"),
        ("A1 B3", "E1 B3", "\"E1\" is not a place"),
        ("B3..C4", "C4..B3", "upper left place"),
        ("Pad diameter,0.25", "Pad diameter,0.5", "would touch"),
        ("Body width,3.2", "Body width,2.2", "the body is not larger"),
        ("Rows,4", "Rows,4.5", "rows is a whole number"),
        ("Pitch,0.5", "Pitch,0.5; Pad width,0.25", "pad width is not for this kind"),
        ("Pitch,0.5", "Pitch,0.5; Corner,0.25", "corner is not for this kind"),
    ] {
        assert!(FEW.contains(from), "{from}");
        let (code, said) = d.land("BAD", &FEW.replace(from, to), &[]);
        assert!(code == 2 && said.contains(why), "{to}: {code} {said}");
    }
    assert!(!d.0.join("My.pretty/BAD.kicad_mod").exists());
    std::fs::remove_dir_all(&d.0).ok();
}
