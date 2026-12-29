//! `voltage bringup DESIGN RAILS.csv` (rows 98, 100 and 103): the plan of the first power-up of a board, made from the design
//! and a table of its rails, and the same table held against the plan once it is filled in at the bench.
//!
//! The order comes from the table: a rail comes after the one that feeds it. Every rail is measured to ground before anything
//! is powered. A voltage counts only when the resistance of its rail was good and the rail that feeds it is good. The output of a
//! regulator is measured before its link is closed, and a rail without its loads before they are fitted. What nobody measured is
//! Not checked.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Table};

use crate::circuit::{letters, like_supply, supply};
use crate::cmd::{number, verdict};
use crate::netlist::Netlist;
use crate::pcb::net_named;

pub const USAGE: &str = "usage: voltage bringup BOARD.kicad_pcb|SCHEMATIC.kicad_sch RAILS.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the plan of the first power-up, step by step, and the results held against it. RAILS.csv: Rail,From,Volts,Tolerance %,Least ohm,Limit mA,Link,Test point,Ohm,Measured, and when you want them Unfit,Before link,Loaded. From is the rail that feeds it, empty for the input of the board, or - for a net that is no rail; Limit mA is the current limit of the bench supply, for an input; Link is the 0 ohm resistor, jumper or bead that parts the rail from its regulator; Test point is where it is measured, found by itself when it is called TP1, TP2 and so on. Unfit names the loads that stay off the board until the rail is good, with spaces between them. Fill in Ohm (rail to ground, power off; OL when the meter shows no reading), Before link (volts at the regulator with the link open), Measured (volts, without the Unfit loads) and Loaded (volts, with them fitted) at the bench, and run it again; exit codes: 0 all good, 2 could not run, 3 a rail is not, 5 something is not measured or not known";

struct Rail {
    net: String,
    from: Option<String>,
    volts: Option<f64>,
    within: Option<f64>,
    least: Option<f64>,
    limit: Option<f64>,
    link: String,
    point: String,
    ohm: Option<f64>,
    measured: Option<f64>,
    unfit: Vec<String>,
    before: Option<f64>,
    loaded: Option<f64>,
}

/// The rails, each after the one that feeds it.
fn in_order(mut rails: Vec<Rail>) -> Result<Vec<Rail>, String> {
    let mut out: Vec<Rail> = vec![];
    while !rails.is_empty() {
        let next = rails.iter().position(|r| match &r.from {
            None => true,
            Some(f) => out.iter().any(|o| o.net == *f),
        });
        match next {
            Some(i) => out.push(rails.remove(i)),
            None => return Err(format!("these rails feed each other in a ring, so there is no order: {}", rails.iter().map(|r| r.net.as_str()).collect::<Vec<_>>().join(", "))),
        }
    }
    Ok(out)
}

/// The nets that a part is on.
fn nets_of<'a>(list: &'a Netlist, part: &str) -> BTreeSet<&'a str> {
    list.nets.iter().filter(|(_, all)| all.iter().any(|p| p.part == part)).map(|(n, _)| n.as_str()).collect()
}

/// Whether the link parts this rail from another net, and which.
fn linked(list: &Netlist, link: &str, rail: &str) -> Result<String, Answer> {
    let Some(part) = list.parts.iter().find(|p| p.name == link) else { return Err(Answer::NotChecked(format!("The design has no component {link}."))) };
    let nets = nets_of(list, link);
    if !nets.contains(rail) || nets.len() != 2 {
        return Err(Answer::Crossed);
    }
    let zero = letters(link) == "R" && crate::value::parse_eng(&part.value) == Some(0.);
    if !zero && !["JP", "SJ", "FB"].contains(&letters(link)) {
        return Err(Answer::Crossed);
    }
    Ok(nets.into_iter().find(|n| *n != rail).unwrap_or_default().to_string())
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args, USAGE, &[])?;
    let [design, table_file] = files.as_slice() else { return Err(USAGE.into()) };
    let circuit = crate::circuit::read(design.as_ref())?;
    let list = &circuit.list;
    let known = ["rail", "from", "volts", "tolerance %", "least ohm", "limit ma", "link", "test point", "ohm", "measured", "unfit", "before link", "loaded"];
    let table = crate::table::read(table_file, &known, &["rail", "from", "volts", "tolerance %", "least ohm"])?;
    let asks_before = table.has("before link");
    let (mut rails, mut aside): (Vec<Rail>, Vec<String>) = (vec![], vec![]);
    for row in &table.rows {
        let written = table.get(row, "rail");
        let net = net_named(list.nets.keys(), written).map_err(|e| format!("{table_file}: {e}"))?.clone();
        if crate::bring::ground(&net) {
            return Err(format!("{table_file}: {written} is ground, not a rail"));
        }
        if rails.iter().any(|r| r.net == net) || aside.contains(&net) {
            return Err(format!("{table_file}: {written} has two rows"));
        }
        let from = match table.get(row, "from") {
            "" => None,
            "-" => {
                aside.push(net);
                continue;
            }
            f => Some(net_named(list.nets.keys(), f).map_err(|e| format!("{table_file}: {e}"))?.clone()),
        };
        let cell = |c: &str| number(table_file, written, c, table.get(row, c));
        let above = |c: &str| cell(c).and_then(|v| if v.is_some_and(|v| v <= 0.) { Err(format!("{table_file}: {written}: {c} has to be above 0")) } else { Ok(v) });
        let ohm = if table.get(row, "ohm").eq_ignore_ascii_case("ol") { Some(f64::INFINITY) } else { cell("ohm")? };
        if ohm.is_some_and(|v| v < 0.) {
            return Err(format!("{table_file}: {written}: Ohm is below 0. Turn the leads round, and discharge the board first"));
        }
        // A measured value that no check would look at is refused, not passed over.
        for (column, needs) in [("loaded", "unfit"), ("before link", "link")] {
            if !table.get(row, column).is_empty() && table.get(row, needs).is_empty() {
                return Err(format!("{table_file}: {written} has a value under {column}, and nothing under {needs}"));
            }
        }
        rails.push(Rail {
            from,
            volts: cell("volts")?,
            within: above("tolerance %")?,
            least: above("least ohm")?,
            limit: above("limit ma")?,
            link: table.get(row, "link").into(),
            point: table.get(row, "test point").into(),
            ohm,
            measured: cell("measured")?,
            unfit: table.get(row, "unfit").split_whitespace().map(String::from).collect(),
            before: cell("before link")?,
            loaded: cell("loaded")?,
            net,
        });
    }
    if rails.is_empty() {
        return Err(format!("{table_file} has no rail"));
    }
    for r in &rails {
        if let Some(f) = r.from.as_ref().filter(|f| !rails.iter().any(|o| o.net == **f)) {
            return Err(format!("{table_file}: {} comes from {f}, which has no row", r.net));
        }
    }
    let rails = in_order(rails).map_err(|e| format!("{table_file}: {e}"))?;
    let mut verdicts = vec![];
    let mut good: BTreeSet<&str> = BTreeSet::new();
    let mut steps: Vec<(String, String)> = vec![("No power. Look the board over and check it for shorts (voltage inspect).".into(), "clean".into())];
    let mut powered: Vec<(String, String)> = vec![];
    let mut loads = vec![];
    let say = |v: Option<f64>, unit: &str| v.map_or("? (not in the table)".to_string(), |v| format!("{v} {unit}"));
    for r in &rails {
        let on = |part: &str| list.nets[&r.net].iter().any(|p| p.part == part);
        // Where it is measured.
        let found: Vec<&str> = if r.point.is_empty() {
            list.nets[&r.net].iter().map(|p| p.part.as_str()).filter(|p| letters(p) == "TP").collect()
        } else {
            vec![r.point.as_str()]
        };
        let missing = |p: &str| !on(p) || list.parts.iter().any(|x| x.name == p && x.dnp);
        let answer = if found.is_empty() || found.iter().all(|p| missing(*p)) { Answer::Crossed } else { Answer::Held };
        let at = found.iter().find(|p| !missing(**p)).copied();
        verdicts.push(verdict(&r.net, "has a place to measure", match (at, found.first()) { (Some(p), _) => p.to_string(), (None, Some(p)) => format!("{p} is not fitted on this net"), _ => "no test point on this net".into() }, answer));
        let at = at.map_or("a pad of the rail".to_string(), String::from);
        // The link that parts it from its regulator.
        let mut other = None;
        if !r.link.is_empty() {
            let (words, answer) = match linked(list, &r.link, &r.net) {
                Ok(n) => {
                    let w = format!("{} parts it from {n}", r.link);
                    other = Some(n);
                    (w, Answer::Held)
                }
                Err(a) => (format!("{} is no 0 ohm resistor, jumper or bead between this rail and one other net", r.link), a),
            };
            verdicts.push(verdict(&r.net, "can be parted from its regulator", words, answer));
        } else if r.from.is_some() {
            verdicts.push(verdict(&r.net, "can be parted from its regulator", "", Answer::NotChecked("The table names no link for it.".into())));
        }
        if r.from.is_none() && r.limit.is_none() {
            verdicts.push(verdict(&r.net, "current limit of the bench supply", "", Answer::NotChecked("The table has no Limit mA for this input.".into())));
        }
        // The loads: what is on the rail, and what stays off until it is good.
        let chips: BTreeSet<&str> = list.nets[&r.net].iter().map(|p| p.part.as_str()).filter(|p| ["U", "IC", "J", "P", "K", "M", "Q", "LED", "D"].contains(&letters(p)) && !missing(p)).collect();
        let names = |all: &[&str]| if all.is_empty() { "none".to_string() } else { all.join(", ") };
        loads.push(vec![r.net.as_str().into(), names(&chips.iter().copied().collect::<Vec<_>>()).into(), names(&r.unfit.iter().map(String::as_str).collect::<Vec<_>>()).into()]);
        for u in &r.unfit {
            let what = format!("{u} can stay off until the rail is good");
            let feeds = other.is_some() && r.link == *u;
            let (words, answer) = if !list.parts.iter().any(|p| p.name == *u) {
                (String::new(), Answer::NotChecked(format!("The design has no component {u}.")))
            } else if !on(u) {
                (format!("{u} is not on this rail"), Answer::Crossed)
            } else if missing(u) {
                (format!("{u} is not fitted in the design at all"), Answer::Crossed)
            } else if feeds || found.contains(&u.as_str()) {
                (format!("{u} is the link or the test point of the rail"), Answer::Crossed)
            } else {
                (String::new(), Answer::Held)
            };
            verdicts.push(verdict(&r.net, what, words, answer));
        }
        // To ground, with the power off.
        let ohm = match (r.least, r.ohm) {
            (None, _) => Answer::NotChecked("The table has no Least ohm for it.".into()),
            (_, None) => Answer::NotChecked("It is not measured yet.".into()),
            (Some(least), Some(is)) => if is >= least { Answer::Held } else { Answer::Crossed },
        };
        let whole = ohm == Answer::Held;
        verdicts.push(verdict(&r.net, format!("to ground, power off, at least {}", say(r.least, "ohm")), r.ohm.map_or(String::new(), |v| if v.is_finite() { format!("{v} ohm") } else { "no reading (OL)".into() }), ohm));
        steps.push((format!("Power off: measure {} to ground at {at}.", r.net), format!("at least {}", say(r.least, "ohm"))));
        // The voltage.
        let band = r.volts.zip(r.within).map(|(v, p)| {
            let d = v.abs() * p / 100.;
            (v - d, v + d)
        });
        let source = r.from.as_ref().map_or(true, |f| good.contains(f.as_str()));
        let outside = |v: f64| band.map_or(false, |(a, b)| {
            let dust = 1e-9 * v.abs().max(b.abs());
            v < a - dust || v > b + dust
        });
        let limits = band.map_or("? (not in the table)".to_string(), |(a, b)| format!("{a:.4} V to {b:.4} V"));
        // The regulator, before its link is closed.
        let mut ready = true;
        if let Some(n) = other.as_ref().filter(|_| asks_before) {
            let answer = match r.before {
                _ if band.is_none() => Answer::NotChecked("The table needs Volts and Tolerance % for it.".into()),
                None => Answer::NotChecked("It is not measured yet.".into()),
                Some(v) if outside(v) => Answer::Crossed,
                Some(_) if !source => Answer::NotChecked(format!("{}, which feeds it, was not found good first.", r.from.as_deref().unwrap_or("The rail"))),
                Some(_) => Answer::Held,
            };
            ready = answer == Answer::Held;
            verdicts.push(verdict(&r.net, format!("regulator output {n} with {} open, {limits}", r.link), r.before.map_or(String::new(), |v| format!("{v} V")), answer));
        }
        let answer = match (band, r.measured) {
            (None, _) => Answer::NotChecked("The table needs Volts and Tolerance % for it.".into()),
            (_, None) => Answer::NotChecked("It is not measured yet.".into()),
            (Some(_), Some(v)) => {
                if outside(v) {
                    Answer::Crossed
                } else if !whole {
                    Answer::NotChecked("Its resistance to ground was not found good first.".into())
                } else if !source {
                    Answer::NotChecked(format!("{}, which feeds it, was not found good first.", r.from.as_deref().unwrap_or("The rail")))
                } else if !ready {
                    Answer::NotChecked("The regulator was not found good before its link was closed.".into())
                } else {
                    Answer::Held
                }
            }
        };
        let mut up = answer == Answer::Held;
        verdicts.push(verdict(&r.net, format!("voltage, {limits}"), r.measured.map_or(String::new(), |v| format!("{v} V")), answer));
        if !r.unfit.is_empty() {
            let answer = match r.loaded {
                _ if band.is_none() => Answer::NotChecked("The table needs Volts and Tolerance % for it.".into()),
                None => Answer::NotChecked("It is not measured yet.".into()),
                Some(v) if outside(v) => Answer::Crossed,
                Some(_) if !up => Answer::NotChecked("The rail was not found good without its loads first.".into()),
                Some(_) => Answer::Held,
            };
            up = answer == Answer::Held;
            verdicts.push(verdict(&r.net, format!("voltage with {} fitted, {limits}", r.unfit.join(", ")), r.loaded.map_or(String::new(), |v| format!("{v} V")), answer));
        }
        if up {
            good.insert(r.net.as_str());
        }
        match (&r.from, &other) {
            (None, _) => powered.push((format!("Set the bench supply for {} to {}, current limit {}. Switch it on.", r.net, say(r.volts, "V"), say(r.limit, "mA")), "the supply is not in current limit".into())),
            (Some(f), Some(n)) => {
                powered.push((format!("{f} is good. With {} open, measure the regulator output {n}.", r.link), limits.clone()));
                powered.push((format!("Power off. Close {}. Power on.", r.link), "the supply is not in current limit".into()));
            }
            (Some(f), None) => powered.push((format!("{f} is good, and {} comes up with it.", r.net), "the supply is not in current limit".into())),
        }
        powered.push((format!("Measure {} at {at}.", r.net), format!("{limits}. If not: power off, and do not go on")));
        if !r.unfit.is_empty() {
            powered.push((format!("Power off. Fit {}. Measure {} to ground at {at} again.", r.unfit.join(", "), r.net), format!("at least {}", say(r.least, "ohm"))));
            powered.push((format!("Power on. Measure {} at {at} with {} fitted.", r.net, r.unfit.join(", ")), format!("{limits}, and the supply is not in current limit")));
        }
    }
    let open: Vec<&str> = rails.iter().filter(|r| !r.link.is_empty()).map(|r| r.link.as_str()).collect();
    if !open.is_empty() {
        steps.push((format!("Leave these links open: {}.", open.join(", ")), "each rail is apart from its regulator".into()));
    }
    let off: BTreeSet<&str> = rails.iter().flat_map(|r| &r.unfit).map(String::as_str).collect();
    if !off.is_empty() {
        steps.insert(0, (format!("Leave these loads off the board: {}.", off.into_iter().collect::<Vec<_>>().join(", ")), "each is fitted when its rail is good".into()));
    }
    steps.extend(powered);
    // A supply of the design that the table says nothing about.
    for (net, pins) in &list.nets {
        let rail = !crate::bring::ground(net) && !net.starts_with("unconnected-(") && pins.len() > 1 && (supply(net) || like_supply(list, net));
        if rail && !aside.contains(net) && !rails.iter().any(|r| r.net == *net) {
            verdicts.push(verdict(net, "in the table", "", Answer::NotChecked("It looks like a supply, and the table has no row for it. Write - under From when it is none.".into())));
        }
    }
    let next = rails.iter().find(|r| !good.contains(r.net.as_str())).map(|r| r.net.clone());
    let mut sources = circuit.sources();
    sources.push(crate::cmd::source(table_file, &table.bytes));
    let mut more: String = steps.iter().enumerate().map(|(i, s)| format!("{}. {} Expect: {}.\n", i + 1, s.0, s.1)).collect();
    if !aside.is_empty() {
        more += &format!("No rails, as your table says: {}.\n", aside.join(", "));
    }
    more += &next.map_or("Every rail is up.\n".to_string(), |n| format!("Next rail: {n}.\n"));
    let r = quarter_report::Report {
        title: "Bring-up plan".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} rails in the order {}. {} good.", circuit.name, rails.len(), rails.iter().map(|r| r.net.as_str()).collect::<Vec<_>>().join(", "), good.len()),
        places: vec!["Rail".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Steps".into(), head: ["Step", "Do", "Expect", "Found"].map(String::from).into(), rows: steps.iter().enumerate().map(|(i, s)| vec![(i + 1).to_string().into(), s.0.as_str().into(), s.1.as_str().into(), "".into()]).collect() }), Part::Table(Table { title: "Loads".into(), head: ["Rail", "Chips, connectors and drivers on it", "Left off until it is good"].map(String::from).into(), rows: loads })],
        sources,
        last_word: "Volts, tolerances and least resistances are the ones of your table. The voltage of a regulator output before its link is closed is held only when the table has the column Before link. A resistance that is measured again with the loads fitted is a step for the bench. Which loads a rail may start without is for the engineer. Sequencing that the regulators do by themselves is in voltage bench.".into(),
        ..quarter_report::Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
