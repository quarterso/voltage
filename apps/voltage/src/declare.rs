//! `voltage compliance FACTS.csv --for fcc|eu --model M --maker NAME --draft FILES.csv` (row 141): writes the declaration, the label and, for the
//! FCC, the words for the user, from the facts of a product that a laboratory has tested, and the table that `voltage compliance` checks.
//!
//! Nothing here is signed: the day and the name in the table stay empty until a person has read the declaration and signed it. Without a
//! test report beside the table nothing is written, for the words say that the product complies.
//!
//! The words are those of 47 CFR 15.19(a)(3), 15.21 and 15.105, and of annex IV of 2014/30/EU and annex VI of 2011/65/EU.

use std::io::Write as _;
use std::path::Path;

use crate::cmd::{day, Opts};

pub(crate) const STATEMENT: &str = "This device complies with part 15 of the FCC Rules. Operation is subject to the following two conditions: (1) This device may not cause harmful interference, and (2) this device must accept any interference received, including interference that may cause undesired operation.";
const CHANGES: &str = "Changes or modifications not expressly approved by the party responsible for compliance could void the user's authority to operate the equipment.";
const CLASS_A: &str = "This equipment has been tested and found to comply with the limits for a Class A digital device, pursuant to part 15 of the FCC Rules. These limits are designed to provide reasonable protection against harmful interference when the equipment is operated in a commercial environment. This equipment generates, uses, and can radiate radio frequency energy and, if not installed and used in accordance with the instruction manual, may cause harmful interference to radio communications. Operation of this equipment in a residential area is likely to cause harmful interference in which case the user will be required to correct the interference at his own expense.";
const CLASS_B: &str = "This equipment has been tested and found to comply with the limits for a Class B digital device, pursuant to part 15 of the FCC Rules. These limits are designed to provide reasonable protection against harmful interference in a residential installation. This equipment generates, uses and can radiate radio frequency energy and, if not installed and used in accordance with the instructions, may cause harmful interference to radio communications. However, there is no guarantee that interference will not occur in a particular installation. If this equipment does cause harmful interference to radio or television reception, which can be determined by turning the equipment off and on, the user is encouraged to try to correct the interference by one or more of the following measures:";
const MEASURES: [&str; 4] = ["Reorient or relocate the receiving antenna.", "Increase the separation between the equipment and receiver.", "Connect the equipment into an outlet on a circuit different from that to which the receiver is connected.", "Consult the dealer or an experienced radio/TV technician for help."];

/// The two letters on their grid of 28 by 20, as in annex II of Regulation (EC) No 765/2008: rings of 10 outside and 7 inside. At least 5 mm high.
const CE: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 280 200\" style=\"height:6mm;width:8.4mm\"><title>CE</title><path d=\"M110,199.499A100,100 0 0 1 100,200A100,100 0 0 1 100,0A100,100 0 0 1 110,0.501L110,30.718A70,70 0 0 0 100,30A70,70 0 0 0 100,170A70,70 0 0 0 110,169.282Z\"/><path d=\"M280,199.499A100,100 0 0 1 270,200A100,100 0 0 1 270,0A100,100 0 0 1 280,0.501L280,30.718A70,70 0 0 0 270,30A70,70 0 0 0 201.626,85L260,85L260,115L201.626,115A70,70 0 0 0 270,170A70,70 0 0 0 280,169.282Z\"/></svg>";

/// The names of the facts, in small letters.
const FIELDS: [&str; 12] = ["product", "address", "contact", "class", "standard", "place", "signer", "function", "serial", "report", "report date", "report by"];

/// Words of a person as they go into a page.
fn safe(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A cell of a table.
fn cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}

fn page(title: &str, body: &str) -> String {
    format!("<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title>\n<style>body {{ font: 11pt sans-serif; max-width: 170mm; margin: 15mm }} .label {{ border: 0.2mm solid #000; padding: 3mm; width: 70mm; font-size: 7pt }} .line {{ border-bottom: 0.2mm solid #000; height: 14mm; width: 80mm }}</style></head>\n<body>\n{body}</body></html>\n")
}

pub(crate) fn run(file: &str, market: &str, model: &str, maker: &str, draft: &str, opts: &Opts) -> Result<i32, String> {
    if !opts.to.is_empty() || opts.json {
        return Err("--draft writes its own files, and takes neither --to nor --json".into());
    }
    let table = crate::table::read(file, &["field", "value"], &["field", "value"])?;
    let mut facts: Vec<(String, String)> = vec![];
    for row in &table.rows {
        let (field, value) = (table.get(row, "field").to_lowercase(), table.get(row, "value").to_string());
        if !FIELDS.contains(&field.as_str()) {
            return Err(format!("{file}: the Field \"{field}\" is not one of {}", FIELDS.join(", ")));
        }
        if field != "standard" && facts.iter().any(|f| f.0 == field) {
            return Err(format!("{file}: {field} is there twice"));
        }
        if value.chars().any(char::is_control) {
            return Err(format!("{file}: {field} has more than one line"));
        }
        if !value.is_empty() {
            facts.push((field, value));
        }
    }
    let may = |name: &str| facts.iter().find(|f| f.0 == name).map(|f| f.1.as_str());
    let must = |name: &str| may(name).ok_or_else(|| format!("{file} does not say {name}"));
    let (product, address, place, signer, function) = (must("product")?, must("address")?, must("place")?, must("signer")?, must("function")?);
    let (report, tested, by) = (must("report")?, must("report date")?, must("report by")?);
    let today = quarter_report::today();
    if !day(tested) || tested > today.as_str() {
        return Err(format!("{file}: report date is a day up to now, such as 2026-12-24, not \"{tested}\""));
    }
    let plain = |name: &str| !name.is_empty() && Path::new(name).components().count() == 1 && Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain(report) || !plain(draft) || !draft.to_lowercase().ends_with(".csv") {
        return Err(format!("the report and the table after --draft are names of files beside {file}, and the table ends with .csv"));
    }
    let folder = Path::new(file).parent().unwrap_or(Path::new("")).to_path_buf();
    let bytes = quarter_report::read_file(folder.join(report), crate::csv::LARGEST_CAPTURE).map_err(|e| format!("the test report {report} was not opened, and without it nothing is declared: {e}"))?;
    if bytes.is_empty() {
        return Err(format!("the test report {report} is empty, and without it nothing is declared"));
    }

    let signature = format!("<p>Place and date of issue: {}, ____________________</p>\n<p>{}, {}</p>\n<p>Signature:</p><div class=\"line\"></div>\n", safe(place), safe(signer), safe(function));
    let (p, m, k, a) = (safe(product), safe(model), safe(maker), safe(address));
    let serial = may("serial").map(|s| format!("<br>Serial number: {}", safe(s))).unwrap_or_default();
    // Name, item and text of each file.
    let mut files: Vec<(&str, &str, String)> = vec![];
    if market == "fcc" {
        let contact = must("contact")?;
        if !crate::compliance::contact(contact) {
            return Err(format!("{file}: contact is a telephone number or an Internet contact of the responsible party (47 CFR 2.1077), not \"{contact}\""));
        }
        let note = match may("class").map(str::to_lowercase).as_deref() {
            Some("a") => format!("<p>Note: {CLASS_A}</p>\n"),
            Some("b") => format!("<p>Note: {CLASS_B}</p>\n<ul>\n{}</ul>\n", MEASURES.iter().map(|x| format!("<li>{x}</li>\n")).collect::<String>()),
            _ => return Err(format!("{file}: class is A or B, as the report has it")),
        };
        files.push(("declaration.html", "Declaration", page("Supplier's Declaration of Conformity", &format!("<h1>Supplier's Declaration of Conformity</h1>\n<p>47 CFR 2.1077, compliance information</p>\n<p>Product: {p}<br>Model: {m}{serial}</p>\n<p>{STATEMENT}</p>\n<p>Responsible party in the United States: {k}<br>{a}<br>{}</p>\n{signature}", safe(contact)))));
        files.push(("label.html", "Label", page("Label", &format!("<div class=\"label\"><b>{k}</b><br>{p}<br>Model: {m}{serial}<p>{STATEMENT}</p></div>\n"))));
        files.push(("user.html", "User information", page("Information for the user", &format!("<h1>{p}, model {m}</h1>\n<p>{CHANGES}</p>\n{note}"))));
    } else {
        let standards: Vec<&str> = facts.iter().filter(|f| f.0 == "standard").map(|f| f.1.as_str()).collect();
        let emc = |s: &str| crate::compliance::EMC.iter().any(|e| s.to_lowercase().starts_with(e));
        if !standards.iter().any(|s| emc(s)) {
            return Err(format!("{file} has no row standard with a standard for EMC, such as EN 55032 with its year, as the report names it"));
        }
        let list: String = standards.iter().map(|s| format!("<li>{}</li>\n", safe(s))).collect();
        files.push(("declaration.html", "Declaration", page("EU declaration of conformity", &format!("<h1>EU declaration of conformity</h1>\n<ol>\n<li>Product: {p}, model {m}{serial}</li>\n<li>Name and address of the manufacturer: {k}, {a}</li>\n<li>This declaration of conformity is issued under the sole responsibility of the manufacturer.</li>\n<li>Object of the declaration: {p}, model {m}</li>\n<li>The object of the declaration described above is in conformity with the relevant Union harmonisation legislation: Directive 2014/30/EU, electromagnetic compatibility; Directive 2011/65/EU of the European Parliament and of the Council of 8 June 2011 on the restriction of the use of certain hazardous substances in electrical and electronic equipment.</li>\n<li>Harmonised standards and other technical specifications in relation to which conformity is declared:\n<ul>\n{list}</ul></li>\n<li>Signed for and on behalf of: {k}</li>\n</ol>\n{signature}"))));
        files.push(("label.html", "Label", page("Label", &format!("<div class=\"label\"><b>{k}</b><br>{a}<br>{p}<br>Model: {m}{serial}<p>{CE}</p></div>\n"))));
    }

    let row = |cells: [&str; 7]| cells.map(cell).join(",") + "\n";
    let mut out = row(["Item", "File", "Text", "Model", "Date", "Signed by", "SHA-256"]);
    // A PDF needs a copy of its words, which the person makes.
    let words = Path::new(report).with_extension("txt");
    let words = words.to_str().filter(|w| *w != report && folder.join(w).is_file()).unwrap_or("");
    out += &row(["Test report", report, words, model, tested, by, &quarter_report::sha256(&bytes)]);
    for (name, item, text) in &files {
        // The declaration changes when it is signed, so its sum is for the person to put in then.
        let sum = if *item == "Declaration" { String::new() } else { quarter_report::sha256(text.as_bytes()) };
        out += &row([item, name, "", model, "", "", &sum]);
    }
    let all: Vec<(&str, &str)> = files.iter().map(|f| (f.0, f.2.as_str())).chain([(draft, out.as_str())]).collect();
    // The facts and the report are never written over, also not with --force.
    let own = Path::new(file).file_name().and_then(|n| n.to_str()).unwrap_or("");
    if let Some((name, _)) = all.iter().find(|f| f.0.eq_ignore_ascii_case(own) || f.0.eq_ignore_ascii_case(report)) {
        return Err(format!("{name} would be written over what it is made from"));
    }
    if let Some((name, _)) = all.iter().find(|f| !opts.force && folder.join(f.0).exists()) {
        return Err(format!("{name} is there already, and may be signed. Use --force to replace it. Nothing was written"));
    }
    for (name, text) in &all {
        let mut open = std::fs::OpenOptions::new();
        if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(folder.join(name)).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| format!("{name} was not written: {e}"))?;
    }
    println!("Written beside {file}, and not signed: {}.", all.iter().map(|f| f.0).collect::<Vec<_>>().join(", "));
    println!("Read each word against the report. Then {signer} signs the declaration, and its day, name and SHA-256 go into {draft}.");
    if market == "eu" {
        println!("Still to come from you: the technical documentation with its risk assessment, the file on substances, and the information for the user. Add a row for each to {draft}.");
    }
    println!("Then check the file: voltage compliance {draft} --for {market} --model \"{model}\" --maker \"{maker}\"");
    Ok(0)
}
