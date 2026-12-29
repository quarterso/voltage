//! `voltage substances BOM.csv DECLARED.csv` (row 72): the restricted-substance declaration of a board from its BOM and what
//! the makers declare for each part, material by material.
//!
//! The limits are those of EU RoHS (2011/65/EU with 2015/863): 0.1 % by weight in every homogeneous material, 0.01 % for
//! cadmium. A part is inside only when every one of its materials says something about each of the ten substances. An
//! exemption is named and left to a person: whether it still holds is a question of law and of dates.
//!
//! `--only Pb` asks for one substance: the others are listed as not asked, and the result is no declaration for RoHS.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::verdict;

pub const USAGE: &str = "usage: voltage substances BOM.csv DECLARED.csv [--only Pb,Cd] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the RoHS substance declaration of a board. Every BOM line needs a part number. DECLARED.csv, from the declarations of the makers: MPN,Material,Substance,ppm,Exemption,Source. Material is one homogeneous material of the part, such as terminal plating; Substance is Pb, Hg, Cd, Cr6, PBB, PBDE, DEHP, BBP, DBP or DIBP; ppm is by weight in that material, <50 for less than 50. In its place the table can have a column %, or a column Amount with a unit in each cell, such as 0.08 % or 800 ppm. An amount of PbO, PbO2, Pb3O4, CdO, HgO or CrO3 is worked out as its metal, and each of these is listed; Source is the document it is from. Limits: 1000 ppm, and 100 ppm for Cd. --only asks for some of the substances, such as Pb or lead: the others are listed as not asked; exit codes: 0 every material of every part is inside, 2 could not run, 3 one is over with no exemption, 5 something is not declared, or rests on an exemption";

/// The ten substances with their limits in ppm.
pub const LIMITS: [(&str, f64); 10] = [("Pb", 1000.), ("Hg", 1000.), ("Cd", 100.), ("Cr6", 1000.), ("PBB", 1000.), ("PBDE", 1000.), ("DEHP", 1000.), ("BBP", 1000.), ("DBP", 1000.), ("DIBP", 1000.)];

/// How the ten are called in words.
const NAMES: [(&str, &str); 10] = [("Pb", "lead"), ("Hg", "mercury"), ("Cd", "cadmium"), ("Cr6", "hexavalent chromium"), ("PBB", "polybrominated biphenyls"), ("PBDE", "polybrominated diphenyl ethers"), ("DEHP", "dehp"), ("BBP", "bbp"), ("DBP", "dbp"), ("DIBP", "dibp")];

/// Oxides that a declaration may give in place of the metal that the limit is for, and how much of their weight the metal is.
/// Atomic weights: Pb 207.2, Cd 112.414, Hg 200.592, Cr 51.996, O 15.999.
const OXIDES: [(&str, &str, f64); 6] = [
    ("PbO", "Pb", 207.2 / (207.2 + 15.999)),
    ("PbO2", "Pb", 207.2 / (207.2 + 2. * 15.999)),
    ("Pb3O4", "Pb", 3. * 207.2 / (3. * 207.2 + 4. * 15.999)),
    ("CdO", "Cd", 112.414 / (112.414 + 15.999)),
    ("HgO", "Hg", 200.592 / (200.592 + 15.999)),
    ("CrO3", "Cr6", 51.996 / (51.996 + 3. * 15.999)),
];

/// The substances that --only names, or all ten.
fn asked(typed: Option<&String>) -> Result<Vec<(&'static str, f64)>, String> {
    let Some(typed) = typed else { return Ok(LIMITS.to_vec()) };
    let mut out: Vec<(&'static str, f64)> = vec![];
    for word in typed.split(',').map(str::trim) {
        let name = NAMES.iter().find(|n| n.0.eq_ignore_ascii_case(word) || n.1.eq_ignore_ascii_case(word)).ok_or_else(|| format!("--only: \"{word}\" is none of {}", LIMITS.map(|l| l.0).join(", ")))?;
        if !typed_before(&out, name.0) {
            out.extend(LIMITS.iter().find(|l| l.0 == name.0).copied());
        }
    }
    Ok(out)
}

fn typed_before(out: &[(&str, f64)], name: &str) -> bool {
    out.iter().any(|o| o.0 == name)
}

/// The most that a cell says in ppm, and whether it is an upper bound such as <50. The heading names the unit, and under Amount
/// each cell has its own.
fn amount(written: &str, column: &str) -> Option<(f64, bool)> {
    let bare = written.trim_start_matches('<').trim();
    let (number, ppm) = match column {
        "amount" => bare.strip_suffix("ppm").map(|n| (n, 1.)).or(bare.strip_suffix('%').map(|n| (n, 1e4)))?,
        "%" => (bare, 1e4),
        _ => (bare, 1.),
    };
    let most = number.trim().parse::<f64>().ok().map(|v| v * ppm).filter(|v| (0. ..=1e6).contains(v))?;
    Some((most, written.starts_with('<')))
}

/// With two decimal places, unless that would write a number over its limit as the limit.
fn shown(v: f64, limit: f64) -> f64 {
    let round = (v * 100.).round() / 100.;
    if round == limit { v } else { round }
}

struct Entry {
    /// The most that it can be.
    most: f64,
    /// The declaration gives an upper bound and no value.
    bound: bool,
    exemption: String,
    source: String,
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--only"])?;
    let asked = asked(own.get("--only"))?;
    let all = asked.len() == LIMITS.len();
    let subject = asked.iter().map(|a| a.0).collect::<Vec<_>>().join(", ");
    let left: Vec<&str> = LIMITS.iter().map(|l| l.0).filter(|l| !typed_before(&asked, l)).collect();
    let [bom_file, file] = files.as_slice() else { return Err(USAGE.into()) };
    let (bom, bom_bytes, doubts) = crate::bom::load(bom_file)?;
    let table = crate::table::read(file, &["mpn", "material", "substance", "ppm", "%", "amount", "exemption", "source"], &["mpn", "material", "substance", "exemption", "source"])?;
    let units: Vec<&str> = ["ppm", "%", "amount"].into_iter().filter(|c| table.has(c)).collect();
    let [unit] = units.as_slice() else { return Err(format!("{file} needs one column of the amount, ppm or % or Amount, and has {}", units.len())) };
    let unit: &str = unit;
    let mut converted: Vec<String> = vec![];
    // Part, material, substance.
    let mut declared: BTreeMap<String, BTreeMap<String, BTreeMap<&str, Entry>>> = BTreeMap::new();
    for (i, row) in table.rows.iter().enumerate() {
        let get = |c: &str| table.get(row, c);
        let at = format!("{file}: row {}", i + 2);
        let (mpn, material) = (get("mpn"), get("material"));
        if mpn.is_empty() || material.is_empty() {
            return Err(format!("{at} has no MPN or no Material"));
        }
        let written = get(unit);
        let (mut most, bound) = amount(written, unit).ok_or_else(|| format!("{at}: {unit} is \"{written}\", and has to be a number from 0 to all of the material, or <50{}", if unit == "amount" { ", with ppm or % behind it" } else { "" }))?;
        let name = get("substance");
        let substance = if let Some(l) = LIMITS.iter().find(|l| l.0.eq_ignore_ascii_case(name)) {
            l.0
        } else if let Some((oxide, metal, part)) = OXIDES.iter().find(|o| o.0.eq_ignore_ascii_case(name)) {
            // The limit is for the metal. What was worked out is said, for the maker may have meant the metal already.
            most *= part;
            converted.push(format!("{at}, {mpn}, {material}: {written}{} of {oxide} is worked out as {} ppm of {metal}, which is {:.2} % of its weight", if unit == "amount" { String::new() } else { format!(" {unit}") }, shown(most, 0.), part * 100.));
            *metal
        } else {
            return Err(format!("{at}: \"{name}\" is none of {}. The limits are for these and not for their compounds: only {} are worked out", LIMITS.map(|l| l.0).join(", "), OXIDES.map(|o| o.0).join(", ")));
        };
        let entry = Entry { most, bound, exemption: get("exemption").into(), source: get("source").into() };
        if declared.entry(mpn.to_lowercase()).or_default().entry(material.to_lowercase()).or_default().insert(substance, entry).is_some() {
            return Err(format!("{at}: {mpn}, {material}, {substance} is there twice"));
        }
    }
    let (mut verdicts, mut rows, mut exempt) = (vec![], vec![], BTreeSet::new());
    let what_of = if all { "restricted substances".to_string() } else { subject.clone() };
    // Over its limit by the declaration, in a substance that was not asked: it does not decide the result, and it is said.
    let mut aside: Vec<String> = vec![];
    for l in &bom.lines {
        let name = l.called();
        if l.part_number.is_empty() {
            verdicts.push(verdict(&name, what_of.as_str(), "", Answer::NotChecked("The line has no part number, so no declaration can be of it.".into())));
            continue;
        }
        let what = format!("{}, {what_of}", l.part_number);
        let Some(materials) = declared.get(&l.part_number.to_lowercase()) else {
            verdicts.push(verdict(&name, what, "", Answer::NotChecked("No declaration for this part.".into())));
            continue;
        };
        let (mut over, mut open) = (vec![], vec![]);
        for (material, of) in materials {
            for (substance, limit) in LIMITS.iter().filter(|l| left.contains(&l.0)) {
                aside.extend(of.get(substance).filter(|e| e.most > *limit).map(|e| format!("{name} {material}: {substance} {}{} ppm, limit {limit} ppm", if e.bound { "<" } else { "" }, shown(e.most, *limit))));
            }
            for (substance, limit) in asked.iter().copied() {
                let Some(e) = of.get(substance) else {
                    open.push(format!("{material}: {substance} is not declared"));
                    continue;
                };
                let sign = if e.bound { "<" } else { "" };
                if e.source.is_empty() {
                    open.push(format!("{material}: {substance} has no source"));
                }
                if e.most <= limit {
                    continue;
                }
                let said = format!("{material}: {substance} {sign}{} ppm, limit {limit} ppm", shown(e.most, limit));
                if e.bound {
                    // "<2000" may be 5 and may be 1999.
                    open.push(said);
                } else if e.exemption.is_empty() {
                    over.push(said);
                } else {
                    open.push(format!("{said}, under exemption {}: whether it holds is for a person", e.exemption));
                    exempt.insert(e.exemption.clone());
                }
                rows.push(vec![name.as_str().into(), l.part_number.as_str().into(), material.as_str().into(), substance.into(), format!("{sign}{}", shown(e.most, limit)).into(), e.exemption.as_str().into(), e.source.as_str().into()]);
            }
        }
        let (found, answer) = if !over.is_empty() {
            (over.join("; "), Answer::Crossed)
        } else if !open.is_empty() {
            (String::new(), Answer::NotChecked(format!("{}.", open.join("; "))))
        } else {
            (format!("{} materials, {} in each", materials.len(), if all { "ten substances" } else { subject.as_str() }), Answer::Held)
        };
        verdicts.push(verdict(&name, what, found, answer));
    }
    let count = |f: &dyn Fn(&Answer) -> bool| verdicts.iter().filter(|v| f(&v.answer)).count();
    let (inside, over) = (count(&|a| *a == Answer::Held), count(&|a| *a == Answer::Crossed));
    let declaration = if !all {
        let clean = if inside == verdicts.len() && doubts.is_empty() {
            let limits = asked.iter().map(|(s, l)| format!("{} % of {s}", l / 1e4)).collect::<Vec<_>>().join(", or more than ");
            format!("By the declarations of the makers, no homogeneous material of a part on this BOM holds more than {limits}. ")
        } else {
            String::new()
        };
        format!("{clean}This is no declaration for RoHS. Not asked: {}.", left.join(", "))
    } else if inside == verdicts.len() && doubts.is_empty() {
        "By the declarations of the makers, no homogeneous material of a part on this BOM holds more than 0.1 % of lead, mercury, hexavalent chromium, PBB, PBDE, DEHP, BBP, DBP or DIBP, or more than 0.01 % of cadmium.".to_string()
    } else {
        "This is no declaration yet: see what failed and what is not checked.".to_string()
    };
    let exempt = if exempt.is_empty() { String::new() } else { format!("Exemptions named: {}.\n", exempt.into_iter().collect::<Vec<_>>().join(", ")) };
    let mut notes: Vec<String> = converted;
    if !aside.is_empty() {
        notes.push(format!("Not asked, and over its limit by the declaration: {}", aside.join("; ")));
    }
    let r = Report {
        title: if all { "Restricted-substance declaration (RoHS)".into() } else { format!("Restricted substances: {subject}") },
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} BOM lines: {inside} inside, {over} over, {} not known.", bom.lines.len(), verdicts.len() - inside - over),
        places: vec!["Parts".into()],
        limits: verdicts.len(),
        verdicts,
        skipped: doubts.into_iter().map(|d| (bom_file.clone(), d)).collect(),
        parts: vec![Part::Text(declaration.clone()), Part::Table(Table { title: "Over the limit, or not known to be under it".into(), head: ["Parts", "Part number", "Material", "Substance", "ppm", "Exemption", "Source"].map(String::from).into(), rows })],
        sources: vec![crate::cmd::source(bom_file, &bom_bytes), crate::cmd::source(file, &table.bytes)],
        how: notes.iter().map(|n| format!("{n}.")).collect(),
        last_word: "This adds up what the makers declare. The bare board, solder, coating, labels and mechanical parts count only when they are lines of the BOM. Who places the product on the market signs for it.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &format!("{declaration}\n{exempt}{}", notes.iter().map(|n| format!("{n}.\n")).collect::<String>()))
}
