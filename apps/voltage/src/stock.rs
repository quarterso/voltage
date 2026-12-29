//! `voltage stock BOM.csv OFFERS.csv --boards N` (rows 68 and 69): stock, price and lifecycle of each line of a BOM, from the
//! table that a person exports from a supplier, and with `--parts` the parts of a second table that can take the place of one
//! that cannot be bought in time.
//!
//! An offer that is older than `--days` is not known any more. A part takes the place of another only when the table says its
//! package is the same and has every rating of the other, each as good or better.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Cell, Part, Report, Table};

use crate::cmd::{day, number, verdict};

pub const USAGE: &str = "usage: voltage stock BOM.csv OFFERS.csv --boards N [--weeks W] [--days D] [--parts PARTS.csv] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         stock, price and lifecycle of the parts of a BOM for N boards, and alternates. OFFERS.csv, exported from your suppliers: MPN,Supplier,Stock,Min qty,Price,Lifecycle,Lead weeks,As of. One row for each price step, one currency; Lifecycle is active, nrnd, last buy or obsolete; As of is the day of the export, 2026-12-24, and counts for D days (7). A part is there when one supplier has all of it, or delivers it within W weeks (0). PARTS.csv, from the data sheets: MPN,Package,Quantity,Kind,Rating,Source, one row for each rating; Kind is max (more is better), min (less is better) or same. For a part that cannot be had it gives the lead time of each supplier, and lists the ones that can take its place with their stock and lead time; exit codes: 0 every part can be had and is active, 2 could not run, 3 one cannot or is not, 5 something is not known";

struct Offer {
    supplier: String,
    stock: Option<f64>,
    from: f64,
    price: Option<f64>,
    life: String,
    weeks: Option<f64>,
    as_of: String,
}

struct Rating {
    kind: String,
    value: String,
    source: String,
}

/// A part as its data sheet has it: its package, and each quantity in small letters.
pub(crate) struct Sheet {
    pub(crate) mpn: String,
    package: String,
    ratings: BTreeMap<String, Rating>,
}

/// Days since the year 0 of a day that `cmd::day` has let through.
fn days(s: &str) -> i64 {
    let n: Vec<i64> = s.split('-').map(|p| p.parse().unwrap_or(0)).collect();
    // Years that begin in March, so that the day more of a leap year is the last one.
    let (y, m) = if n[1] <= 2 { (n[0] - 1, n[1] + 9) } else { (n[0], n[1] - 3) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + n[2] - 1
}

/// Whether a part can be had: yes, no, or not known, with the words and the price of one.
struct Had {
    ok: Option<bool>,
    words: String,
    each: Option<f64>,
}

/// `need` pieces of one part, from the offers for it.
fn had(offers: &[Offer], need: f64, weeks: f64, fresh: &dyn Fn(&str) -> bool) -> Had {
    let suppliers: BTreeSet<&str> = offers.iter().map(|o| o.supplier.as_str()).collect();
    let mut best: Option<(f64, String)> = None;
    let (mut unknown, mut without) = (vec![], vec![]);
    for s in suppliers {
        let mine: Vec<&Offer> = offers.iter().filter(|o| o.supplier == s).collect();
        let first = mine[0];
        if !fresh(&first.as_of) {
            unknown.push(format!("{s}: the offer is of {}", if first.as_of.is_empty() { "no day" } else { first.as_of.as_str() }));
            continue;
        }
        // Below the smallest step, that many have to be bought.
        let smallest = mine.iter().map(|o| o.from).fold(f64::INFINITY, f64::min);
        let buy = need.max(smallest);
        let in_stock = first.stock.map(|v| v >= buy);
        let in_time = weeks > 0. && first.weeks.is_some_and(|w| w <= weeks);
        if in_stock != Some(true) && !in_time {
            if in_stock.is_none() || weeks > 0. && first.weeks.is_none() {
                unknown.push(format!("{s}: no stock or no lead time in the table"));
            } else {
                without.push(format!("{s} has {} of {buy}", first.stock.unwrap_or(0.)));
            }
            continue;
        }
        // The step with the most pieces that the order reaches. What is bought and not needed is paid too.
        let step = mine.iter().filter(|o| o.from <= buy).max_by(|a, b| a.from.total_cmp(&b.from));
        let words = if buy > need { format!(", {buy} at once at least") } else { String::new() };
        let Some(each) = step.and_then(|o| o.price).filter(|p| *p > 0.).map(|p| p * buy / need) else {
            unknown.push(format!("{s}: no price"));
            continue;
        };
        let from = if in_stock == Some(true) { format!("{s} has {}", first.stock.unwrap_or(0.)) } else { format!("{s} in {} weeks", first.weeks.unwrap_or(0.)) };
        if best.as_ref().map_or(true, |b| each < b.0) {
            best = Some((each, format!("{from}{words}, {each:.4} each")));
        }
    }
    match best {
        Some((each, words)) => Had { ok: Some(true), words, each: Some(each) },
        None if !unknown.is_empty() => Had { ok: None, words: unknown.join("; "), each: None },
        None => Had { ok: Some(false), words: without.join("; "), each: None },
    }
}

/// The stock and the lead time of a part at each supplier, in words. What the table does not say stands there as not known.
fn lead(offers: &[Offer], fresh: &dyn Fn(&str) -> bool) -> String {
    let suppliers: BTreeSet<&str> = offers.iter().map(|o| o.supplier.as_str()).collect();
    let all: Vec<String> = suppliers.into_iter().filter_map(|s| offers.iter().find(|o| o.supplier == s)).map(|o| {
        if !fresh(&o.as_of) {
            return format!("{} not known, the offer is of {}", o.supplier, if o.as_of.is_empty() { "no day" } else { o.as_of.as_str() });
        }
        let stock = o.stock.map_or("an unknown number".to_string(), |v| v.to_string());
        let weeks = o.weeks.map_or("lead time not known".to_string(), |w| format!("lead time {w} weeks"));
        format!("{} has {stock}, {weeks}", o.supplier)
    }).collect();
    if all.is_empty() { "not known, there is no offer".into() } else { all.join("; ") }
}

/// The lifecycle of a part, by the words of all its fresh offers.
fn life(offers: &[Offer], fresh: &dyn Fn(&str) -> bool) -> (String, Answer) {
    let all: BTreeSet<&str> = offers.iter().filter(|o| fresh(&o.as_of)).map(|o| o.life.as_str()).filter(|l| !l.is_empty()).collect();
    let words = all.iter().copied().collect::<Vec<_>>().join(", ");
    let answer = if all.is_empty() {
        Answer::NotChecked("No offer that is new enough says it.".into())
    } else if all.len() > 1 && all.contains("active") {
        Answer::NotChecked("The suppliers do not agree.".into())
    } else if all.contains("active") {
        Answer::Held
    } else {
        Answer::Crossed
    };
    (words, answer)
}

/// Why a part cannot take the place of another; nothing when it can.
pub(crate) fn lacks(old: &Sheet, new: &Sheet) -> Option<String> {
    if old.package.is_empty() || !old.package.eq_ignore_ascii_case(&new.package) {
        return Some(format!("its package is {}", if new.package.is_empty() { "not known" } else { new.package.as_str() }));
    }
    for (quantity, was) in &old.ratings {
        let Some(is) = new.ratings.get(quantity) else { return Some(format!("its {quantity} is not in the table")) };
        if is.kind != was.kind || is.source.is_empty() || was.source.is_empty() {
            return Some(format!("its {quantity} has another kind, or no source"));
        }
        let good = match (was.value.parse::<f64>(), is.value.parse::<f64>()) {
            (Ok(a), Ok(b)) if was.kind == "max" => b >= a,
            (Ok(a), Ok(b)) if was.kind == "min" => b <= a,
            (Ok(a), Ok(b)) => a == b,
            _ => was.kind == "same" && was.value.eq_ignore_ascii_case(&is.value),
        };
        if !good {
            return Some(format!("its {quantity} is {} and not {}", is.value, was.value));
        }
    }
    // A rating that only the new one has may be the one that matters.
    new.ratings.keys().find(|q| !old.ratings.contains_key(*q)).map(|q| format!("{q} is in the table for it only"))
}

pub(crate) fn sheets(path: &str) -> Result<(Vec<Sheet>, Vec<u8>), String> {
    let columns = ["mpn", "package", "quantity", "kind", "rating", "source"];
    let t = crate::table::read(path, &columns, &columns)?;
    let mut out: Vec<Sheet> = vec![];
    for row in &t.rows {
        let get = |c: &str| t.get(row, c).to_string();
        let (mpn, package, quantity, kind, value) = (get("mpn"), get("package"), get("quantity").to_lowercase(), get("kind").to_lowercase(), get("rating"));
        if mpn.is_empty() || quantity.is_empty() || value.is_empty() {
            return Err(format!("{path}: a row has no MPN, no Quantity or no Rating"));
        }
        if !["max", "min", "same"].contains(&kind.as_str()) {
            return Err(format!("{path}: {mpn} {quantity}: Kind is max, min or same"));
        }
        if kind != "same" {
            number(path, &mpn, "Rating", &value)?;
        }
        let k = match out.iter().position(|s| s.mpn.eq_ignore_ascii_case(&mpn)) {
            Some(k) => k,
            None => {
                out.push(Sheet { mpn: mpn.clone(), package: package.clone(), ratings: BTreeMap::new() });
                out.len() - 1
            }
        };
        if out[k].package != package {
            return Err(format!("{path}: {mpn} has two packages"));
        }
        if out[k].ratings.insert(quantity.clone(), Rating { kind, value, source: get("source") }).is_some() {
            return Err(format!("{path}: {mpn} has {quantity} twice"));
        }
    }
    Ok((out, t.bytes))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--boards", "--weeks", "--days", "--parts"])?;
    let [bom_file, offers_file] = files.as_slice() else { return Err(USAGE.into()) };
    let option = |o: &str, usual: Option<f64>| -> Result<f64, String> {
        match own.get(o) {
            None => usual.ok_or_else(|| format!("{o} is needed")),
            Some(v) => v.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{o} is a number of 0 or more")),
        }
    };
    let (boards, weeks, old) = (option("--boards", None)?, option("--weeks", Some(0.))?, option("--days", Some(7.))?);
    if boards < 1. || boards.fract() != 0. {
        return Err("--boards is 1, 2, 3 and so on".into());
    }
    let (bom, bom_bytes, doubts) = crate::bom::load(bom_file)?;
    let columns = ["mpn", "supplier", "stock", "min qty", "price", "lifecycle", "lead weeks", "as of"];
    let table = crate::table::read(offers_file, &columns, &columns)?;
    let mut offers: BTreeMap<String, Vec<Offer>> = BTreeMap::new();
    for row in &table.rows {
        let get = |c: &str| table.get(row, c);
        let (mpn, supplier) = (get("mpn"), get("supplier"));
        if mpn.is_empty() || supplier.is_empty() {
            return Err(format!("{offers_file}: a row has no MPN or no Supplier"));
        }
        let name = format!("{mpn} at {supplier}");
        let cell = |c: &str| number(offers_file, &name, c, get(c)).and_then(|v| if v.is_some_and(|v| v < 0.) { Err(format!("{offers_file}: {name}: {c} is below 0")) } else { Ok(v) });
        let state = get("lifecycle").to_lowercase();
        if !["", "active", "nrnd", "last buy", "obsolete"].contains(&state.as_str()) {
            return Err(format!("{offers_file}: {name}: Lifecycle is active, nrnd, last buy or obsolete, not \"{state}\""));
        }
        if !get("as of").is_empty() && !day(get("as of")) {
            return Err(format!("{offers_file}: {name}: As of is a day such as 2026-12-24"));
        }
        let new = Offer { supplier: supplier.into(), stock: cell("stock")?, from: cell("min qty")?.unwrap_or(1.).max(1.), price: cell("price")?, life: state, weeks: cell("lead weeks")?, as_of: get("as of").into() };
        let all = offers.entry(mpn.to_lowercase()).or_default();
        if let Some(o) = all.iter().find(|o| o.supplier == new.supplier) {
            if o.stock != new.stock || o.weeks != new.weeks || o.life != new.life || o.as_of != new.as_of {
                return Err(format!("{offers_file}: {name}: Stock, Lifecycle, Lead weeks and As of have to be the same in each of its rows"));
            }
        }
        if all.iter().any(|o| o.supplier == new.supplier && o.from == new.from) {
            return Err(format!("{offers_file}: {name} has two prices from {} on", new.from));
        }
        all.push(new);
    }
    let today = quarter_report::today();
    let fresh = |as_of: &str| day(as_of) && (0..=old as i64).contains(&(days(&today) - days(as_of)));
    let mut sources = vec![crate::cmd::source(bom_file, &bom_bytes), crate::cmd::source(offers_file, &table.bytes)];
    let parts = match own.get("--parts") {
        None => None,
        Some(f) => {
            let (all, bytes) = sheets(f)?;
            sources.push(crate::cmd::source(f, &bytes));
            Some(all)
        }
    };
    // One part number can stand on more than one line, and has to be there for all of them.
    let mut wanted: BTreeMap<String, (String, Vec<String>, f64)> = BTreeMap::new();
    let mut verdicts = vec![];
    for l in &bom.lines {
        if l.part_number.is_empty() {
            verdicts.push(verdict(&l.called(), "can be had", "", Answer::NotChecked("The line has no part number.".into())));
            continue;
        }
        // "nan" is a number to the reader, and no stock is less than it.
        if !(l.quantity.is_finite() && l.quantity >= 0.) {
            return Err(format!("{bom_file}: row {}: the quantity is no number of 0 or more", l.row));
        }
        let e = wanted.entry(l.part_number.to_lowercase()).or_insert_with(|| (l.part_number.clone(), vec![], 0.));
        e.1.push(l.called());
        e.2 += l.quantity;
    }
    let mut rows = vec![];
    let mut others = vec![];
    let mut more = String::new();
    let (mut total, mut whole) = (0., verdicts.is_empty());
    for (key, (mpn, places, each_board)) in &wanted {
        let need = each_board * boards;
        let place = format!("{mpn} ({})", places.join(" "));
        let mine = offers.get(key).map_or(&[][..], Vec::as_slice);
        let what = format!("{need} can be had{}", if weeks > 0. { format!(" within {weeks} weeks") } else { " from stock".into() });
        let (state, active) = life(mine, &fresh);
        let h = if need <= 0. {
            Had { ok: None, words: "the BOM asks for none".into(), each: None }
        } else if mine.is_empty() {
            Had { ok: None, words: format!("{offers_file} has no offer for it"), each: None }
        } else {
            had(mine, need, weeks, &fresh)
        };
        let answer = match h.ok {
            Some(true) => Answer::Held,
            Some(false) => Answer::Crossed,
            None => Answer::NotChecked(format!("{}.", h.words)),
        };
        verdicts.push(verdict(&place, what, if h.ok.is_none() { String::new() } else { h.words.clone() }, answer));
        let trouble = h.ok != Some(true) || active == Answer::Crossed;
        verdicts.push(verdict(&place, "is active", state.clone(), active));
        match h.each {
            Some(e) => total += e * need,
            None => whole = false,
        }
        rows.push(vec![mpn.as_str().into(), places.join(" ").into(), Cell::Shown(need, need.to_string()), h.words.as_str().into(), lead(mine, &fresh).into(), state.into(), h.each.map_or(Cell::Empty, |e| Cell::Shown(e * need, format!("{:.2}", e * need)))]);
        if trouble && need > 0. {
            more += &format!("Lead time of {mpn}: {}.\n", lead(mine, &fresh));
        }
        let Some(all) = parts.as_ref().filter(|_| trouble && need > 0.) else { continue };
        let Some(sheet) = all.iter().find(|s| s.mpn.eq_ignore_ascii_case(mpn)) else {
            more += &format!("Alternates for {mpn}: not known, for it is not in the table of parts.\n");
            continue;
        };
        let mut can = vec![];
        for s in all.iter().filter(|s| !s.mpn.eq_ignore_ascii_case(mpn)) {
            let its = offers.get(&s.mpn.to_lowercase()).map_or(&[][..], Vec::as_slice);
            let why = lacks(sheet, s).or_else(|| match (had(its, need, weeks, &fresh), life(its, &fresh)) {
                (_, _) if its.is_empty() => Some("there is no offer for it".to_string()),
                (h, _) if h.ok != Some(true) => Some(format!("it cannot be had: {}", h.words)),
                (_, (state, a)) if a != Answer::Held => Some(format!("it is not known to be active{}", if state.is_empty() { String::new() } else { format!(": {state}") })),
                _ => None,
            });
            others.push(vec![mpn.as_str().into(), s.mpn.as_str().into(), if why.is_none() { "yes" } else { "no" }.into(), why.clone().unwrap_or_default().into(), lead(its, &fresh).into()]);
            if why.is_none() {
                can.push((s.mpn.as_str(), lead(its, &fresh)));
            }
        }
        more += &format!("Alternates for {mpn}: {}.\n", if can.is_empty() { "none in the table".to_string() } else { can.iter().map(|c| c.0).collect::<Vec<_>>().join(", ") });
        for (name, its) in &can {
            more += &format!("Lead time of {name}, for {mpn}: {its}.\n");
        }
    }
    more += &format!("Parts for {boards} boards: {}{total:.2}.\n", if whole { "" } else { "not all priced, at least " });
    let mut tables = vec![Part::Table(Table { title: "Parts to buy".into(), head: ["Part number", "Places", "Pieces", "Offer", "Stock and lead time", "Lifecycle", "Price"].map(String::from).into(), rows })];
    if !others.is_empty() {
        tables.push(Part::Table(Table { title: "Alternates".into(), head: ["For", "Part number", "Can take its place", "Why not", "Stock and lead time"].map(String::from).into(), rows: others }));
    }
    let r = Report {
        title: "Stock, price and lifecycle".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: today.clone(),
        summary: format!("{} part numbers for {boards} boards.", wanted.len()),
        places: vec!["Part".into()],
        limits: verdicts.len(),
        verdicts,
        skipped: doubts.into_iter().map(|d| (bom_file.clone(), d)).collect(),
        parts: tables,
        sources,
        last_word: "Stock, prices and lifecycles are the ones of your export, at its day. Voltage asked no supplier. An alternate has the package and the ratings of your table; its pins, its behaviour and its approvals are for the engineer to hold against both data sheets.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}

#[cfg(test)]
mod tests {
    #[test]
    fn days_are_counted_over_leap_years() {
        for (a, b, n) in [("2026-12-31", "2027-01-01", 1), ("2028-02-28", "2028-03-01", 2), ("2027-02-28", "2027-03-01", 1), ("2026-01-01", "2027-01-01", 365)] {
            assert_eq!(super::days(b) - super::days(a), n, "{a} {b}");
        }
    }
}
