//! What the pages of a schematic show: the numbers above it, and all of its texts. KiCad is asked for the
//! same numbers. The texts are painted with the font of the window, and measured.

use std::path::{Path, PathBuf};

use quarter_board::Doc;
use quarter_plan::{Look, Plan, Shape, draw};
use voltage::plan::{Count, aside, count, letter, read, text_room, whole};
use voltage::rest::rest;

const BOARD: &str = include_str!("../../../crates/board/tests/first_board.txt");
const FONT: &[u8] = include_bytes!("../../../crates/kit/assets/fonts/Geist-Regular.ttf");

#[path = "../../../crates/board/tests/ask/mod.rs"]
mod ask;

fn drawn(lines: &[&str]) -> Doc {
    let mut d = Doc::new();
    lines.iter().for_each(|l| _ = d.say(l).unwrap_or_else(|e| panic!("{l}: {e}")));
    d
}

fn first_board() -> Doc {
    drawn(&BOARD.lines().filter(|l| !l.starts_with("//")).collect::<Vec<_>>())
}

fn alone(_: &str) -> Option<String> {
    None
}

#[test]
fn the_first_board_has_seven_components_and_four_nets() {
    let d = first_board();
    assert_eq!(count(d.text(), &alone), Ok(Count { components: 7, off_board: 0, nets: 4, sheets: 1 }));
    // A pin with a no-connect flag, and one that nobody connected, are no nets. One with a label is.
    let mut d = first_board();
    for l in ["place Conn_3 at 190.5,76.2", "no-connect J3.1", "label SPARE at J3.2"] {
        d.say(l).unwrap();
    }
    assert_eq!(count(d.text(), &alone), Ok(Count { components: 8, off_board: 0, nets: 5, sheets: 1 }));
}

#[test]
fn where_nets_cannot_be_followed_there_is_no_number() {
    let d = first_board();
    let why = |t: &str| count(t, &alone).unwrap_err();
    let with = |more: &str| d.text().replace("\t(sheet_instances", &format!("{more}\n\t(sheet_instances"));
    let bus = "\t(bus (pts (xy 10.16 10.16) (xy 20.32 10.16)) (stroke (width 0) (type default)) (uuid \"b\"))";
    assert!(why(&with(bus)).contains("bus"));
    let sheet = "\t(sheet (at 10.16 10.16) (size 10.16 10.16) (uuid \"s\") (property \"Sheetname\" \"Power\" (at 0 0 0)) (property \"Sheetfile\" \"power.kicad_sch\" (at 0 0 0)))";
    assert!(why(&with(sheet)).contains("power.kicad_sch"));
    // A sheet of a larger project, opened by itself: its nets go on elsewhere.
    let own = format!("(path \"/{}\"", d.root().uuid());
    assert!(why(&d.text().replace(&own, "(path \"/aaaa/bbbb\"")).contains("sheet of a larger project"));
    assert!(count("(kicad_pcb (version 20240108))", &alone).is_err() && count("", &alone).is_err());
}

#[test]
fn a_letter_is_never_wider_than_it_is_reckoned() {
    let face = ttf_parser::Face::parse(FONT, 0).unwrap();
    let cap = f32::from(face.capital_height().unwrap());
    let mut wide = vec![];
    for c in (' '..='~').chain("µΩ°±–…éüß".chars()) {
        let real = face.glyph_index(c).and_then(|g| face.glyph_hor_advance(g)).map_or(0., f32::from) / cap;
        assert!(letter(c) >= real, "{c:?} is {real:.2} wide and reckoned {:.2}", letter(c));
        // Nor much too wide, or a schematic would be shown smaller than it has to be.
        wide.push((letter(c) - real, c));
    }
    wide.sort_by(|a, b| b.0.total_cmp(&a.0));
    assert!(wide[0].0 <= 0.56, "reckoned too wide: {:?}", &wide[..12]);
}

/// The ink of a picture in millimetres, painted far larger than the room.
fn ink(p: &Plan) -> ((f32, f32), (f32, f32)) {
    const SCALE: f32 = 8.;
    let r = whole(p, false).unwrap();
    let at = ((r.0.0 + r.1.0) / 2., (r.0.1 + r.1.1) / 2.);
    let (w, h) = ((((r.1.0 - r.0.0) + 60.) * SCALE) as usize, (((r.1.1 - r.0.1) + 60.) * SCALE) as usize);
    // The painter leaves out what it thinks is out of sight, and here nothing is.
    let pic = draw(p, &Look { at, scale: SCALE, paper: [255; 3], lit: None, font: Some(FONT), inks: None }, w, h);
    let mut b = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for (x, y) in (0..pic.h).flat_map(|y| (0..pic.w).map(move |x| (x, y))).filter(|(x, y)| pic.at(*x, *y) != [255; 3]) {
        let q = ((x as f32 - pic.w as f32 / 2.) / SCALE + at.0, (y as f32 - pic.h as f32 / 2.) / SCALE + at.1);
        b = ((b.0.0.min(q.0), b.0.1.min(q.1)), (b.1.0.max(q.0), b.1.1.max(q.1)));
    }
    b
}

#[test]
fn a_fit_shows_every_text_on_all_four_sides() {
    let long = "WWWW MMMM 3.3 V out";
    let cases: Vec<(&str, Doc)> = vec![
        ("the first board", first_board()),
        ("a value at the right", drawn(&[&format!("place Conn_2 at 50.8,50.8 value \"{long}\"")])),
        ("a value at the left", drawn(&[&format!("place Conn_2 at 50.8,50.8 mirror y value \"{long}\"")])),
        ("a value above", drawn(&[&format!("place R at 50.8,50.8 rotate 90 value \"{long}\"")])),
        ("a label to the right", drawn(&["label WWWWMMMMWWWW at 50.8,50.8"])),
        ("a label up", drawn(&["label WWWWMMMMWWWW at 50.8,50.8 rotate 90"])),
        ("a label to the left", drawn(&["label WWWWMMMMWWWW at 50.8,50.8 rotate 180"])),
        ("a label down", drawn(&["label WWWWMMMMWWWW at 50.8,50.8 rotate 270"])),
        ("a power symbol", drawn(&["power WWWWMMMMWWWW at 50.8,50.8", "power GND_WWWWMMMM at 50.8,76.2"])),
    ];
    for (name, d) in &cases {
        let p = read(d.text()).unwrap().plan;
        let (a, b) = (ink(&p), whole(&p, false).unwrap());
        let over = [b.0.0 - a.0.0, b.0.1 - a.0.1, a.1.0 - b.1.0, a.1.1 - b.1.1].into_iter().fold(f32::MIN, f32::max);
        assert!(over < 0.2, "{name}: {over:.2} mm of ink beyond the room: ink {a:?}, room {b:?}");
        // The read-only view fits what the drawing says of itself.
        assert_eq!(p.room, b, "{name}");
        // And the room is not far larger than what is in it.
        let spare = [a.0.0 - b.0.0, a.0.1 - b.0.1, b.1.0 - a.1.0, b.1.1 - a.1.1].into_iter().fold(f32::MIN, f32::max);
        assert!(spare < 8., "{name}: {spare:.2} mm of nothing at one side");
    }
}

#[test]
fn no_text_of_the_first_board_lies_on_another() {
    let d = first_board();
    let p = read(d.text()).unwrap().plan;
    let texts: Vec<(&str, _)> = p.items.iter().filter_map(|i| match &i.shape { Shape::Text { text, .. } => Some((text.as_str(), voltage::plan::text_room(&i.shape)?)), _ => None }).collect();
    let mut bad = vec![];
    for (k, (a, r)) in texts.iter().enumerate() {
        for (b, s) in &texts[..k] {
            if r.0.0 < s.1.0 && s.0.0 < r.1.0 && r.0.1 < s.1.1 && s.0.1 < r.1.1 {
                bad.push(format!("{a} on {b}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// The voltages stand beside names and symbols at every size, on the first board and on others.
#[test]
fn a_voltage_never_covers_a_name_or_a_symbol() {
    const MORE: &[&str] = &[include_str!("../../../crates/board/tests/circuits/supply.txt"), include_str!("../../../crates/board/tests/circuits/amplifier.txt"), include_str!("../../../crates/board/tests/circuits/controller.txt"), include_str!("../../../crates/board/tests/circuits/bus.txt")];
    let library = quarter_board::library::folder().is_some();
    for (k, text) in [BOARD].iter().chain(MORE).enumerate() {
        if k > 0 && !library && text.contains(':') {
            continue;
        }
        let d = drawn(&text.lines().filter(|l| !l.starts_with("//") && !l.is_empty()).collect::<Vec<_>>());
        let p = read(d.text()).unwrap().plan;
        let r = rest(&d.wired(), &|_| None, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        let marks: Vec<_> = r.volts.iter().map(|(at, v, _)| ((at.0 as f32 / 10_000., at.1 as f32 / 10_000.), format!("{v:.2} V"))).collect();
        // Pixels in a millimetre: the smallest at which names can be read, the window of 1040, the one of 1360, and close.
        for zoom in [2.8_f32, 3.8, 6.7, 20.] {
            let high = (1.27 * zoom * 1.45).min(10.5) / 1.45 / zoom;
            let places = aside(&p, &marks, high);
            assert_eq!(places.len(), marks.len());
            let rooms: Vec<_> = places.iter().flatten().collect();
            let over = |a: &((f32, f32), (f32, f32)), b: &((f32, f32), (f32, f32))| a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1;
            for (n, r) in rooms.iter().enumerate() {
                // Wires are the layer 1, and may lie under a number.
                for i in p.items.iter().filter(|i| i.layer != 1) {
                    let (room, what) = match &i.shape { Shape::Text { text, .. } => (text_room(&i.shape).unwrap_or(i.room), text.as_str()), _ => (i.room, "a symbol") };
                    assert!(!over(r, &room), "circuit {k} at {zoom}: a voltage lies on {what}");
                }
                assert!(rooms[..n].iter().all(|s| !over(r, s)), "circuit {k} at {zoom}: two voltages");
            }
            if k == 0 {
                assert!(rooms.len() == marks.len() && marks.len() >= 3, "the first board at {zoom}: {} of {}", rooms.len(), marks.len());
            }
        }
    }
}

fn all_in(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    list.sort();
    for p in list {
        if p.is_dir() { all_in(&p, out) } else if p.extension().is_some_and(|e| e == "kicad_sch") { out.push(p) }
    }
}

/// The first board, and the files of other people in the folder KICAD_FILES, with all sheets beside them. KiCad is asked for the numbers.
#[test]
fn kicad_is_asked_for_the_numbers_above_a_schematic() {
    if !ask::asked() {
        return;
    }
    let d = first_board();
    ask::ask("count first board", "first board", &[("a.kicad_sch", d.text())], "[7,4]");
    let Some(folder) = std::env::var_os("KICAD_FILES").map(PathBuf::from).filter(|f| f.is_dir()) else { return println!("no files of other people are here") };
    let mut files = vec![];
    all_in(&folder, &mut files);
    let mut none = 0;
    for f in &files {
        let name = f.strip_prefix(&folder).unwrap().to_string_lossy().into_owned();
        let (Ok(text), Some(dir)) = (std::fs::read_to_string(f), f.parent()) else { continue };
        match count(&text, &|n| std::fs::read_to_string(dir.join(n)).ok()) {
            Err(_) => none += 1,
            Ok(c) => {
                let mut sheets = vec![];
                all_in(dir, &mut sheets);
                let more: Vec<(String, String)> = sheets.iter().filter(|s| *s != f).filter_map(|s| Some((s.strip_prefix(dir).ok()?.to_str()?.to_string(), std::fs::read_to_string(s).ok()?))).collect();
                let own = f.file_name().unwrap().to_str().unwrap();
                let all: Vec<(&str, &str)> = std::iter::once((own, text.as_str())).chain(more.iter().map(|(n, t)| (n.as_str(), t.as_str()))).collect();
                ask::ask("count files", &name, &all, &format!("[{},{}]", c.components - c.off_board, c.nets));
                let w = voltage::wired::read(&text, &|n| std::fs::read_to_string(dir.join(n)).ok()).unwrap();
                ask::ask("names files", &name, &all, &ask::names(&w));
            }
        }
    }
    println!("{} files, {none} without a number", files.len());
}
