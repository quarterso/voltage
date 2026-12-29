//! `voltage footprints SCHEMATIC.kicad_sch`: the footprint of every part, held against a footprint library that is on this
//! computer: that it is there, and that its pad numbers are the pin numbers of the symbol.
//!
//! The library is that of the installed KiCad, or a folder that is named with --library, and the project's own `fp-lib-table`
//! comes first, as in KiCad. Without a library nothing is judged. Whether the land pattern fits the part that is bought is
//! never judged here: that is in the data sheet of the part.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quarter_board::node::parse;
use quarter_report::{Answer, Report, Source, Verdict};
use serde_json::json;

use crate::board_check::sorted;
use crate::netlist::{load, Loaded};

pub const USAGE: &str = "usage: voltage footprints SCHEMATIC.kicad_sch|PROJECT [--library FOLDER] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         holds the footprint of every part against the footprint library of the KiCad on this computer (or FOLDER, which holds NAME.pretty folders) and the project's fp-lib-table: it is there, and its pads have the numbers of the symbol's pins; assign one with voltage draw FILE \"footprint R1 LIBRARY:NAME\"; exit codes: 0 all fit, 2 could not run, 3 one does not fit or is missing, 5 something not checked";

/// Where footprints are looked for.
#[derive(Debug, Clone, Default)]
pub struct Library {
    /// The folder of the NAME.pretty folders.
    pub folder: Option<PathBuf>,
    /// The folder of the project, for its own fp-lib-table.
    pub project: Option<PathBuf>,
}

/// The footprints of the installed KiCad, which lie beside its symbols. KICAD_FOOTPRINTS can name another folder.
pub fn installed() -> Option<PathBuf> {
    let f = match std::env::var_os("KICAD_FOOTPRINTS") {
        Some(f) => PathBuf::from(f),
        None => quarter_board::library::folder()?.with_file_name("footprints"),
    };
    f.is_dir().then_some(f)
}

/// Why a footprint has no pads to look at: it is wrong, or nobody can say here.
#[derive(Debug, Clone, PartialEq)]
pub enum No {
    Wrong(String),
    Unknown(String),
}

impl Library {
    /// The library of this computer, for a schematic in this folder.
    pub fn here(project: Option<&Path>) -> Library {
        // "board.kicad_sch" without a folder lies here, and its folder is "".
        Library { folder: installed(), project: project.map(|p| if p.as_os_str().is_empty() { PathBuf::from(".") } else { p.to_path_buf() }) }
    }

    /// The folder of a library by its name, the project's own table first.
    fn find(&self, lib: &str) -> Result<PathBuf, No> {
        let unknown = |why: String| Err(No::Unknown(why));
        if let Some(dir) = &self.project {
            let table = dir.join("fp-lib-table");
            if table.exists() {
                let text = quarter_report::read_text(&table, crate::csv::LARGEST_CAPTURE).map_err(|e| No::Unknown(format!("The project's fp-lib-table was not read: {e}")))?;
                let root = parse(&text).map_err(|e| No::Unknown(format!("The project's fp-lib-table was not read: {e}")))?;
                let row = root.all("lib").find(|l| l.one("name").is_some_and(|n| n.at(1) == lib));
                if let Some(row) = row {
                    let say = |k: &str| row.one(k).map_or(String::new(), |n| n.at(1).to_string());
                    if say("type") != "KiCad" {
                        return unknown(format!("The library {lib} of the project is of the type {}, which Voltage does not read", say("type")));
                    }
                    let uri = say("uri");
                    // The folder that the path is from, and the path. What the file wrote is looked at before the disk is.
                    let (mut from, mut path) = (dir.as_path(), uri.as_str());
                    if let Some((name, rest)) = uri.strip_prefix("${").and_then(|u| u.split_once('}')).filter(|(n, _)| *n == "KIPRJMOD" || n.starts_with("KICAD") && n.ends_with("FOOTPRINT_DIR")) {
                        if name != "KIPRJMOD" {
                            let Some(f) = &self.folder else { return unknown(format!("The library {lib} lies in ${{{name}}}, and there is no KiCad footprint library on this computer")) };
                            from = f;
                        }
                        path = rest.trim_start_matches(['/', '\\']);
                    }
                    if path.contains("${") {
                        return unknown(format!("The library {lib} lies in {uri}, a place that this computer does not name"));
                    }
                    let Some(at) = quarter_engine::reach::near(from, path) else {
                        return unknown(format!("The library {lib} lies in {uri}, on another computer or another drive. Voltage does not go there because a file says so. Copy the library into the project"));
                    };
                    return if at.is_dir() { Ok(at) } else { unknown(format!("The library {lib} is not where the project's fp-lib-table says")) };
                }
            }
        }
        let Some(f) = &self.folder else { return unknown("There is no KiCad footprint library on this computer. Install KiCad, or name a folder with --library".into()) };
        let at = f.join(format!("{lib}.pretty"));
        if at.is_dir() { Ok(at) } else { unknown(format!("The library {lib} is not on this computer, and the project's fp-lib-table does not name it")) }
    }

    /// The numbers of the pads of "LIBRARY:NAME".
    pub fn pads(&self, footprint: &str) -> Result<BTreeSet<String>, No> {
        let text = self.text(footprint)?;
        let root = parse(&text).map_err(|e| No::Unknown(format!("The library file of {footprint} is damaged: {e}")))?;
        Ok(root.all("pad").map(|p| p.at(1).trim().to_string()).filter(|p| !p.is_empty()).collect())
    }

    /// The library file of "LIBRARY:NAME", which holds a footprint.
    pub fn text(&self, footprint: &str) -> Result<String, No> {
        if footprint.contains("${") {
            return Err(No::Unknown(format!("{footprint} holds a text variable, which Voltage does not fill in")));
        }
        let plain = |s: &str| !s.is_empty() && !s.contains(['/', '\\', ':']) && s != "." && s != "..";
        let Some((lib, name)) = footprint.split_once(':').filter(|(l, n)| plain(l) && plain(n)) else {
            return Err(No::Wrong(format!("{footprint} is not LIBRARY:FOOTPRINT, such as Resistor_SMD:R_0603_1608Metric")));
        };
        let file = self.find(lib)?.join(format!("{name}.kicad_mod"));
        if !file.is_file() {
            return Err(No::Wrong(format!("the library {lib} has no footprint {name}")));
        }
        let text = quarter_report::read_file(&file, crate::csv::LARGEST_CAPTURE).map_err(|e| No::Unknown(format!("{} was not read: {e}", file.display())))?;
        let text = String::from_utf8_lossy(&text).into_owned();
        let holds = parse(&text).map(|r| matches!(r.name(), "footprint" | "module")).map_err(|e| No::Unknown(format!("The library file of {footprint} is damaged: {e}")))?;
        if !holds {
            return Err(No::Unknown(format!("The library file of {footprint} holds no footprint")));
        }
        Ok(text)
    }

    /// Holds the pins of a part against its footprint: the answer, and what to read about it.
    pub fn hold(&self, footprint: &str, pins: &BTreeSet<String>) -> (Answer, String) {
        if footprint.trim().is_empty() {
            return (Answer::Crossed, "no footprint is assigned".into());
        }
        let pads = match self.pads(footprint) {
            Ok(p) => p,
            Err(No::Wrong(why)) => return (Answer::Crossed, why),
            Err(No::Unknown(why)) => return (Answer::NotChecked(format!("{}.", why.trim_end_matches('.'))), footprint.into()),
        };
        let list = |of: Vec<&String>| sorted(of.into_iter().cloned()).join(", ");
        let (without, spare): (Vec<_>, Vec<_>) = (pins.difference(&pads).collect(), pads.difference(pins).collect());
        if !without.is_empty() {
            let also = if spare.is_empty() { String::new() } else { format!("; its pads {} have no pin", list(spare)) };
            return (Answer::Crossed, format!("{footprint}, no pad for pin {}{also}", list(without)));
        }
        if pins.is_empty() {
            return (Answer::NotChecked("The symbol has no pin, so there is nothing to hold the pads against.".into()), footprint.into());
        }
        if !spare.is_empty() {
            return (Answer::NotChecked(format!("The symbol has no pin for pad {}, so it stays without a net. Look whether that is meant, as for a mounting pad.", list(spare))), footprint.into());
        }
        (Answer::Held, format!("{footprint}, pads {}", list(pads.iter().collect())))
    }
}

/// Every part of a schematic that is on the board, by its name: its footprint, and the answer.
pub fn check(l: &Loaded, lib: &Library) -> Vec<Verdict> {
    let mut pins: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    l.list.nets.values().flatten().for_each(|p| _ = pins.entry(&p.part).or_default().insert(p.pin.clone()));
    let none = BTreeSet::new();
    l.list.parts.iter().map(|p| {
        let (answer, found) = lib.hold(&p.footprint, pins.get(p.name.as_str()).unwrap_or(&none));
        Verdict { place: vec![p.name.clone()], what: "Footprint".into(), value: None, found, least: None, most: None, unit: String::new(), answer }
    }).collect()
}

/// What cannot be held at all, as the report has it.
pub fn left_out(l: &Loaded) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = l.found.wrong().into_iter().map(|(why, who)| (who.join(", "), why.to_string())).collect();
    if !l.found.lost.is_empty() {
        out.push((l.found.lost.join(", "), "the file holds no symbol for it, so its pins are not known".into()));
    }
    out.extend(l.found.forms.iter().map(|f| (f.clone(), "its units name different footprints, and only the first was held".into())));
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let file = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let (mut opts, mut folder) = (crate::cmd::Opts::default(), None);
    while let Some(a) = args.next() {
        if a == "--library" {
            folder = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?));
        } else if !opts.take(&a, &mut args)? {
            return Err(USAGE.into());
        }
    }
    if let Some(f) = folder.as_ref().filter(|f| !f.is_dir()) {
        return Err(format!("{} is not a folder", f.display()));
    }
    let l = load(Path::new(&file))?;
    let mut lib = Library::here(l.path.parent());
    if folder.is_some() {
        lib.folder = folder;
    }
    let verdicts = check(&l, &lib);
    if verdicts.is_empty() {
        return Err(format!("{} has no component on the board", l.name));
    }
    let r = Report {
        title: format!("{}: footprints", l.name),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} components held against {}.", verdicts.len(), lib.folder.as_ref().map_or("no library: none is on this computer".into(), |f| f.display().to_string())),
        places: vec!["Component".into()],
        limits: verdicts.len(),
        verdicts,
        skipped: left_out(&l),
        how: vec!["A footprint fits when it is in the library and its pads have exactly the numbers of the symbol's pins. A pad without a pin is for a person to look at.".into()],
        sources: l.files.iter().map(|(n, b)| Source { name: n.clone(), sha256: quarter_report::sha256(b) }).collect(),
        last_word: "This report compares pad numbers. That the land pattern is the one of the part you buy, and that pin 1 is where its data sheet has it, is for the engineer.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n", r.headline(), r.summary);
    r.verdicts.iter().filter(|v| v.answer == Answer::Crossed).for_each(|v| words += &format!("[FAIL]        {}: {}.\n", v.place[0], v.found));
    // One line for each reason: on a computer without the library it is the same for all.
    let mut open: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    r.verdicts.iter().filter(|v| !v.answer.why().is_empty()).for_each(|v| open.entry(v.answer.why()).or_default().push(format!("{} ({})", v.place[0], v.found)));
    open.iter().for_each(|(why, who)| words += &format!("[not checked] {why} {}: {}.\n", who.len(), who.join(", ")));
    r.skipped.iter().for_each(|(who, why)| words += &format!("[not checked] {who}: {why}.\n"));
    if !l.found.aside.is_empty() {
        words += &format!("Not on the board, so not held: {}.\n", l.found.aside.join(", "));
    }
    words += "That the land pattern fits the part you buy is not checked here: hold it against the data sheet.\n";
    let rows: Vec<_> = r.verdicts.iter().map(|v| json!({"component": v.place[0], "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = json!({"schematic": l.name, "library": lib.folder.as_ref().map(|f| f.display().to_string()), "headline": r.headline(), "exit_code": r.exit_code(), "components": rows, "left_out": r.skipped.iter().map(|s| json!({"what": s.0, "why": s.1})).collect::<Vec<_>>()});
    opts.end(&r, &words, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Unix "//folder" is the plain folder, so a library that is found shows that the disk was asked.
    #[test]
    #[cfg(unix)]
    fn a_library_on_the_network_is_refused_before_the_disk_is_asked() {
        let d = std::env::temp_dir().join(format!("voltage-fp-reach-{}", std::process::id()));
        std::fs::create_dir_all(d.join("mine")).unwrap();
        let find = |uri: &str| {
            std::fs::write(d.join("fp-lib-table"), format!("(fp_lib_table (lib (name \"A\")(type \"KiCad\")(uri \"{uri}\")(options \"\")(descr \"\")))")).unwrap();
            Library { folder: None, project: Some(d.clone()) }.find("A")
        };
        assert_eq!(find("${KIPRJMOD}/mine"), Ok(d.join("mine")));
        assert_eq!(find(&d.join("mine").display().to_string()), Ok(d.join("mine")), "a whole path on this computer");
        for uri in [format!("/{}", d.join("mine").display()), "//host/share/mine".into(), "Z:/mine".into()] {
            assert!(matches!(find(&uri), Err(No::Unknown(why)) if why.contains("another computer")), "{uri}");
        }
        let _ = std::fs::remove_dir_all(d);
    }
}
