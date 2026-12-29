//! `voltage cost BOM.csv PRICES.csv --board-price 4.20 [--boards 100] [--once 500] [--budget 12]` (row 70): what one board costs in
//! parts, bare board and one-time cost, from prices that the person brings, against a budget.
//!
//! A BOM line with a part number is priced by that number (MPN). A line without one is priced by value and footprint. A price
//! may hold from a quantity on (Min qty): the quantity is that of the line times the boards. A line without a price is never 0:
//! the total is then a least figure, and the budget is Not checked unless that least figure is already over it.

use quarter_report::{Answer, Report, Source, Verdict};
use serde_json::json;

pub const USAGE: &str = "usage: voltage cost BOM.csv PRICES.csv --board-price PRICE [--boards N] [--once COST] [--budget PER-BOARD] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         cost per board from a BOM and your prices. PRICES.csv: MPN,Value,Footprint,Min qty,Price (MPN, or Value and Footprint; Min qty may be left out). One currency. --board-price is the bare board (0 when it is not to be counted), --once a one-time cost spread over the boards; exit codes: 0 priced and within the budget, 2 could not run, 3 over the budget, 5 a line has no price or is not sure";

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

struct Price {
    mpn: String,
    value: String,
    footprint: String,
    from: f64,
    price: f64,
}

fn amount(what: &str, s: &str) -> Result<f64, String> {
    s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{what} \"{s}\" is not a number of 0 or more"))
}

fn read(path: &str) -> Result<(String, Vec<Vec<String>>), String> {
    let text = quarter_report::read_text(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    let rows = crate::csv::read_text(&text);
    Ok((text, rows))
}

fn prices(path: &str, rows: &[Vec<String>]) -> Result<Vec<Price>, String> {
    let head: Vec<String> = rows.first().map(|r| r.iter().map(|c| c.trim().to_lowercase()).collect()).unwrap_or_default();
    let known = ["mpn", "value", "footprint", "min qty", "price"];
    if let Some(c) = head.iter().find(|c| !known.contains(&c.as_str())) {
        return Err(format!("{path}: the column \"{c}\" is not one of {}", known.join(", ")));
    }
    if let Some((_, c)) = head.iter().enumerate().find(|(k, c)| head[..*k].contains(c)) {
        return Err(format!("{path}: the column \"{c}\" stands twice"));
    }
    let pos = |n: &str| head.iter().position(|c| c == n);
    let Some(at_price) = pos("price") else { return Err(format!("{path}: the heading has no Price column")) };
    let mut out: Vec<Price> = vec![];
    for (i, r) in rows.iter().enumerate().skip(1) {
        // A decimal comma makes one cell more: `0,30` must not be read as a price of 0.
        if r.len() != head.len() {
            return Err(format!("{path}: row {} has {} cells, the heading has {} (a decimal comma splits a price in two)", i + 1, r.len(), head.len()));
        }
        let cell = |n: &str| pos(n).and_then(|k| r.get(k)).map_or(String::new(), |c| c.trim().to_string());
        let price = amount(&format!("{path}: row {}: the price", i + 1), r.get(at_price).map_or("", String::as_str))?;
        let from = match cell("min qty").as_str() {
            "" => 0.,
            s => amount(&format!("{path}: row {}: the minimum quantity", i + 1), s)?,
        };
        let p = Price { mpn: cell("mpn").to_lowercase(), value: cell("value"), footprint: cell("footprint"), from, price };
        if p.mpn.is_empty() && p.value.is_empty() {
            return Err(format!("{path}: row {} names no part", i + 1));
        }
        if out.iter().any(|o| o.mpn == p.mpn && (!p.mpn.is_empty() || (o.value == p.value && o.footprint == p.footprint)) && o.from == p.from) {
            return Err(format!("{path}: row {} is a second price for the same part and quantity", i + 1));
        }
        out.push(p);
    }
    Ok(out)
}

fn money(v: f64) -> String {
    let t = format!("{v:.4}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut opts) = (vec![], crate::cmd::Opts::default());
    let (mut boards, mut board, mut once, mut budget) = (1.0_f64, None, 0.0_f64, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--boards" => boards = amount("--boards", &crate::cmd::next(&a, &mut args)?)?,
            "--board-price" => board = Some(amount("--board-price", &crate::cmd::next(&a, &mut args)?)?),
            "--once" => once = amount("--once", &crate::cmd::next(&a, &mut args)?)?,
            "--budget" => budget = Some(amount("--budget", &crate::cmd::next(&a, &mut args)?)?),
            _ if opts.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [bom_file, price_file] = files.as_slice() else { return Err(USAGE.into()) };
    let board = board.ok_or_else(|| format!("--board-price is needed; write 0 when the bare board is not to be counted. {USAGE}"))?;
    if boards < 1. || boards.fract() != 0. {
        return Err("--boards is a whole number of 1 or more".into());
    }
    let (bom_text, bom_rows) = read(bom_file)?;
    let (price_text, price_rows) = read(price_file)?;
    let bom = crate::bom::read(&bom_rows).map_err(|e| format!("{bom_file}: {}", e.message))?;
    let prices = prices(price_file, &price_rows)?;
    if bom.lines.is_empty() {
        return Err(format!("{bom_file} has no lines"));
    }
    // What could make the count of parts wrong.
    let mut doubts: Vec<String> = bom.notes.clone();
    doubts.extend(bom.unread.iter().filter(|u| u.starts_with("row ")).cloned());
    if bom.header.iter().any(|h| ["dnp", "dnf", "fit", "fitted", "populate", "do not populate", "do not fit"].contains(&h.to_lowercase().as_str())) {
        doubts.push("the BOM has a do-not-fit column, which is not read".into());
    }
    if !bom_text.ends_with('\n') || !price_text.ends_with('\n') {
        doubts.push("a file has no line end at its end and may be cut".into());
    }
    let (mut parts, mut unpriced, mut lines) = (0.0_f64, vec![], vec![]);
    for l in &bom.lines {
        if !(l.quantity >= 0. && l.quantity.is_finite()) {
            return Err(format!("{bom_file}: row {}: the quantity is no number of 0 or more", l.row));
        }
        let name = if l.designators.is_empty() { format!("row {}", l.row) } else { l.designators.join(" ") };
        let number = l.part_number.to_lowercase();
        let need = l.quantity * boards;
        let hit = prices
            .iter()
            .filter(|p| if number.is_empty() { p.mpn.is_empty() && !l.value.is_empty() && p.value == l.value && p.footprint == l.footprint } else { p.mpn == number })
            .filter(|p| p.from <= need)
            .max_by(|a, b| a.from.total_cmp(&b.from));
        match hit {
            Some(p) => {
                parts += p.price * l.quantity;
                lines.push((name, format!("{} x {} = {}", money(l.quantity), money(p.price), money(p.price * l.quantity))));
            }
            None => unpriced.push(format!("{name} ({})", if number.is_empty() { format!("{} {}", l.value, l.footprint) } else { l.part_number.clone() })),
        }
    }
    let total = parts + board + once / boards;
    let mut verdicts = vec![];
    let mut add = |what: &str, found: String, answer: Answer| verdicts.push(Verdict { place: vec!["Board".into()], what: what.into(), value: None, found, least: None, most: None, unit: String::new(), answer });
    let priced = if !unpriced.is_empty() { Answer::NotChecked(format!("No price for: {}.", unpriced.join("; "))) } else if !doubts.is_empty() { Answer::NotChecked(format!("{}.", doubts.join("; "))) } else { Answer::Held };
    add("every line has a price", format!("{} of {} lines priced", lines.len(), bom.lines.len()), priced.clone());
    if let Some(b) = budget {
        let found = format!("{}{} per board against {}", if unpriced.is_empty() { "" } else { "at least " }, money(total), money(b));
        let answer = if total > b + 1e-9 && doubts.is_empty() {
            Answer::Crossed
        } else if priced == Answer::Held {
            Answer::Held
        } else {
            Answer::NotChecked("Not every part is priced or counted for sure.".into())
        };
        add("budget", found, answer);
    }
    let head = format!("{}{} per board for {} boards: parts {}, bare board {}, one-time {}", if unpriced.is_empty() { "" } else { "At least " }, money(total), money(boards), money(parts), money(board), money(once / boards));
    let r = Report {
        title: "Cost of a board".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{head}. All {} boards: {}.", money(boards), money(total * boards)),
        places: vec!["What".into()],
        limits: verdicts.len(),
        verdicts,
        sources: vec![Source { name: bom_file.clone(), sha256: quarter_report::sha256(bom_text.as_bytes()) }, Source { name: price_file.clone(), sha256: quarter_report::sha256(price_text.as_bytes()) }],
        last_word: "The prices are those of your file. Tax, shipping, scrap and assembly are counted only where you wrote them in.".into(),
        ..Report::default()
    };
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, crate::cmd::points(&r));
    for (n, t) in &lines {
        words += &format!("{n}: {t}\n");
    }
    let json = json!({"headline": r.headline(), "exit_code": r.exit_code(), "per_board": total, "parts": parts, "boards": boards, "unpriced": unpriced, "doubts": doubts, "lines": lines});
    opts.end(&r, &words, &json)
}
