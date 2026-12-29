//! A real KiCad project, read by default: the Glasgow Interface Explorer revC3 (0BSD), in
//! `tests/data/real-kicad/glasgow-revC3/`. The numbers below were counted by `count.py` in that folder, a Python reader
//! that shares no code with Voltage, and are written down in `../data/real-kicad/RESULT.md`. A reader that drops a part,
//! a net, a sheet or a pin makes these tests fail. What they do not prove is in RESULT.md too.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3")
}

fn text(name: &str) -> String {
    String::from_utf8_lossy(&std::fs::read(dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))).into_owned()
}

/// The board: 272 footprints, of which 265 have a reference that is a part (the others are the logos and marks whose
/// reference is `REF**`), 192 nets that a person named, and 1024 pads on them.
#[test]
fn the_real_board_is_read_whole() {
    let d = voltage::kicad::read(&text("glasgow.kicad_pcb")).expect("the board is read");
    assert!(d.board);
    println!("VOLTAGE board: {} parts, {} named nets, {} pads on named nets", d.rows.len() - 1, d.nets.len(), d.pads.len());
    assert_eq!(d.rows.len() - 1, 265, "parts of the board");
    assert_eq!(d.nets.len(), 192, "named nets of the board");
    assert_eq!(d.pads.len(), 1024, "pads on named nets");
    // The parts list that comes out of it is one that Voltage's own parts-list reader takes.
    voltage::bom::read(&d.rows).unwrap_or_else(|e| panic!("{}", e.message));
    // The board has what no schematic has: seven fiducials (FID1 to FID6 and FID8) and the logo NONO_HANA.
    let refs: BTreeSet<&str> = d.rows[1..].iter().map(|r| r[0].as_str()).collect();
    assert_eq!(refs.iter().filter(|r| r.starts_with("FID")).count(), 7);
    assert!(refs.contains("NONO_HANA"));
}

/// The three sheets, each read alone with its own file: parts by reference, labels, and the sheets it shows.
#[test]
fn each_real_sheet_gives_its_parts_labels_and_sheets() {
    // (file, parts by property reference, distinct label names, boxes that point at other files)
    let counted: [(&str, usize, usize, &[&str]); 3] = [
        ("glasgow.kicad_sch", 95, 47, &["io_banks.kicad_sch"]),
        ("io_banks.kicad_sch", 27, 73, &["io_buffer.kicad_sch", "io_buffer.kicad_sch"]),
        ("io_buffer.kicad_sch", 68, 61, &[]),
    ];
    for (file, parts, labels, shows) in counted {
        let d = voltage::kicad::read(&text(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(!d.board, "{file}");
        println!("VOLTAGE {file}: {} parts, {} label names, shows {:?}", d.rows.len() - 1, d.nets.len(), d.sheets);
        assert_eq!(d.rows.len() - 1, parts, "{file}: parts");
        assert_eq!(d.nets.len(), labels, "{file}: label names");
        assert_eq!(d.sheets, shows, "{file}: sheets it shows");
    }
}

fn open(name: &str) -> Option<String> {
    std::fs::read(dir().join(name)).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The hierarchy over all sheets: io_buffer.kicad_sch is one file drawn twice, so its 68 parts are 136 on the board, and
/// the schematic as a whole has 257 distinct references (95 + 27 + 2 x 68, less one that is in two places).
#[test]
fn the_real_hierarchy_and_its_parts_are_followed() {
    let w = voltage::wired::read(&text("glasgow.kicad_sch"), &open).expect("the schematic is read with its sheets");
    println!("VOLTAGE hierarchy: {:?}, {} distinct references over all sheets, {} nets", w.sheets, w.units.iter().filter(|u| !u.name.starts_with('#')).map(|u| u.name.as_str()).collect::<BTreeSet<_>>().len(), w.nets.len());
    assert_eq!(w.sheets, ["/", "/IO_Banks/", "/IO_Banks/IO_Buffer_A/", "/IO_Banks/IO_Buffer_B/"]);
    let parts: BTreeSet<&str> = w.units.iter().map(|u| u.name.as_str()).filter(|n| !n.starts_with('#')).collect();
    assert_eq!(parts.len(), 257, "distinct references over all sheets");
    // All of them are on the board too.
    let board = voltage::kicad::read(&text("glasgow.kicad_pcb")).unwrap();
    let on: BTreeSet<&str> = board.rows[1..].iter().map(|r| r[0].as_str()).collect();
    let missing: Vec<&&str> = parts.iter().filter(|p| !on.contains(*p)).collect();
    assert!(missing.is_empty(), "in the schematic and not on the board: {missing:?}");
}

/// What KiCad 10.0.8 wrote for this schematic (`kicad-cli sch export netlist`, kept beside the files): each net a set of
/// part and pin.
fn kicad_netlist() -> Vec<BTreeSet<(String, String)>> {
    let text = text("kicad-cli-10.0.8.net");
    let nets = &text[text.find("(nets").unwrap()..];
    let quoted = |l: &str| l.split_once('"').and_then(|x| x.1.rsplit_once('"')).map(|x| x.0.replace("\\\"", "\"")).unwrap_or_default();
    let (mut all, mut part) = (vec![], String::new());
    for l in nets.lines().map(str::trim) {
        match l {
            "(net" => all.push(BTreeSet::new()),
            _ if l.starts_with("(ref ") => part = quoted(l),
            _ if l.starts_with("(pin ") => _ = all.last_mut().unwrap().insert((part.clone(), quoted(l))),
            _ => {}
        }
    }
    all
}

/// Voltage's nets against KiCad's own netlist for the same schematic: the same 251 nets, and every pin that Voltage puts
/// on a net is on the net that KiCad puts it on. The netlist is a file written once by KiCad 10.0.8 and kept here: this
/// run does not call KiCad (`kicad_wired.rs` does, where `kicad-cli` is).
#[test]
fn every_pin_of_the_real_schematic_is_on_the_net_that_kicad_wrote() {
    let w = voltage::wired::read(&text("glasgow.kicad_sch"), &open).unwrap();
    let theirs = kicad_netlist();
    assert_eq!(theirs.len(), 251, "nets of KiCad's netlist");
    let mut ours: BTreeMap<(String, String), BTreeSet<usize>> = BTreeMap::new();
    for u in w.units.iter().filter(|u| !u.name.starts_with('#')) {
        for p in &u.pins {
            ours.entry((u.name.clone(), p.number.clone())).or_default().insert(p.net);
        }
    }
    let (mut to, mut from, mut pins, mut bad): (HashMap<usize, usize>, HashMap<usize, usize>, usize, Vec<String>) = (HashMap::new(), HashMap::new(), 0, vec![]);
    for (k, net) in theirs.iter().enumerate() {
        for id in net {
            pins += 1;
            let Some(n) = ours.get(id) else {
                bad.push(format!("{}.{} is not here", id.0, id.1));
                continue;
            };
            for n in n {
                if *to.entry(k).or_insert(*n) != *n {
                    bad.push(format!("{}.{} is apart from {:?}", id.0, id.1, net.iter().next().unwrap()));
                }
                if *from.entry(*n).or_insert(k) != k {
                    bad.push(format!("{}.{} is joined to {:?}", id.0, id.1, theirs[from[n]].iter().next().unwrap()));
                }
            }
        }
    }
    println!("{pins} pins on {} nets of KiCad, {} wrong, buses: {}", theirs.len(), bad.len(), w.buses);
    assert!(pins > 1000, "the netlist has its pins: {pins}");
    assert!(bad.is_empty(), "{} wrong, the first: {:?}", bad.len(), &bad[..bad.len().min(8)]);
}

/// The sheets have 43 and 116 bus entries with one wire end on each (counted by a script from the text of the files). A wire goes on
/// into the bus there. The rule check once called all of them unconnected, and a supply missing that another sheet gives.
#[test]
fn the_rule_check_follows_a_wire_into_a_bus_and_a_supply_to_its_sheet() {
    use quarter_board::check::{Wrong, check_in, powered};
    let docs: Vec<(&str, quarter_board::Doc)> = ["glasgow.kicad_sch", "io_banks.kicad_sch", "io_buffer.kicad_sch"].map(|f| (f, quarter_board::Doc::read(text(f).as_bytes()).unwrap())).into();
    let supplies: BTreeSet<String> = docs.iter().flat_map(|d| powered(&d.1)).collect();
    println!("VOLTAGE supplies of the project: {supplies:?}");
    for ((file, d), entries) in docs.iter().zip([43, 116, 0]) {
        let root = d.root();
        let at: BTreeSet<_> = root.all("bus_entry").flat_map(|e| { let (a, s) = (e.spot(), e.one("size").unwrap()); [a, (a.0 + s.step(1), a.1 + s.step(2))] }).collect();
        assert_eq!(root.all("bus_entry").count(), entries, "{file}");
        let found = check_in(d, &supplies);
        found.iter().for_each(|f| println!("VOLTAGE {file}: {} {}", f.wrong.word(), f.text));
        assert!(!found.iter().any(|f| matches!(f.wrong, Wrong::WireEnds | Wrong::WireBeside) && at.contains(&f.at)), "{file}");
        assert!(!found.iter().any(|f| f.wrong == Wrong::NoPower && supplies.iter().any(|s| f.text.contains(&format!("net {s}.")))), "{file}");
    }
}
