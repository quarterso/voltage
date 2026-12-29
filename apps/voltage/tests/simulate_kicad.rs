//! Job 48 "Simulate a KiCad schematic", from a .kicad_sch file through the command to the numbers a person reads. The window is
//! driven in apps/voltage-ui/src/board.rs. The schematic is made up (tests/data/simulate); the numbers are by hand.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("voltage-simulate-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn voltage(args: &[&str], at: &Path) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(at).output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

const BOARD: &str = include_str!("data/simulate/board.kicad_sch");

fn with(more: &str) -> String {
    format!("{}{more}\n)\n", &BOARD[..BOARD.rfind(')').unwrap()])
}

#[test]
fn row_48_the_voltages_at_rest_and_the_nets_behind_a_chip_without_a_model() {
    let d = Dir::new("rest");
    d.put("board.kicad_sch", BOARD);
    let (code, said) = voltage(&["bring", "board.kicad_sch"], &d.0);
    let has = |start: &str, end: &str| said.lines().map(str::trim).any(|l| l.starts_with(start) && l.ends_with(end));
    // 5 V x 22k / 32k = 3.4375 V. The supply gives 5 V / 32k = 156.25 uA; what U1 takes is not in it, and U1 is named.
    assert!(code == 0 && said.starts_with("board: 3 components simulated, 1 not included."), "{code} {said}");
    assert!(has("FB ", " 3.4375 V") && has("supply +5V: 5 V, gives 156.25 u", "A"), "{said}");
    assert!(has("Not calculated: depends on U1 pin 3 (VO), and U1 is not simulated.", "Without a voltage for that reason: net REG."), "{said}");
    assert!(has("Not included, no simulation model: U1.", "") && !has("REG ", "V"), "{said}");
    // The circuit as a drawing says it too, so nobody reads the simulator's number for REG as a result.
    let (code, _) = voltage(&["bring", "board.kicad_sch", "--to", "board.asc"], &d.0);
    let asc = std::fs::read_to_string(d.0.join("board.asc")).unwrap();
    assert!(code == 0 && asc.contains("Without a voltage for that reason: net REG."), "{asc}");
}

#[test]
fn row_48_a_run_in_time_with_its_measurement_comes_from_the_text_on_the_sheet() {
    // 100 nF at FB. The divider seen from FB is 3.4375 V behind 10k || 22k = 6.875k, so tau = 687.5 us. It begins at 0 V, so at
    // 687.5 us it is at 3.4375 x (1 - 1/e) = 2.17291 V, and after 7 ms (10 tau) at 3.4373 V.
    let d = Dir::new("time");
    let c = "\t(symbol (lib_id \"Device:R\") (at 40.64 41.91 0) (unit 1) (uuid \"c\") (property \"Reference\" \"C1\") (property \"Value\" \"100nF\"))\n\t(wire (pts (xy 40.64 38.1) (xy 50.8 38.1)))\n\t(wire (pts (xy 40.64 45.72) (xy 50.8 45.72)))\n\t(text \".tran 0 7m 0 1u\\n.ic V(FB)=0\\n.meas tran atau FIND V(FB) AT=687.5u\" (at 20 20 0))\n\t(text \".noise V(FB) V1 dec 10 1 1k\" (at 20 30 0))";
    // The capacitor is a symbol of its own, with the pins of the resistor.
    let text = with(&c.replacen("Device:R", "Device:C", 1)).replacen("(symbol \"Device:R\" (symbol \"R_1_1\"", "(symbol \"Device:C\" (symbol \"C_1_1\" (pin passive line (at 0 3.81 0) (length 0) (name \"~\") (number \"1\")) (pin passive line (at 0 -3.81 0) (length 0) (name \"~\") (number \"2\"))))\n\t\t(symbol \"Device:R\" (symbol \"R_1_1\"", 1);
    d.put("board.kicad_sch", &text);
    let (code, said) = voltage(&["bring", "board.kicad_sch", "--to", "board.asc"], &d.0);
    assert!(code == 0 && said.contains("Commands on the sheet that were not taken along: .noise."), "{code} {said}");
    d.put("limits.txt", "atau value 2.170..2.176 V\nV(FB) max 3.436..3.438 V\n");
    let (code, said) = voltage(&["check", "board.asc", "--limits", "limits.txt"], &d.0);
    assert!(code == 0, "{code} {said}\n{}", std::fs::read_to_string(d.0.join("board.asc")).unwrap());
    // The same circuit against a limit that it breaks: it is really the run that is held.
    d.put("limits.txt", "atau value 2.2..2.3 V\n");
    assert_eq!(voltage(&["check", "board.asc", "--limits", "limits.txt"], &d.0).0, 3);
}

#[test]
fn row_48_what_cannot_be_followed_is_said() {
    let d = Dir::new("said");
    d.put("bus.kicad_sch", &with("\t(bus (pts (xy 10 10) (xy 20 10)) (uuid \"b\"))\n\t(label \"D[0..7]\" (at 10 10 0) (uuid \"l\"))"));
    let (_, said) = voltage(&["bring", "bus.kicad_sch"], &d.0);
    assert!(said.contains("The schematic has a bus, which Voltage does not follow."), "{said}");
    // A part whose symbol is not in the file was left out in silence, and the divider read as an open end.
    d.put("lost.kicad_sch", &BOARD.replacen("(lib_id \"Device:R\")", "(lib_id \"Device:Gone\")", 1));
    let (_, said) = voltage(&["bring", "lost.kicad_sch"], &d.0);
    assert!(said.contains("Not included, its symbol is not in the file: R1."), "{said}");
    // Cut off anywhere: refused, for the last bracket closes the whole.
    for at in (0..BOARD.trim_end().len()).step_by(37).chain([BOARD.trim_end().len() - 1]) {
        d.put("cut.kicad_sch", &BOARD[..at]);
        let (code, said) = voltage(&["bring", "cut.kicad_sch"], &d.0);
        assert!(code == 2 && said.contains("was not opened") && !said.contains("panicked"), "cut at {at}: {code} {said}");
    }
}
