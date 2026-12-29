//! Jobs 40 "Netlist out to a layout tool" and 37 "Assign footprints", each from a schematic file through the command to what a
//! person reads: the words, the exit code and the saved file read back.
//!
//! The real files are those of the Glasgow Interface Explorer revC3 (0BSD) in tests/data/real-kicad: its schematic, the netlist
//! that KiCad 10.0.8 wrote for it, and its board, whose 257 footprints stand in for a library: each is the whole footprint, as
//! KiCad copied it into the board. The numbers were counted with a Python reader of its own that shares no code with Voltage:
//! 257 components, 251 nets, 1063 pins, 25 nets with one pin (all marked no-connect), and pads and pins agree for all 257.
//! Of the 257, 69 name the project's own library "Glasgow" and 188 one of KiCad's. The small boards are made up here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use voltage::netlist::Netlist;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("voltage-pcb-{name}-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, text: impl AsRef<[u8]>) -> &Dir {
        std::fs::create_dir_all(self.0.join(name).parent().unwrap()).unwrap();
        std::fs::write(self.0.join(name), text).unwrap();
        self
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The exit code and all that was said. No KiCad of this computer takes part: `library` is all there is.
fn voltage(args: &[&str], at: &Path, library: &str) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).env("KICAD_FOOTPRINTS", library).env("HOME", at).output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn real(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/real-kicad/glasgow-revC3").join(name)
}

/// 5 V, a divider 10k over 22k with its middle called FB, all with footprints and all pins joined.
fn divider(d: &Dir, name: &str, more: &[&str]) {
    let mut args = vec!["draw", name,
        "place Conn_2 at 50.8,50.8 mirror y value in footprint Conn:Pin_2", "place R at 76.2,54.61 value 10k footprint Res:R_0603", "place R at 76.2,67.31 value 22k footprint Res:R_0603",
        "wire J1.1 R1.1", "wire R1.2 R2.1", "label FB at 76.2,60.96", "wire R2.2 55.88,71.12 J1.2", "power +5V at R1.1", "power GND at R2.2"];
    args.extend(more);
    let (code, said) = voltage(&args, &d.0, "none");
    assert!(code < 2, "{said}");
}

#[test]
fn row_40_the_real_schematic_goes_out_as_kicad_writes_it_and_reads_back() {
    let d = Dir::new("real");
    let (code, said) = voltage(&["netlist", &real("glasgow.kicad_sch").to_string_lossy(), "--to", "g.net"], &d.0, "none");
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("glasgow.kicad_sch: 257 components, 251 nets, 1063 pins.\n"), "{said}");
    assert!(said.contains("Read back from the file: 257 components with value and footprint, 251 nets and 1063 pins, all as in the schematic."), "{said}");
    assert!(said.contains("Marked as joined to nothing: ") && !said.contains("[FAIL]") && !said.contains("[not checked]"), "{said}");
    // The saved file against the one that KiCad wrote for the same schematic: every net by its name with its pins and their
    // kinds, every part with its value, its footprint, its symbol, its sheet and its numbers.
    let ours = Netlist::read(&std::fs::read_to_string(d.0.join("g.net")).unwrap()).unwrap();
    let theirs = Netlist::read(&std::fs::read_to_string(real("kicad-cli-10.0.8.net")).unwrap()).unwrap();
    let pins = |n: &Netlist| n.nets.iter().map(|(k, v)| { let mut v: Vec<_> = v.iter().map(|p| (p.part.clone(), p.pin.clone(), p.kind.clone())).collect(); v.sort(); (k.clone(), v) }).collect::<BTreeMap<_, _>>();
    let (a, b) = (pins(&ours), pins(&theirs));
    assert_eq!((b.len(), b.values().map(Vec::len).sum::<usize>()), (251, 1063));
    for (name, p) in &b {
        assert_eq!(a.get(name), Some(p), "net {name}");
    }
    assert_eq!(a.len(), b.len());
    let parts = |n: &Netlist| n.parts.iter().map(|p| { let mut ids = p.ids.clone(); ids.sort(); (p.name.clone(), (p.value.clone(), p.footprint.clone(), p.symbol.clone(), p.sheet.clone(), p.path.clone(), ids)) }).collect::<BTreeMap<_, _>>();
    let (a, b) = (parts(&ours), parts(&theirs));
    assert_eq!(b.len(), 257);
    for (name, p) in &b {
        assert_eq!(a.get(name), Some(p), "part {name}");
    }
    assert_eq!(a.len(), b.len());
    // A file that is there is not written over.
    let (code, said) = voltage(&["netlist", &real("").to_string_lossy(), "--to", "g.net"], &d.0, "none");
    assert!(code == 2 && said.contains("it is there already"), "{code} {said}");
}

#[test]
fn row_40_what_a_board_would_miss_is_said() {
    // By hand: J1.1 R1.1 on +5V, R1.2 R2.1 on /FB, R2.2 J1.2 on GND. 3 parts, 3 nets, 6 pins.
    let d = Dir::new("said");
    divider(&d, "a.kicad_sch", &[]);
    let (code, said) = voltage(&["netlist", "a.kicad_sch", "--to", "a.net"], &d.0, "none");
    assert!(code == 0 && said.starts_with("a.kicad_sch: 3 components, 3 nets, 6 pins."), "{code} {said}");
    let n = Netlist::read(&std::fs::read_to_string(d.0.join("a.net")).unwrap()).unwrap();
    let on = |net: &str| n.nets[net].iter().map(|p| format!("{}.{}", p.part, p.pin)).collect::<Vec<_>>();
    assert_eq!((on("+5V"), on("/FB"), on("GND")), (vec!["J1.1".into(), "R1.1".into()], vec!["R1.2".into(), "R2.1".into()], vec!["J1.2".to_string(), "R2.2".into()]));
    assert_eq!(n.parts.iter().map(|p| (p.name.as_str(), p.value.as_str(), p.footprint.as_str())).collect::<Vec<_>>(), [("J1", "in", "Conn:Pin_2"), ("R1", "10k", "Res:R_0603"), ("R2", "22k", "Res:R_0603")]);
    // R3 has no footprint, and its pin 2 is joined to nothing. A flag on the pin says that this is meant.
    divider(&d, "b.kicad_sch", &["place R at 101.6,54.61 value 1k", "wire R3.1 R1.1"]);
    let (code, said) = voltage(&["netlist", "b.kicad_sch", "--to", "b.net"], &d.0, "none");
    assert!(code == 3 && said.contains("No footprint, so the layout tool cannot place it: R3.") && said.contains("not marked with a no-connect flag: R3 pin 2.") && said.contains("Written: b.net"), "{code} {said}");
    voltage(&["draw", "b.kicad_sch", "no-connect R3.2", "footprint R3 Res:R_0603"], &d.0, "none");
    let (code, said) = voltage(&["netlist", "b.kicad_sch"], &d.0, "none");
    assert!(code == 0 && said.contains("Marked as joined to nothing: R3 pin 2."), "{code} {said}");
    // Two parts of one reference: nothing is written. The second R1 is made by hand in the file, as KiCad allows it.
    let text = std::fs::read_to_string(d.0.join("a.kicad_sch")).unwrap();
    d.file("c.kicad_sch", text.replace("\"R2\"", "\"R1\""));
    let (code, said) = voltage(&["netlist", "c.kicad_sch", "--to", "c.net"], &d.0, "none");
    assert!(code == 3 && said.contains("one part of them: R1 (10k and 22k).") && said.contains("Nothing was written"), "{code} {said}");
    assert!(!d.0.join("c.net").exists());
    // No number yet, no symbol in the file, a bus.
    d.file("d.kicad_sch", text.replace("\"R2\"", "\"R?\""));
    let (code, said) = voltage(&["netlist", "d.kicad_sch", "--to", "d.net"], &d.0, "none");
    assert!(code == 3 && said.contains("run voltage annotate first: R? (22k)") && !d.0.join("d.net").exists(), "{code} {said}");
    d.file("e.kicad_sch", text.replacen("(lib_id \"Quarter:Conn_2\")", "(lib_id \"Quarter:Gone\")", 1));
    let (code, said) = voltage(&["netlist", "e.kicad_sch", "--to", "e.net"], &d.0, "none");
    assert!(code == 5 && said.contains("holds no symbol for J1 of e.kicad_sch") && !d.0.join("e.net").exists(), "{code} {said}");
    let end = text.rfind(')').unwrap();
    let bus = "(bus (pts (xy 10 10) (xy 20 10)) (uuid \"b\"))";
    d.file("f.kicad_sch", format!("{}{bus}(label \"D[0..7]\" (at 10 10 0) (uuid \"l\")))\n", &text[..end]));
    let (code, said) = voltage(&["netlist", "f.kicad_sch", "--to", "f.net"], &d.0, "none");
    assert!(code == 5 && said.contains("does not follow buses") && !d.0.join("f.net").exists(), "{code} {said}");
    // A bus that names no lines joins nothing, as in the real schematic above, whose nets are those of KiCad's own netlist.
    d.file("f2.kicad_sch", format!("{}{bus})\n", &text[..end]));
    assert_eq!(voltage(&["netlist", "f2.kicad_sch"], &d.0, "none").0, 0);
    // Not a schematic, empty, nothing on it, and a file that is not there.
    d.file("g.kicad_sch", "").file("h.kicad_sch", "Version 4\nSHEET 1 880 680\n");
    for f in ["g.kicad_sch", "h.kicad_sch", "none.kicad_sch", "a.net"] {
        let (code, said) = voltage(&["netlist", f], &d.0, "none");
        assert!(code == 2 && !said.trim().is_empty(), "{f}: {code} {said}");
    }
}

/// The footprints of the real board as a library: LIB.pretty/NAME.kicad_mod, each the text that stands in the board.
fn library(to: &Dir, take: impl Fn(&str) -> bool) {
    let text = std::fs::read_to_string(real("glasgow.kicad_pcb")).unwrap();
    let root = voltage::kicad::parse(&text).unwrap();
    for f in root.all("footprint") {
        let Some((lib, name)) = f.at(1).split_once(':') else { continue };
        if take(lib) {
            to.file(&format!("lib/{lib}.pretty/{name}.kicad_mod"), &text[f.place()]);
        }
    }
}

#[test]
fn row_37_the_footprints_of_the_real_schematic_are_held_against_a_library() {
    let sch = real("glasgow.kicad_sch").to_string_lossy().into_owned();
    let d = Dir::new("lib");
    library(&d, |_| true);
    let (code, said) = voltage(&["footprints", &sch, "--library", "lib"], &d.0, "none");
    assert!(code == 0 && said.starts_with("All 257 checks passed\n"), "{code} {said}");
    assert!(said.contains("is not checked here: hold it against the data sheet"), "{said}");
    // Without the project's own library, 69 parts are open and the other 188 pass, and the whole does not.
    let d = Dir::new("part");
    library(&d, |l| l != "Glasgow");
    let (code, said) = voltage(&["footprints", &sch, "--to", "f.xlsx"], &d.0, &d.0.join("lib").to_string_lossy());
    assert!(code == 5 && said.contains("188 of 257 checks passed, 69 not checked") && said.contains("The library Glasgow is not on this computer"), "{code} {said}");
    assert!(d.0.join("f.xlsx").exists());
    // No library at all: nothing is judged.
    let (code, said) = voltage(&["footprints", &sch], &d.0, "none");
    assert!(code == 5 && said.contains("0 of 257 checks passed, 257 not checked") && said.contains("There is no KiCad footprint library on this computer"), "{code} {said}");
}

const R_0603: &str = "(footprint \"R_0603\" (pad \"1\" smd rect) (pad \"2\" smd rect))\n";

#[test]
fn row_37_a_footprint_that_does_not_fit_is_named() {
    let d = Dir::new("fit");
    divider(&d, "a.kicad_sch", &[]);
    d.file("lib/Res.pretty/R_0603.kicad_mod", R_0603).file("lib/Conn.pretty/Pin_2.kicad_mod", "(footprint \"Pin_2\" (pad \"1\" thru_hole rect) (pad \"2\" thru_hole oval) (pad \"\" np_thru_hole circle))\n");
    let go = || voltage(&["footprints", "a.kicad_sch", "--library", "lib"], &d.0, "none");
    let (code, said) = go();
    assert!(code == 0 && said.starts_with("All 3 checks passed"), "{code} {said}");
    // Assigned by the command, and held at once: pads A and K for the pins 1 and 2 of a resistor.
    let assign = |f: &str| assert!(voltage(&["draw", "a.kicad_sch", &format!("footprint R2 {f}")], &d.0, "none").0 < 2);
    d.file("lib/Res.pretty/Diode.kicad_mod", "(footprint \"Diode\" (pad \"A\" smd rect) (pad \"K\" smd rect))\n");
    assign("Res:Diode");
    let (code, said) = go();
    assert!(code == 3 && said.contains("[FAIL]        R2: Res:Diode, no pad for pin 1, 2; its pads A, K have no pin.") && said.contains("1 of 3 checks failed"), "{code} {said}");
    assign("Res:R_9999");
    let (code, said) = go();
    assert!(code == 3 && said.contains("R2: the library Res has no footprint R_9999."), "{code} {said}");
    assign("R_0603");
    let (code, said) = go();
    assert!(code == 3 && said.contains("R2: R_0603 is not LIBRARY:FOOTPRINT"), "{code} {said}");
    // One pad too many can be meant, and a person looks at it: it is no PASS.
    d.file("lib/Res.pretty/Three.kicad_mod", "(footprint \"Three\" (pad \"1\" smd rect) (pad \"2\" smd rect) (pad \"MP\" smd rect))\n");
    assign("Res:Three");
    let (code, said) = go();
    assert!(code == 5 && said.contains("The symbol has no pin for pad MP") && said.contains("2 of 3 checks passed, 1 not checked"), "{code} {said}");
    // A file of the library that was cut off, at every byte: never a PASS for R1 and R2.
    assign("Res:R_0603");
    for at in 0..R_0603.len() - 1 {
        d.file("lib/Res.pretty/R_0603.kicad_mod", &R_0603[..at]);
        let (code, said) = go();
        assert!(code == 5 && said.contains("1 of 3 checks passed, 2 not checked"), "cut at {at}: {code} {said}");
    }
    // The project's own table comes first, and a place it names that is not there is said.
    d.file("mine/R_0603.kicad_mod", R_0603).file("fp-lib-table", "(fp_lib_table (version 7)\n  (lib (name \"Res\")(type \"KiCad\")(uri \"${KIPRJMOD}/mine\")(options \"\")(descr \"\"))\n)\n");
    let (code, said) = go();
    assert!(code == 0, "{code} {said}");
    d.file("fp-lib-table", "(fp_lib_table (lib (name \"Res\")(type \"KiCad\")(uri \"${ELSEWHERE}/mine\")))");
    let (code, said) = go();
    assert!(code == 5 && said.contains("a place that this computer does not name"), "{code} {said}");
}
