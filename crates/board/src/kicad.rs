//! KiCad drawings (`.kicad_sch`, `.kicad_pcb`, version 6 and later): their parts and the names of their nets, to say
//! what changed on a board. Where things are drawn is left out, and whoever uses this says so.

use std::collections::{BTreeMap, BTreeSet};

pub use crate::node::{Node, parse};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drawing {
    /// Reference, value, footprint, part number, and "DNP" when it is marked do not fit, of each part, the header first: a
    /// parts list as Voltage's parts list reads one.
    pub rows: Vec<Vec<String>>,
    /// Everything else that stands beside a part, by its name on the board: every field by its own name, the symbol, and
    /// whether it is in the parts list and on the board. An empty field is not there.
    pub fields: BTreeMap<String, BTreeMap<String, String>>,
    /// Names of nets: labels of a schematic, or the nets of a board that a person named.
    pub nets: BTreeSet<String>,
    /// Other sheets this one shows as a box. Each is a file of its own.
    pub sheets: Vec<String>,
    pub board: bool,
    /// Of a board: what each named net joins.
    pub pads: Vec<Pad>,
}

/// A pad of a part, and the net that it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pad {
    pub part: String,
    pub pad: String,
    /// The name of the pin, such as "GPIO4", where the board has it.
    pub pin: String,
    pub net: String,
}

/// A net that a person named. The others say only which pad they begin at.
fn named(n: &str) -> bool {
    !n.is_empty() && !n.starts_with("Net-(") && !n.starts_with("unconnected-(")
}

/// The name under which `Drawing::fields` holds the `n`th row (from 1) of a schematic that has this reference.
pub fn key(reference: &str, n: usize) -> String {
    if n < 2 { reference.into() } else { format!("{reference}\t{n}") }
}

/// Reads a schematic or a board.
pub fn read(text: &str) -> Result<Drawing, String> {
    let root = parse(text)?;
    let mut d = Drawing { rows: vec![["Reference", "Value", "Footprint", "MPN", "DNP"].map(String::from).to_vec()], ..Drawing::default() };
    let property = |n: &Node, names: &[&str]| n.all("property").find(|p| names.iter().any(|x| p.at(1).eq_ignore_ascii_case(x))).map(|p| p.at(2).to_string()).unwrap_or_default();
    const NUMBER: &[&str] = &["MPN", "Part Number", "PartNumber", "Manufacturer Part Number", "Mfr. Part #", "MFR_PN", "Manufacturer_Part_Number", "LCSC Part", "LCSC"];
    // The fields of a part that are not in its row. What KiCad keeps for itself is no field of the part.
    let fields = |n: &Node, also: &[(&str, &str)]| {
        let number = n.all("property").map(|p| p.at(1)).find(|p| NUMBER.iter().any(|x| p.eq_ignore_ascii_case(x))).unwrap_or_default();
        let own = |p: &str| !["Reference", "Value", "Footprint", "Sheetname", "Sheetfile", "Sheet name", "Sheet file", "Intersheetrefs", "Intersheet References", number].contains(&p) && !p.starts_with("ki_");
        let said = n.all("property").filter(|p| own(p.at(1))).map(|p| (p.at(1), p.at(2)));
        said.chain(also.iter().copied()).filter(|(k, v)| !k.is_empty() && !matches!(v.trim(), "" | "~")).map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>()
    };
    let dnp = |yes: bool| if yes { "DNP".to_string() } else { String::new() };
    match root.name() {
        "kicad_sch" => {
            let (mut seen, mut units) = (BTreeSet::new(), BTreeSet::new());
            let mut each: Vec<(Vec<String>, BTreeMap<String, String>)> = vec![];
            for s in root.all("symbol") {
                let reference = property(s, &["Reference"]);
                // Power signs and drawing aids have a # and are no parts. A part of several units is drawn more than once.
                // A part that is not annotated ("R?") shares its name with others: each of them is a part. So is a second symbol
                // of the same name and unit: the name is used twice, and the second one is not to be lost.
                if reference.is_empty() || reference.starts_with('#') {
                    continue;
                }
                let unit = s.all("unit").next().map_or("1", |u| u.at(1)).to_string();
                let another_unit = units.insert((reference.clone(), unit));
                if !seen.insert(reference.clone()) && another_unit && !reference.ends_with('?') {
                    continue;
                }
                let says = |k: &str| s.all(k).next().is_none_or(|x| x.at(1) != "no");
                let word = |yes: bool| if yes { "yes" } else { "no" };
                let of = fields(s, &[("symbol", s.all("lib_id").next().map_or("", |l| l.at(1))), ("in the parts list", word(says("in_bom"))), ("on the board", word(says("on_board")))]);
                let fitted = !s.all("dnp").any(|x| matches!(x.at(1), "yes" | "true" | ""));
                each.push((vec![reference, property(s, &["Value"]), property(s, &["Footprint"]), property(s, NUMBER), dnp(!fitted)], of));
            }
            // The fields are by the name of the part; of parts that share one, by the place among the rows too (see `key`).
            each.sort_by(|a, b| a.0.cmp(&b.0));
            let mut nth: BTreeMap<String, usize> = BTreeMap::new();
            for (row, of) in each {
                let n = nth.entry(row[0].clone()).or_default();
                *n += 1;
                d.fields.insert(key(&row[0], *n), of);
                d.rows.push(row);
            }
            for kind in ["label", "global_label", "hierarchical_label"] {
                d.nets.extend(root.all(kind).map(|l| l.at(1).to_string()));
            }
            d.sheets = root.all("sheet").map(|s| property(s, &["Sheetfile", "Sheet file"])).filter(|s| !s.is_empty()).collect();
        }
        "kicad_pcb" => {
            d.board = true;
            for f in root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")) {
                // Version 8 writes properties; the ones before it wrote texts.
                let old = |kind: &str| f.all("fp_text").find(|t| t.at(1) == kind).map(|t| t.at(2).to_string()).unwrap_or_default();
                let or = |new: String, kind: &str| if new.is_empty() { old(kind) } else { new };
                let reference = or(property(f, &["Reference"]), "reference");
                if reference.is_empty() || reference.starts_with('#') || reference.contains('*') {
                    continue;
                }
                for p in f.all("pad") {
                    // "(net 3 "/IMU_CS")", and since version 10 without the number.
                    let net = p.all("net").next().map(|n| if n.at(2).is_empty() { n.at(1) } else { n.at(2) }).unwrap_or_default().trim_start_matches('/');
                    if named(net) {
                        d.pads.push(Pad { part: reference.clone(), pad: p.at(1).into(), pin: p.all("pinfunction").next().map(|n| n.at(1).to_string()).unwrap_or_default(), net: net.into() });
                    }
                }
                let marked = |w: &str| f.all("attr").any(|a| a.items().iter().any(|x| x.text() == w));
                d.fields.entry(reference.clone()).or_insert_with(|| fields(f, &[("in the parts list", if marked("exclude_from_bom") { "no" } else { "yes" })]));
                d.rows.push(vec![reference, or(property(f, &["Value"]), "value"), f.at(1).to_string(), property(f, NUMBER), dnp(marked("dnp"))]);
            }
            // Nets that nobody named say only which pad they begin at.
            d.nets = root.all("net").map(|n| n.at(2).trim_start_matches('/').to_string()).filter(|n| named(n)).chain(d.pads.iter().map(|p| p.net.clone())).collect();
        }
        _ => return Err("it is not a KiCad schematic or board of version 6 or later".into()),
    }
    d.rows[1..].sort();
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r##"(kicad_sch (version 20231120) (generator "eeschema")
  (lib_symbols (symbol "Device:R" (property "Reference" "R" (at 0 0 0))))
  (label "IMU_CS" (at 10 10 0)) (global_label "VBAT" (shape input) (at 1 1 0))
  (symbol (lib_id "Device:R") (at 1 2 0) (unit 1) (property "Reference" "R1" (at 0 0 0)) (property "Value" "4.7k \"1%\"" (at 0 0 0)) (property "Footprint" "Resistor_SMD:R_0402" (at 0 0 0)))
  (symbol (lib_id "Sensor:ICM") (property "Reference" "U3" (at 0 0 0)) (property "Value" "ICM-20602" (at 0 0 0)) (property "Footprint" "LGA-16" (at 0 0 0)) (property "MPN" "ICM-20602" (at 0 0 0)))
  (symbol (lib_id "Sensor:ICM") (unit 2) (property "Reference" "U3" (at 0 0 0)) (property "Value" "ICM-20602" (at 0 0 0)))
  (symbol (lib_id "power:GND") (property "Reference" "#PWR01" (at 0 0 0)) (property "Value" "GND" (at 0 0 0)))
  (sheet (at 0 0) (property "Sheetname" "Power" (at 0 0 0)) (property "Sheetfile" "power.kicad_sch" (at 0 0 0)))
)"##;

    #[test]
    fn a_schematic_gives_its_parts_nets_and_sheets() {
        let d = read(SHEET).unwrap();
        assert_eq!(d.rows[1..], [["R1", "4.7k \"1%\"", "Resistor_SMD:R_0402", "", ""], ["U3", "ICM-20602", "LGA-16", "ICM-20602", ""]].map(|r| r.map(String::from).to_vec()));
        assert_eq!(d.nets.iter().map(String::as_str).collect::<Vec<_>>(), ["IMU_CS", "VBAT"]);
        assert_eq!(d.sheets, ["power.kicad_sch"]);
    }

    #[test]
    fn a_board_of_either_age_gives_its_parts_and_named_nets() {
        let b = r#"(kicad_pcb (version 20240108) (net 0 "") (net 1 "/IMU_CS") (net 2 "Net-(U3-Pad1)")
          (footprint "Package_LGA:LGA-14" (layer "F.Cu") (property "Reference" "U3" (at 0 0)) (property "Value" "ICM-42688-P" (at 0 0)) (pad "12" smd rect (net 1 "/IMU_CS") (pinfunction "CS")) (pad "1" smd rect (net 2 "Net-(U3-Pad1)")))
          (footprint "R_0402" (layer "F.Cu") (fp_text reference "R1" (at 0 0)) (fp_text value "10k" (at 0 0))))"#;
        let d = read(b).unwrap();
        assert!(d.board && d.nets.iter().eq(["IMU_CS"]));
        assert_eq!(d.pads, [Pad { part: "U3".into(), pad: "12".into(), pin: "CS".into(), net: "IMU_CS".into() }]);
        assert_eq!(d.rows[1..], [["R1", "10k", "R_0402", "", ""], ["U3", "ICM-42688-P", "Package_LGA:LGA-14", "", ""]].map(|r| r.map(String::from).to_vec()));
    }

    #[test]
    fn a_part_that_is_not_fitted_and_its_other_fields_are_read() {
        let sch = r##"(kicad_sch (version 20231120)
          (symbol (lib_id "Device:D") (in_bom no) (on_board yes) (dnp yes) (property "Reference" "D1") (property "Value" "1N5817") (property "MfrNo" "1N5817-T") (property "LCSC" "C2480") (property "Datasheet" "~") (property "ki_keywords" "diode"))
          (symbol (lib_id "Device:R") (dnp no) (property "Reference" "R1") (property "Value" "1k") (property "MPN" "RC1") (property "LCSC" "C1"))
          (symbol (lib_id "Device:C") (property "Reference" "C1") (property "Value" "1n")))"##;
        let d = read(sch).unwrap();
        assert_eq!(d.rows[1..].iter().map(|r| (r[0].as_str(), r[3].as_str(), r[4].as_str())).collect::<Vec<_>>(), [("C1", "", ""), ("D1", "C2480", "DNP"), ("R1", "RC1", "")]);
        let of = |r: &str| d.fields[r].iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>();
        assert_eq!(of("D1"), ["MfrNo=1N5817-T", "in the parts list=no", "on the board=yes", "symbol=Device:D"]);
        // A second part number is a field like any other, so a change of it is not lost.
        assert_eq!(of("R1"), ["LCSC=C1", "in the parts list=yes", "on the board=yes", "symbol=Device:R"]);
        let pcb = r#"(kicad_pcb (footprint "D" (attr smd exclude_from_bom dnp) (property "Reference" "D1") (property "Value" "x")) (footprint "R" (attr smd) (property "Reference" "R1") (property "Value" "1k") (property "MouserNo" "603"))
          (footprint "Q" (fp_text reference "Q1") (fp_text value "y")))"#;
        let d = read(pcb).unwrap();
        assert_eq!(d.rows[1..].iter().map(|r| (r[0].as_str(), r[4].as_str(), d.fields[&r[0]]["in the parts list"].as_str())).collect::<Vec<_>>(), [("D1", "DNP", "no"), ("Q1", "", "yes"), ("R1", "", "yes")]);
        assert_eq!(d.fields["R1"]["MouserNo"], "603");
    }

    /// Units 1 and 2 of one part are one row. A second unit 1 of the same name is a second part.
    #[test]
    fn a_reference_used_twice_on_a_sheet_keeps_both_rows() {
        let s = |unit: u32, value: &str| format!("(symbol (lib_id \"Device:R\") (unit {unit}) (property \"Reference\" \"R1\") (property \"Value\" \"{value}\"))");
        let of = |text: String| read(&format!("(kicad_sch (version 20231120) {text})")).unwrap().rows.len() - 1;
        assert_eq!(of(s(1, "10k") + &s(2, "10k")), 1);
        assert_eq!(of(s(1, "10k") + &s(1, "")), 2);
    }

    #[test]
    fn a_broken_file_is_said_to_be() {
        assert!(read("(kicad_sch (symbol").unwrap_err().contains("ends before"));
        assert!(read("(kicad_sch \"a").unwrap_err().contains("no end"));
        assert!(read("EESchema Schematic File Version 4").unwrap_err().contains("bracket"));
        assert!(read("(other)").unwrap_err().contains("version 6"));
        assert!(read(&"(".repeat(100_000)).unwrap_err().contains("deeper"));
        assert!(read("").is_err());
    }
}
