//! `voltage power FOLDER` (row 127): the validation of a power supply in one report. The folder is the one of
//! `voltage converter` (efficiency, start and inrush, loop gain, ripple) with a `protection.csv` beside it: what each
//! protection did when it was tried. What a power validation has to have and the folder does not is Not checked.

use std::collections::BTreeSet;
use std::path::Path;

use quarter_report::{Answer, Verdict};

use crate::cmd::{number, verdict};
use crate::converter::spec::What;

pub const USAGE: &str = "usage: voltage power FOLDER [--need over-current,short-circuit,under-voltage] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the validation of a power supply: everything of voltage converter FOLDER, and protection.csv in the folder with Protection,Trip,Unit,Least,Most,Meter %,Should,Did. Protection is over-current, short-circuit, over-voltage, under-voltage or over-temperature; Trip is where it acted, or none when it did not; Meter % is how far the reading may be off; Should and Did are recovers or latches, for what happens when the fault is gone. A short circuit has no Trip. --need names the protections that have to be tried; efficiency, inrush, phase margin and gain margin always have to be in converter.txt; exit codes: 0 all held, 2 could not run, 3 a limit failed, 5 something not checked";

const FILE: &str = "protection.csv";
const KINDS: [&str; 5] = ["over-current", "short-circuit", "over-voltage", "under-voltage", "over-temperature"];
const AFTER: [&str; 2] = ["recovers", "latches"];

/// The units that a protection is measured in, in small letters.
fn units(kind: &str) -> &'static [&'static str] {
    match kind {
        // Per cent of the rated current or voltage is how many data sheets give it.
        "over-current" => &["a", "ma", "ka", "amp", "amps", "a dc", "adc", "%"],
        "over-temperature" => &["c", "°c", "℃", "degc", "deg c", "k", "f", "°f", "degf", "deg f"],
        _ => &["v", "mv", "kv", "volt", "volts", "v dc", "vdc", "%"],
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--need"])?;
    let [folder] = files.as_slice() else { return Err(USAGE.into()) };
    let need: Vec<String> = own.get("--need").map_or("over-current,short-circuit,under-voltage", String::as_str).split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    if let Some(n) = need.iter().find(|n| !KINDS.contains(&n.as_str())) {
        return Err(format!("--need: {n} is none of {}", KINDS.join(", ")));
    }
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.into());
    let c = crate::converter::converter(&whole)?;
    let mut r = crate::converter::out::report(&c, &opts.company);
    // What the specification has to ask for.
    let asks = |f: &dyn Fn(&What) -> bool| c.spec.wants.iter().any(|w| f(&w.what));
    let wanted = [
        ("Efficiency", asks(&|w| matches!(w, What::Efficiency { .. }))),
        ("Inrush current", asks(&|w| matches!(w, What::Inrush))),
        ("Phase margin", asks(&|w| matches!(w, What::PhaseMargin))),
        ("Gain margin", asks(&|w| matches!(w, What::GainMargin))),
    ];
    for (what, _) in wanted.iter().filter(|w| !w.1) {
        r.verdicts.push(verdict("converter.txt", *what, "", Answer::NotChecked("The specification has no limit for it.".into())));
    }
    let path = whole.join(FILE);
    let mut tried: BTreeSet<String> = BTreeSet::new();
    if Path::new(&path).is_file() {
        let name = path.display().to_string();
        let table = crate::table::read(&name, &["protection", "trip", "unit", "least", "most", "meter %", "should", "did"], &["protection", "trip", "unit", "least", "most", "meter %", "should", "did"])?;
        for row in &table.rows {
            let kind = table.get(row, "protection").to_lowercase();
            if !KINDS.contains(&kind.as_str()) {
                return Err(format!("{FILE}: \"{kind}\" is none of {}", KINDS.join(", ")));
            }
            if !tried.insert(kind.clone()) {
                return Err(format!("{FILE}: {kind} has two rows"));
            }
            let cell = |c: &str| number(FILE, &kind, c, table.get(row, c));
            let unit = table.get(row, "unit");
            let (least, most) = (cell("least")?, cell("most")?);
            let trip = table.get(row, "trip");
            if kind == "short-circuit" {
                if !trip.is_empty() || least.is_some() || most.is_some() {
                    return Err(format!("{FILE}: a short circuit has no Trip, Least or Most. Write the current limit as over-current"));
                }
            } else {
                let asked = format!("{kind} protection acts");
                let v = if trip.is_empty() {
                    verdict(FILE, asked, "", Answer::NotChecked("It was not tried yet.".into()))
                } else if trip.eq_ignore_ascii_case("none") {
                    verdict(FILE, asked, "it did not act", Answer::Crossed)
                } else if least.is_none() && most.is_none() {
                    verdict(FILE, asked, format!("{trip} {unit}"), Answer::NotChecked("The table has no Least and no Most for it.".into()))
                } else if unit.is_empty() {
                    verdict(FILE, asked, trip, Answer::NotChecked("Unit is empty, so nobody knows what the numbers are.".into()))
                } else if !units(&kind).contains(&unit.to_lowercase().as_str()) {
                    verdict(FILE, asked, format!("{trip} {unit}"), Answer::NotChecked(format!("{unit} is no unit for {kind} protection.")))
                } else {
                    let is = cell("trip")?.unwrap_or(f64::NAN);
                    match cell("meter %")?.filter(|m| *m >= 0.) {
                        None => verdict(FILE, asked, format!("{trip} {unit}"), Answer::NotChecked("The table does not say how far the meter may be off (Meter %).".into())),
                        Some(m) => {
                            let doubt = is.abs() * m / 100.;
                            let answer = quarter_report::limits::hold(is, doubt, least, most, &format!("The meter may be off by {doubt:.3} {unit}."));
                            let range = match (least, most) {
                                (Some(a), Some(b)) => format!("{a} to {b} {unit}"),
                                (Some(a), None) => format!("at least {a} {unit}"),
                                (None, Some(b)) => format!("at most {b} {unit}"),
                                (None, None) => String::new(),
                            };
                            verdict(FILE, format!("{asked}, {range}"), format!("{is} {unit}"), answer)
                        }
                    }
                };
                r.verdicts.push(v);
            }
            let (should, did) = (table.get(row, "should").to_lowercase(), table.get(row, "did").to_lowercase());
            if let Some(w) = [&should, &did].into_iter().find(|w| !w.is_empty() && !AFTER.contains(&w.as_str())) {
                return Err(format!("{FILE}: {kind}: \"{w}\" is none of {}", AFTER.join(", ")));
            }
            let asked = format!("{kind}: {} when the fault is gone", if should.is_empty() { "known behaviour" } else { should.as_str() });
            let answer = if should.is_empty() || did.is_empty() {
                Answer::NotChecked("Should or Did is empty.".into())
            } else if trip.is_empty() && kind != "short-circuit" {
                Answer::NotChecked("It was not tried yet, so nobody saw what it does after the fault.".into())
            } else if trip.eq_ignore_ascii_case("none") {
                Answer::NotChecked("It did not act, so there is nothing to come back from.".into())
            } else if should == did {
                Answer::Held
            } else {
                Answer::Crossed
            };
            r.verdicts.push(verdict(FILE, asked, if did.is_empty() { String::new() } else { format!("it {did}") }, answer));
        }
        r.sources.push(crate::cmd::source(FILE, &table.bytes));
        r.aside.retain(|a| a != FILE);
    }
    for n in need.iter().filter(|n| !tried.contains(*n)) {
        r.verdicts.push(verdict(FILE, format!("{n} protection"), "", Answer::NotChecked(format!("{FILE} has no row for it."))));
    }
    r.title = format!("{}: power validation", r.title);
    // A verdict of the converter has its value and its limits, and is written with them.
    let show = |v: &Verdict| if v.least.is_some() || v.most.is_some() { format!("Limit of {} {}: {}.\n", v.place.join(" "), v.what, v.range()) } else { String::new() };
    let more: String = r.verdicts.iter().map(show).collect::<String>() + &r.not_read.iter().map(|n| format!("[not checked] Not read: {n}\n")).collect::<String>();
    crate::cmd::finish(&opts, &r, &more)
}
