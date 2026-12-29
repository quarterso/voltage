//! `voltage approved BOM.csv PARTS.csv NEEDS.csv --weeks 12` (row 71): whether the parts of a BOM have the approvals that their
//! place on the board asks for, with a certificate that is valid, and which have to be ordered first. With `--ratings` it chooses, for
//! each place whose part will not do or that has none yet, the parts of the list that will: approved, in time, and as good.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Cell, Part, Report, Table};

use crate::cmd::{day, number, verdict};

pub const USAGE: &str = "usage: voltage approved BOM.csv PARTS.csv NEEDS.csv --weeks WEEKS [--ratings RATINGS.csv] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks approved and long-lead parts. PARTS.csv, your list of parts that may be used: MPN,Approval,Certificate,Valid until,Lead weeks. One row for each approval of a part; Valid until is written 2026-12-24, or none for one that does not end; Lead weeks is the same in every row of a part. NEEDS.csv: Reference,Approval, one row for each approval that a place on the board needs, such as C1,X2. --weeks is the time until the parts have to be there. --ratings chooses other parts of your list for each line whose part will not do: MPN,Package,Quantity,Kind,Rating,Source, one row for each rating from the data sheet, Kind max (more is better), min (less is better) or same. For a line without a part number, the rows with its reference under MPN say what the place needs. A part is offered when it has every approval that the line needs, comes in time, and has the same package and every rating as good; the BOM is not changed; exit codes: 0 all approved and in time, 2 could not run, 3 a part is not in the list, has no valid approval, or comes too late, 5 something is not known";

struct Listed {
    mpn: String,
    weeks: Option<f64>,
    /// Approval: certificate and last day.
    approvals: BTreeMap<String, (String, String)>,
}

/// Why a listed part cannot go to a place that needs these approvals within so many weeks; nothing when it can.
fn unfit(e: &Listed, approvals: &BTreeSet<&str>, within: f64, today: &str) -> Option<String> {
    for a in approvals {
        match e.approvals.get(&a.to_lowercase()) {
            None => return Some(format!("it has no {a} approval")),
            Some((certificate, until)) if certificate.is_empty() || until.is_empty() => return Some(format!("its {a} approval has no certificate number or no last day")),
            Some((_, until)) if until != "none" && until.as_str() < today => return Some(format!("its {a} approval ended on {until}")),
            Some(_) => {}
        }
    }
    match e.weeks {
        None => Some("its lead time is not known".into()),
        Some(w) if w > within => Some(format!("it takes {w} weeks")),
        Some(_) => None,
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--weeks", "--ratings"])?;
    let [bom_file, parts_file, needs_file] = files.as_slice() else { return Err(USAGE.into()) };
    let within = own.get("--weeks").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.).ok_or("--weeks is needed: the weeks until the parts have to be there")?;
    let (bom, bom_bytes, doubts) = crate::bom::load(bom_file)?;
    let columns = ["mpn", "approval", "certificate", "valid until", "lead weeks"];
    let parts = crate::table::read(parts_file, &columns, &columns)?;
    let mut listed: BTreeMap<String, Listed> = BTreeMap::new();
    for row in &parts.rows {
        let get = |c: &str| parts.get(row, c);
        let mpn = get("mpn");
        if mpn.is_empty() {
            return Err(format!("{parts_file}: a row has no MPN"));
        }
        let weeks = number(parts_file, mpn, "Lead weeks", get("lead weeks"))?;
        if weeks.is_some_and(|w| w < 0.) {
            return Err(format!("{parts_file}: {mpn}: Lead weeks is below 0"));
        }
        let e = listed.entry(mpn.to_lowercase()).or_insert_with(|| Listed { mpn: mpn.to_string(), weeks, approvals: BTreeMap::new() });
        if e.weeks != weeks {
            return Err(format!("{parts_file}: {mpn} has two lead times"));
        }
        let (approval, until) = (get("approval").to_lowercase(), get("valid until"));
        if approval.is_empty() {
            continue;
        }
        if !until.is_empty() && !until.eq_ignore_ascii_case("none") && !day(until) {
            return Err(format!("{parts_file}: {mpn}: \"{until}\" is not a day. Write it as 2026-12-24, or none"));
        }
        if e.approvals.insert(approval, (get("certificate").into(), until.to_lowercase())).is_some() {
            return Err(format!("{parts_file}: {mpn} has {} twice", get("approval")));
        }
    }
    let table = crate::table::read(needs_file, &["reference", "approval"], &["reference", "approval"])?;
    let mut needs: BTreeSet<(String, String)> = BTreeSet::new();
    for row in &table.rows {
        let (reference, approval) = (table.get(row, "reference"), table.get(row, "approval"));
        if reference.is_empty() || approval.is_empty() {
            return Err(format!("{needs_file}: a row has no Reference or no Approval"));
        }
        needs.insert((reference.into(), approval.into()));
    }
    let today = quarter_report::today();
    let mut verdicts = vec![];
    let mut order: Vec<(f64, String, String)> = vec![];
    for l in &bom.lines {
        let name = l.called();
        if l.part_number.is_empty() {
            verdicts.push(verdict(&name, "is a part that may be used", "", Answer::NotChecked("The line has no part number.".into())));
            continue;
        }
        let Some(e) = listed.get(&l.part_number.to_lowercase()) else {
            verdicts.push(verdict(&name, "is a part that may be used", format!("{} is not in {parts_file}", l.part_number), Answer::Crossed));
            continue;
        };
        verdicts.push(verdict(&name, "is a part that may be used", l.part_number.clone(), Answer::Held));
        let what = format!("comes within {within} weeks");
        match e.weeks {
            None => verdicts.push(verdict(&name, what, "", Answer::NotChecked("The list has no lead time for it.".into()))),
            Some(w) => {
                verdicts.push(verdict(&name, what, format!("{w} weeks"), if w <= within { Answer::Held } else { Answer::Crossed }));
                order.push((w, name.clone(), l.part_number.clone()));
            }
        }
    }
    for (reference, approval) in &needs {
        let what = format!("has a valid {approval} approval");
        let lines: Vec<_> = bom.lines.iter().filter(|l| l.designators.iter().any(|d| d == reference)).collect();
        let (found, answer) = match lines.as_slice() {
            [] => (String::new(), Answer::NotChecked(format!("The BOM has no {reference}."))),
            [l] => match listed.get(&l.part_number.to_lowercase()).and_then(|e| e.approvals.get(&approval.to_lowercase())) {
                None => (format!("{} has none in {parts_file}", if l.part_number.is_empty() { "the line without a part number" } else { l.part_number.as_str() }), Answer::Crossed),
                Some((certificate, until)) => {
                    let words = format!("{certificate}, until {until}");
                    if certificate.is_empty() || until.is_empty() {
                        (String::new(), Answer::NotChecked("The list has no certificate number, or no last day for it.".into()))
                    } else if until == "none" {
                        (format!("{certificate}, without an end"), Answer::Held)
                    } else {
                        (words, if until.as_str() >= today.as_str() { Answer::Held } else { Answer::Crossed })
                    }
                }
            },
            more => (String::new(), Answer::NotChecked(format!("{reference} is on {} lines of the BOM.", more.len()))),
        };
        verdicts.push(verdict(reference, what, found, answer));
    }
    let mut sources = vec![crate::cmd::source(bom_file, &bom_bytes), crate::cmd::source(parts_file, &parts.bytes), crate::cmd::source(needs_file, &table.bytes)];
    let mut offered: Vec<Vec<Cell>> = vec![];
    let mut chosen = String::new();
    if let Some(file) = own.get("--ratings") {
        let (sheets, bytes) = crate::stock::sheets(file)?;
        sources.push(crate::cmd::source(file, &bytes));
        for l in &bom.lines {
            let name = l.called();
            let asked: BTreeSet<&str> = needs.iter().filter(|n| l.designators.contains(&n.0)).map(|n| n.1.as_str()).collect();
            let why = match listed.get(&l.part_number.to_lowercase()) {
                _ if l.part_number.is_empty() => Some("the line has no part number".to_string()),
                None => Some("it is not in the list".to_string()),
                Some(e) => unfit(e, &asked, within, &today),
            };
            let Some(why) = why else { continue };
            // What the part of today can do, or what each place of the line needs.
            let keys: Vec<&str> = if l.part_number.is_empty() { l.designators.iter().map(String::as_str).collect() } else { vec![l.part_number.as_str()] };
            let want: Vec<&crate::stock::Sheet> = keys.iter().filter_map(|k| sheets.iter().find(|s| s.mpn.eq_ignore_ascii_case(k))).collect();
            let now = if l.part_number.is_empty() { name.clone() } else { format!("{name}, {}", l.part_number) };
            if keys.is_empty() || want.len() < keys.len() {
                chosen += &format!("For {now} ({why}): not known, for {file} does not have the ratings to hold others against.\n");
                continue;
            }
            let mut can: Vec<(f64, String)> = vec![];
            for e in listed.values().filter(|e| !e.mpn.eq_ignore_ascii_case(&l.part_number)) {
                let not = unfit(e, &asked, within, &today).or_else(|| match sheets.iter().find(|s| s.mpn.eq_ignore_ascii_case(&e.mpn)) {
                    None => Some(format!("its ratings are not in {file}")),
                    Some(s) => want.iter().find_map(|w| crate::stock::lacks(w, s)),
                });
                offered.push(vec![name.as_str().into(), e.mpn.as_str().into(), if not.is_none() { "yes" } else { "no" }.into(), not.clone().unwrap_or_default().into(), e.weeks.map_or(Cell::Empty, |w| Cell::Shown(w, w.to_string()))]);
                if let (None, Some(w)) = (&not, e.weeks) {
                    can.push((w, e.mpn.clone()));
                }
            }
            can.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let words: Vec<String> = can.iter().map(|c| format!("{} ({} weeks)", c.1, c.0)).collect();
            chosen += &format!("For {now} ({why}): {}.\n", if words.is_empty() { "no part of the list will do".to_string() } else { format!("take {}", words.join(", or ")) });
        }
    }
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut first: String = order.iter().enumerate().map(|(i, o)| format!("Order {}: {} ({}), {} weeks.\n", i + 1, o.2, o.1, o.0)).collect();
    first += &chosen;
    let mut tables = vec![Part::Table(Table { title: "To order, the longest first".into(), head: ["Part number", "Parts", "Weeks"].map(String::from).into(), rows: order.iter().map(|o| vec![o.2.as_str().into(), o.1.as_str().into(), Cell::Shown(o.0, o.0.to_string())]).collect() })];
    if !offered.is_empty() {
        tables.push(Part::Table(Table { title: "Other parts of the list".into(), head: ["For", "Part number", "Will do", "Why not", "Weeks"].map(String::from).into(), rows: offered }));
    }
    let r = Report {
        title: "Approved and long-lead parts".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: today,
        summary: format!("{} BOM lines, {} approvals needed, parts wanted within {within} weeks.", bom.lines.len(), needs.len()),
        places: vec!["Parts".into()],
        limits: verdicts.len(),
        verdicts,
        skipped: doubts.into_iter().map(|d| (bom_file.clone(), d)).collect(),
        parts: tables,
        sources,
        last_word: "Approvals, certificates and lead times are as your list has them. Voltage asked no maker and no test house, and which approval a place on the board needs is for the engineer. A part that is offered has the package and the ratings of your table; its pins and its behaviour are for the engineer to hold against both data sheets.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &first)
}
