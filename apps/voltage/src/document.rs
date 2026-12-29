//! `voltage document specification|procedure|report ROWS.csv FRONT.csv` (row 148): a specification, a test procedure or a test report
//! written from a table, with what makes such a document useless found before it goes out: open points, words that nobody can test, a
//! step without an expected result, a result that is worse than its limit or closer to it than the equipment can tell. The report is
//! for values that a person read off; captures are judged by `voltage bench`, and test plans come from `voltage testplan`.

use quarter_report::{Answer, Cell, Part, Sign, Signer, Table, Verdict};

use crate::cmd::verdict;
use crate::testplan::{accuracy, amount, limit, Limit};

pub const USAGE: &str = "usage: voltage document specification REQUIREMENTS.csv FRONT.csv --to DOCUMENT.html [--json] [--company NAME] [--force]\n       voltage document procedure STEPS.csv FRONT.csv --to DOCUMENT.html [--json] [--company NAME] [--force]\n       voltage document report RESULTS.csv FRONT.csv --to DOCUMENT.html [--json] [--company NAME] [--force]\n         writes a specification, a test procedure or a test report as a page to sign, and checks it. FRONT.csv: Item,Text with title, number, revision, purpose, scope and author, for a procedure equipment and safety, and for a report equipment and unit, which says what was tested, with its serial number and revision; more rows become sections of their own. REQUIREMENTS.csv: ID,Section,Requirement,Limit,Condition,Verify by. A requirement says shall once; Limit is <= 50 mV, >= 85 %, 3.2..3.4 V, or observe: and what has to be seen; Verify by is test, analysis, inspection or demonstration. STEPS.csv: Step,Do,Expect,Record. Step rises from 1; Expect is what has to be seen or a limit; Record is yes when a value is written down, and then Expect is a limit with a number. RESULTS.csv: ID,Test,Condition,Limit,Result,Accuracy,By,Date. Limit is written as in REQUIREMENTS.csv. Result is the value with its unit, such as 3.31 V, or for observe: seen, or not seen and why; Accuracy is how far the equipment may be off, in the unit of the limit, such as 5 mV or +/-5 mV; numbers have a decimal point and no comma; Date is 2026-12-24. Voltage judges each result: PASS needs a value that is inside its limit by the accuracy or more, FAIL one that is outside it by more than the accuracy, and the rest is Not checked. Without an accuracy no value passes, and a value outside its limit fails; exit codes: 0 written and nothing found, 2 could not run, 3 written, and it contradicts itself or a result failed, 5 written, and something is open or cannot be tested";

/// Words that two readers read in two ways, or that leave the point open.
const VAGUE: [&str; 21] = ["adequate", "appropriate", "approximately", "as needed", "as required", "easy", "etc", "fast", "good", "if possible", "minimal", "maximize", "normal", "optimal", "quickly", "reasonable", "robust", "several", "sufficient", "typical", "user friendly"];
const OPEN: [&str; 5] = ["tbd", "tbc", "tba", "to be determined", "to be defined"];

/// Which of these stand in the text as whole words.
fn words<'a>(text: &str, all: &[&'a str]) -> Vec<&'a str> {
    let plain: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let plain = format!(" {} ", plain.split_whitespace().collect::<Vec<_>>().join(" "));
    all.iter().copied().filter(|w| plain.contains(&format!(" {w} "))).collect()
}

/// Whether a cell is empty or says that it is still to be filled in.
fn still_open(text: &str) -> bool {
    text.trim().is_empty() || text.contains("??") || !words(text, &OPEN).is_empty()
}

/// What is wrong with the words of a requirement or a step.
fn plain(place: &str, text: &str) -> Verdict {
    let (open, vague) = (words(text, &OPEN), words(text, &VAGUE));
    let bare = text.trim().is_empty() || text.contains("??");
    let answer = if bare || !open.is_empty() {
        Answer::NotChecked("It is still open.".into())
    } else if !vague.is_empty() {
        Answer::NotChecked("Nobody can test this word. Put a number or a thing to see in its place.".into())
    } else {
        Answer::Held
    };
    verdict(place, "says it in words that can be tested", open.into_iter().chain(vague).collect::<Vec<_>>().join(", "), answer)
}

/// A result against its limit. The true value may be off by the accuracy to both sides, and a value that is closer to a limit than
/// that is not called.
fn judged(given: &str, result: &str, off: &str) -> Answer {
    let open = |why: &str| Answer::NotChecked(why.into());
    if given.is_empty() {
        return open("It has no limit.");
    }
    let (least, most, unit) = match limit(given) {
        Err(e) => return Answer::NotChecked(format!("{e}.")),
        Ok(_) if still_open(given) => return open("Its limit is still open."),
        Ok(_) if result.is_empty() => return open("It has no result."),
        Ok(Limit::See(_)) => {
            let result = result.to_lowercase();
            return if result == "seen" { Answer::Held } else if result.starts_with("not seen") { Answer::Crossed } else { open("Write seen, or not seen and why.") };
        }
        Ok(Limit::Number(least, most, unit)) => (least, most, unit),
    };
    let Some((value, of)) = amount(result) else { return open("The result is not a value with its unit. Write it as 3.31 V, with a decimal point and no comma.") };
    if of.is_empty() && !unit.is_empty() {
        return open("The result has no unit.");
    }
    if of != unit {
        return Answer::NotChecked(format!("The result is in \"{of}\" and the limit in \"{unit}\"."));
    }
    // How far the value is inside the nearer limit. Under 0 it is outside.
    let room = least.map_or(f64::INFINITY, |l| value - l).min(most.map_or(f64::INFINITY, |m| m - value));
    // Binary fractions: 3.38 + 0.02 is a hair over 3.4.
    let hair = 1e-9 * [least, most, Some(value)].into_iter().flatten().fold(0., |m: f64, v| m.max(v.abs()));
    let off = match accuracy(off) {
        // Without the accuracy no value can pass. One that is outside its limit as it was read fails.
        None if off.is_empty() => return if room < -hair { Answer::Crossed } else { open("The accuracy of the equipment is not given.") },
        None => return open("The accuracy is not a number with its unit. Write it as 5 mV, with a decimal point and no comma."),
        Some((_, u)) if u != unit => return Answer::NotChecked(format!("The accuracy is in \"{u}\" and the limit in \"{unit}\".")),
        Some((off, _)) if off <= 0. => return open("The accuracy has to be above 0, for no equipment is without error."),
        Some((off, _)) => off,
    };
    if room >= off - hair {
        Answer::Held
    } else if room < -off - hair {
        Answer::Crossed
    } else {
        open("Too close to call: the value is closer to the limit than the accuracy of the equipment.")
    }
}

/// The rows of a test report, each result judged, and how many of them passed, failed and were not checked.
fn results(file: &str, t: &crate::table::Table, verdicts: &mut Vec<Verdict>) -> Result<(Part, [usize; 3]), String> {
    let (mut rows, mut seen, mut counts) = (vec![], vec![], [0; 3]);
    for r in &t.rows {
        let get = |c: &str| t.get(r, c);
        let id = get("id");
        if !quarter_report::record::requirement_ok(id) || seen.iter().any(|s: &String| s.eq_ignore_ascii_case(id)) {
            return Err(format!("{file}: the ID \"{id}\" is empty, has signs other than letters, digits, . _ and -, or is listed twice"));
        }
        seen.push(id.into());
        for (column, what) in [("test", "says what was tested"), ("condition", "says under which condition"), ("by", "says who tested it"), ("date", "has its date")] {
            let v = get(column);
            let open = still_open(v);
            if column == "date" && !open && !crate::cmd::day(v) {
                return Err(format!("{file}: {id}: the Date \"{v}\" is not a day written 2026-12-24"));
            }
            verdicts.push(verdict(id, what, v, if open { Answer::NotChecked("It is empty or still open.".into()) } else { Answer::Held }));
        }
        let answer = judged(get("limit"), get("result"), get("accuracy"));
        counts[match answer { Answer::Held => 0, Answer::Crossed => 1, Answer::NotChecked(_) => 2 }] += 1;
        let mut cells: Vec<Cell> = ["id", "test", "condition", "limit", "result", "accuracy"].iter().map(|c| Cell::from(get(c))).collect();
        cells.extend([Cell::from(answer.word()), Cell::from(answer.why()), Cell::from(get("by")), Cell::from(get("date"))]);
        rows.push(cells);
        verdicts.push(verdict(id, "meets its limit", format!("{}, limit {}", if get("result").is_empty() { "no result" } else { get("result") }, if get("limit").is_empty() { "not given" } else { get("limit") }), answer));
    }
    let head = ["ID", "Test", "Condition", "Limit", "Measured", "Accuracy", "Result", "Reason", "By", "Date"].map(String::from).into();
    Ok((Part::Table(Table { title: "Results".into(), head, rows }), counts))
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args.into_iter(), USAGE, &[])?;
    let [kind, file, front] = files.as_slice() else { return Err(USAGE.into()) };
    let (procedure, report) = match kind.as_str() {
        "specification" => (false, false),
        "procedure" => (true, false),
        "report" => (false, true),
        _ => return Err(USAGE.into()),
    };
    if opts.to.is_empty() {
        return Err("--to names the document to write".into());
    }
    let f = crate::table::read(front, &["item", "text"], &["item", "text"])?;
    let mut said: Vec<(String, String)> = vec![];
    for r in &f.rows {
        let item = f.get(r, "item");
        if item.is_empty() || said.iter().any(|s| s.0.eq_ignore_ascii_case(item)) {
            return Err(format!("{front}: a row has no Item, or {item} has two rows"));
        }
        said.push((item.into(), f.get(r, "text").into()));
    }
    let text = |item: &str| said.iter().find(|s| s.0.eq_ignore_ascii_case(item)).map_or("", |s| s.1.as_str());
    let mut needed = vec!["title", "number", "revision", "purpose", "scope", "author"];
    if procedure {
        needed.extend(["equipment", "safety"]);
    }
    if report {
        needed.extend(["equipment", "unit"]);
    }
    let mut verdicts: Vec<Verdict> = vec![];
    for item in &needed {
        let open = still_open(text(item));
        verdicts.push(verdict("Front", format!("has its {item}"), "", if open { Answer::NotChecked("It is empty or still open.".into()) } else { Answer::Held }));
    }
    for (item, t) in said.iter().filter(|s| !needed.iter().any(|n| s.0.eq_ignore_ascii_case(n))) {
        let open = still_open(t);
        verdicts.push(verdict("Front", format!("has its {item}"), "", if open { Answer::NotChecked("It is empty or still open.".into()) } else { Answer::Held }));
    }
    let mut parts = vec![Part::Facts(["number", "revision", "author"].iter().map(|i| ((*i).to_string(), text(i).to_string())).collect())];
    for (item, t) in said.iter().filter(|s| !["title", "number", "revision", "author"].iter().any(|i| s.0.eq_ignore_ascii_case(i))) {
        parts.push(Part::Head(item.clone()));
        parts.push(Part::Text(t.clone()));
    }
    let known: &[&str] = if report { &["id", "test", "condition", "limit", "result", "accuracy", "by", "date"] } else if procedure { &["step", "do", "expect", "record"] } else { &["id", "section", "requirement", "limit", "condition", "verify by"] };
    let t = crate::table::read(file, known, known)?;
    let mut counted = String::new();
    if report {
        let (part, [passed, failed, open]) = results(file, &t, &mut verdicts)?;
        counted = format!(": {passed} passed, {failed} failed, {open} not checked");
        parts.push(Part::Text(format!("Of {} results {passed} passed, {failed} failed and {open} are not checked.", t.rows.len())));
        parts.push(part);
    } else if procedure {
        let mut rows = vec![];
        for (k, r) in t.rows.iter().enumerate() {
            let get = |c: &str| t.get(r, c);
            let place = format!("Step {}", get("step"));
            if get("step") != (k + 1).to_string() {
                verdicts.push(verdict(&place, format!("is number {} in its order", k + 1), "", Answer::Crossed));
            }
            verdicts.push(plain(&place, get("do")));
            let record = match get("record").to_lowercase().as_str() {
                "yes" => true,
                "no" | "" => false,
                w => return Err(format!("{file}: {place}: Record is yes or no, not \"{w}\"")),
            };
            let number = matches!(limit(get("expect")), Ok(Limit::Number(..)));
            verdicts.push(if get("expect").is_empty() {
                verdict(&place, "says what has to happen", "", Answer::NotChecked("Expect is empty, so nobody knows whether to go on.".into()))
            } else if record && !number {
                verdict(&place, "has a limit for what is written down", get("expect"), Answer::NotChecked("Write it as <= 50 mV, >= 85 % or 3.2..3.4 V, with a decimal point and no comma.".into()))
            } else if number {
                verdict(&place, "says what has to happen", get("expect"), Answer::Held)
            } else {
                plain(&place, get("expect"))
            });
            // The person at the bench writes into the last two.
            let mut cells: Vec<Cell> = ["step", "do", "expect"].iter().map(|c| Cell::from(get(c))).collect();
            cells.extend([Cell::from(if record { "value:" } else { "seen:" }), Cell::Empty]);
            rows.push(cells);
        }
        parts.push(Part::Table(Table { title: "Steps".into(), head: ["Step", "Do", "Expect", "Result", "By"].map(String::from).into(), rows }));
    } else {
        let mut sections: Vec<(String, Vec<Vec<Cell>>)> = vec![];
        let mut seen: Vec<String> = vec![];
        for r in &t.rows {
            let get = |c: &str| t.get(r, c);
            let id = get("id");
            if !quarter_report::record::requirement_ok(id) || seen.iter().any(|s| s.eq_ignore_ascii_case(id)) {
                return Err(format!("{file}: the ID \"{id}\" is empty, has signs other than letters, digits, . _ and -, or stands there twice"));
            }
            seen.push(id.into());
            verdicts.push(plain(id, get("requirement")));
            let shall = get("requirement").to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| *w == "shall").count();
            verdicts.push(verdict(id, "says shall, once", format!("{shall} times"), match shall {
                1 => Answer::Held,
                0 => Answer::NotChecked("Without shall it is a remark and no requirement.".into()),
                _ => Answer::NotChecked("Two requirements in one cannot pass and fail on their own. Part them.".into()),
            }));
            let condition = get("condition");
            let open = still_open(condition);
            verdicts.push(verdict(id, "says under which condition", condition, if open { Answer::NotChecked("The condition is empty or still open.".into()) } else { Answer::Held }));
            let by = get("verify by").to_lowercase();
            let limited = limit(get("limit"));
            verdicts.push(verdict(id, "can be verified", format!("{} {by}", get("limit")).trim(), match (&limited, by.as_str()) {
                (_, "") => Answer::NotChecked("Verify by is empty.".into()),
                (_, w) if !["test", "analysis", "inspection", "demonstration"].contains(&w) => return Err(format!("{file}: {id}: Verify by is test, analysis, inspection or demonstration, not \"{w}\"")),
                (Err(_), _) if get("limit").is_empty() => Answer::NotChecked("It has no limit.".into()),
                (Err(e), _) => Answer::NotChecked(format!("{e}.")),
                (Ok(_), _) if still_open(get("limit")) => Answer::NotChecked("Its limit is still open.".into()),
                (Ok(Limit::See(_)), "test" | "analysis") => Answer::NotChecked("A test or an analysis gives a number, and the limit has none.".into()),
                _ => Answer::Held,
            }));
            let row = ["id", "requirement", "limit", "condition", "verify by"].iter().map(|c| Cell::from(get(c))).collect();
            let section = if get("section").is_empty() { "General" } else { get("section") };
            match sections.iter_mut().find(|s| s.0.eq_ignore_ascii_case(section)) {
                Some(s) => s.1.push(row),
                None => sections.push((section.into(), vec![row])),
            }
        }
        for (title, rows) in sections {
            parts.push(Part::Table(Table { title, head: ["ID", "Requirement", "Limit", "Condition", "Verify by"].map(String::from).into(), rows }));
        }
    }
    let title = if text("title").is_empty() { "Without a title" } else { text("title") };
    let (what, of) = if report { ("Test report", "results") } else if procedure { ("Test procedure", "steps") } else { ("Specification", "requirements") };
    let mut r = crate::rows_b::report(&format!("{title}: {}", what.to_lowercase()), &opts, format!("{what} {}, revision {}, with {} {of}{counted}.", text("number"), text("revision"), t.rows.len()), "Where", verdicts);
    r.parts = parts;
    r.sources = vec![crate::cmd::source(file, &t.bytes), crate::cmd::source(front, &f.bytes)];
    let last = if report {
        "The values are those that a person wrote into the table. Voltage compared them with their limits. Whether the tests show what they have to is for the people who sign."
    } else {
        "The checks are of the form. Whether these are the right requirements or steps is for the people who sign."
    };
    r.last_word = last.into();
    r.sign = Some(Sign { signers: ["Written by", "Checked by", "Approved by"].map(|role| Signer { role: role.into(), name: if role == "Written by" { text("author").into() } else { String::new() }, ..Signer::default() }).into() });
    crate::cmd::finish(&opts, &r, "")
}
