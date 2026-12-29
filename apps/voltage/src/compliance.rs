//! `voltage compliance FILES.csv --for fcc|eu --model M` (row 141): the compliance file of a product: whether every report,
//! declaration and label is there, is of this model, is the file that was signed, and says the words that the rules ask for.
//!
//! FCC, supplier's declaration of conformity: 47 CFR 2.1077 (compliance statement with the model, the statement of 15.19 and
//! the responsible party with its contact), 15.19 (the statement on the device), 2.1074 (the product is identified), 15.21 and
//! 15.105 (words for the user). EU: directive 2014/30/EU, article 7 and annexes II and IV, and 2011/65/EU, annex VI. The words were
//! compared with the eCFR of 18 December 2026 and with EUR-Lex. The declaration is signed by a person, and this command signs nothing.
//! With `--draft` it writes the declaration and the label first (`declare.rs`).

use std::path::Path;

use quarter_report::{Answer, Cell, Part, Table, Verdict};

use crate::cmd::{day, verdict};

pub const USAGE: &str = "usage: voltage compliance FILES.csv --for fcc|eu --model MODEL --maker NAME [--draft NEW.csv] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the compliance file of a product that is sold with a supplier's declaration (FCC part 15) or in the EU (EMC and RoHS). FILES.csv: Item,File,Text,Model,Date,Signed by,SHA-256. Item is test report, declaration, label, user information, and for the EU technical documentation and substances too. File stands beside FILES.csv; Text is a copy of its words as .txt, .md or .html, needed when File is none of these; Date is written 2026-12-24. --maker is the responsible party in the United States for the FCC, and the manufacturer for the EU, as the declaration names it. The words that the rules ask for are looked for in the text; where the rules allow similar words, a text without them is Not checked. An empty SHA-256 is worked out and shown, to be put into the table when the file is signed. With --draft the first file is a table of facts instead, Field,Value: product, address, place, signer, function, report (the file of the laboratory beside it), report date, report by, and if there is one serial; for the FCC contact and class (A or B); for the EU a row standard for each standard. It writes declaration.html, label.html with the statement or the CE mark, for the FCC user.html, and NEW.csv, the table to check, all beside the facts and none of them signed; exit codes: 0 the file is whole, 2 could not run, 3 something is wrong or not there, 5 something could not be read";

/// What a text has to say, whether the rules give these very words, and the words of which one has to be in it. Where the rules
/// leave the words free, a text without them is for a person to read and no fail.
type Group = (&'static str, bool, &'static [&'static str]);

/// What is needed: the item, whether a person signs it, and what it has to say.
type Item = (&'static str, bool, &'static [Group]);

/// 47 CFR 15.19(a)(3), for all devices but receivers of a licensed service and cable selector switches.
const STATEMENT: &[Group] = &[
    ("says that it complies with part 15", true, &["this device complies with part 15 of the fcc rules"]),
    ("says that it causes no harmful interference", true, &["operation is subject to the following two conditions: (1) this device may not cause harmful interference"]),
    ("says that it accepts any interference", true, &["this device must accept any interference received, including interference that may cause undesired operation"]),
];

const FCC: [Item; 4] = [
    ("test report", true, &[("names part 15 or its method", false, &["part 15", "ansi c63.4"])]),
    ("declaration", true, STATEMENT),
    // The statement on the label has an exception, so it is held at the end.
    ("label", false, &[]),
    // 15.21 and 15.105 ask for these or similar words.
    ("user information", false, &[
        ("warns of changes that are not approved", false, &["not expressly approved by the party responsible for compliance could void the user's authority to operate the equipment"]),
        ("names its class", false, &["limits for a class b digital device", "limits for a class a digital device"]),
        ("has the note of its class on interference", false, &["there is no guarantee that interference will not occur in a particular installation", "required to correct the interference at his own expense"]),
    ]),
];

/// The standards that a report on EMC names: EN 55032, EN 61000, EN IEC 61000.
pub(crate) const EMC: &[&str] = &["en 55", "en 61", "en iec 55", "en iec 61"];

const EU: [Item; 6] = [
    ("test report", true, &[("names a standard for EMC", false, EMC)]),
    ("technical documentation", false, &[("has an analysis and assessment of the risks", false, &["risk assessment", "analysis and assessment of the risk", "analysis and assessment of the risks"])]),
    ("substances", true, &[("names the RoHS directive or its standard", false, &["2011/65/eu", "en iec 63000"])]),
    ("declaration", true, &[
        ("is a declaration of conformity", true, &["eu declaration of conformity"]),
        ("says whose responsibility it is", true, &["this declaration of conformity is issued under the sole responsibility of the manufacturer"]),
        ("names the EMC directive", true, &["2014/30/eu"]),
        ("names the RoHS directive", true, &["2011/65/eu"]),
        ("names a standard for EMC", false, EMC),
    ]),
    ("label", false, &[("has the CE mark", true, &["ce"])]),
    ("user information", false, &[]),
];

/// An address on the Internet or a telephone number of ten digits or more, 2.1077(a)(3).
pub(crate) fn contact(text: &str) -> bool {
    // The eight digits of a day and what stands beside them are no telephone number.
    let text = text.split_whitespace().map(|w| if day(w.trim_matches(|c: char| !c.is_ascii_digit())) { "x" } else { w }).collect::<Vec<_>>().join(" ");
    let mut digits = 0;
    let mut phone = false;
    for c in text.chars() {
        match c {
            '0'..='9' => digits += 1,
            ' ' | '-' | '.' | '(' | ')' | '+' => {}
            _ => digits = 0,
        }
        phone |= digits >= 10;
    }
    phone || ["@", "www.", "http://", "https://"].iter().any(|w| text.contains(w))
}

fn readable(name: &str) -> bool {
    let name = name.to_lowercase();
    [".txt", ".md", ".html", ".htm"].iter().any(|e| name.ends_with(e))
}

/// The words of a text in small letters, one space between them, and of a page without its tags.
fn words(bytes: &[u8], page: bool) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
    let mut out = String::new();
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' if page => tag = true,
            '>' if tag => {
                tag = false;
                out.push(' ');
            }
            c if !tag => out.push(c),
            _ => {}
        }
    }
    if tag {
        return Err("it has a < that does not end".into());
    }
    if page {
        for (a, b) in [("&nbsp;", " "), ("&#39;", "'"), ("&rsquo;", "'"), ("&amp;", "&")] {
            out = out.replace(a, b);
        }
    }
    Ok(format!(" {} ", out.replace('\u{2019}', "'").to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")))
}

/// Whether these words stand there on their own: "ce" is not in "device", and model X1 is not in X10.
fn stands(text: &str, what: &str) -> bool {
    let what = what.to_lowercase();
    text.match_indices(&what).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + what.len()..].chars().next();
        // The number of a standard goes on: EN 55 of EN 55032.
        let goes_on = EMC.contains(&what.as_str());
        !before.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_') && (goes_on || !after.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_'))
    })
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--for", "--model", "--maker", "--draft"])?;
    let ([file], Some(market), Some(model), Some(maker)) = (files.as_slice(), own.get("--for"), own.get("--model"), own.get("--maker")) else { return Err(USAGE.into()) };
    let (model, maker) = (model.trim(), maker.trim());
    if model.is_empty() || maker.is_empty() {
        return Err("--model or --maker is empty".into());
    }
    let need: &[Item] = match market.as_str() {
        "fcc" => &FCC,
        "eu" => &EU,
        m => return Err(format!("--for is fcc or eu, not \"{m}\"")),
    };
    if let Some(draft) = own.get("--draft") {
        return crate::declare::run(file, market, model, maker, draft, &opts);
    }
    let known = ["item", "file", "text", "model", "date", "signed by", "sha-256"];
    let t = crate::table::read(file, &known, &known)?;
    if let Some(r) = t.rows.iter().find(|r| !need.iter().any(|n| n.0.eq_ignore_ascii_case(t.get(r, "item")))) {
        return Err(format!("{file}: the Item \"{}\" is not one of {}", t.get(r, "item"), need.iter().map(|n| n.0).collect::<Vec<_>>().join(", ")));
    }
    let folder = Path::new(file).parent().unwrap_or(Path::new("")).to_path_buf();
    // Only what lies beside the table or below it.
    let open = |name: &str| -> Result<Vec<u8>, String> {
        if Path::new(name).components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(format!("{name} is not a file beside {file}"));
        }
        quarter_report::read_file(folder.join(name), crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{name} was not opened: {e}"))
    };
    let mut verdicts: Vec<Verdict> = vec![];
    let mut sources = vec![crate::cmd::source(file, &t.bytes)];
    let mut rows = vec![];
    let mut more = String::new();
    // The last report, and the first declaration, by their days.
    let (mut report, mut declared): (Option<String>, Option<String>) = (None, None);
    // The statement of 15.19: whether a label was read, whether one has it, and whether the user information does.
    let (mut label_read, mut on_label, mut in_manual) = (false, false, false);
    for (item, signed, groups) in need {
        let mine: Vec<&Vec<String>> = t.rows.iter().filter(|r| item.eq_ignore_ascii_case(t.get(r, "item"))).collect();
        if mine.is_empty() {
            verdicts.push(verdict(item, "is in the file", "", Answer::Crossed));
        }
        for r in mine {
            let get = |c: &str| t.get(r, c);
            let name = get("file");
            rows.push(known.iter().map(|c| Cell::from(get(c))).collect());
            let bytes = match open(name) {
                Ok(b) => b,
                Err(e) => {
                    verdicts.push(verdict(item, "is there", e, Answer::Crossed));
                    continue;
                }
            };
            let sum = quarter_report::sha256(&bytes);
            let given = get("sha-256").to_lowercase();
            // The sum of nothing is a sum too, and a file that was never written holds no report.
            let hollow = bytes.iter().all(u8::is_ascii_whitespace);
            verdicts.push(verdict(item, format!("{name} is the file of the table"), "", if hollow {
                Answer::NotChecked(format!("There is nothing in this file: it has {} bytes.", bytes.len()))
            } else if given.is_empty() {
                more += &format!("SHA-256 of {name}: {sum}\n");
                Answer::NotChecked("The table has no SHA-256, so nobody sees when the file changes.".into())
            } else if given == sum {
                Answer::Held
            } else {
                Answer::Crossed
            }));
            sources.push(quarter_report::Source { name: name.into(), sha256: sum });
            verdicts.push(verdict(item, "is of this model", get("model"), if get("model").is_empty() { Answer::NotChecked("Model is empty.".into()) } else if get("model").eq_ignore_ascii_case(model) { Answer::Held } else { Answer::Crossed }));
            let date = get("date");
            if day(date) {
                let to = if *item == "declaration" { Some(&mut declared) } else if *signed { Some(&mut report) } else { None };
                if let Some(to) = to {
                    let later = to.as_deref().map_or(true, |d| if *item == "declaration" { date < d } else { date > d });
                    if later {
                        *to = Some(date.to_string());
                    }
                }
            }
            if *signed {
                let late = day(date) && *date > *quarter_report::today();
                verdicts.push(verdict(item, "has its day and who signed it", format!("{date} {}", get("signed by")).trim(), if late { Answer::Crossed } else if !day(date) { Answer::NotChecked("Date is no day written 2026-12-24.".into()) } else if get("signed by").is_empty() { Answer::NotChecked("Nobody has signed it.".into()) } else { Answer::Held }));
            }
            let source = if get("text").is_empty() { name } else { get("text") };
            let said = if !readable(source) {
                Err(format!("The words of {name} were not read. Put a copy of them as .txt beside it and name it under Text."))
            } else {
                open(source).and_then(|b| words(&b, source.to_lowercase().ends_with(".html") || source.to_lowercase().ends_with(".htm"))).map_err(|e| format!("{source}: {e}."))
            };
            let said = match said {
                Ok(s) => s,
                Err(e) => {
                    verdicts.push(verdict(item, "says what the rules ask for", "", Answer::NotChecked(e)));
                    continue;
                }
            };
            verdicts.push(verdict(item, format!("names the model {model}"), "", if stands(&said, model) { Answer::Held } else { Answer::Crossed }));
            for (what, exact, any) in *groups {
                verdicts.push(verdict(item, *what, "", if any.iter().any(|w| stands(&said, w)) {
                    Answer::Held
                } else if *exact {
                    Answer::Crossed
                } else {
                    Answer::NotChecked("The usual words are not in it. The rules allow others, so a person has to read it.".into())
                }));
            }
            if *item == "declaration" {
                verdicts.push(verdict(item, format!("names {maker}"), "", if stands(&said, maker) { Answer::Held } else { Answer::Crossed }));
            }
            let whole = STATEMENT.iter().all(|g| g.2.iter().any(|w| stands(&said, w)));
            match (market.as_str(), *item) {
                ("fcc", "declaration") => verdicts.push(verdict(item, "has a telephone number or an Internet contact", "", if contact(&said) { Answer::Held } else { Answer::NotChecked("None was found, and 2.1077 asks for one of the responsible party.".into()) })),
                ("fcc", "label") => {
                    label_read = true;
                    on_label |= whole;
                }
                ("fcc", _) => in_manual |= whole && *item == "user information",
                (_, "label") => verdicts.push(verdict(item, format!("names {maker}"), "", if stands(&said, maker) { Answer::Held } else { Answer::NotChecked("Article 7(6) of 2014/30/EU allows the packaging or a paper beside the product only where the product has no room for it.".into()) })),
                _ => {}
            }
        }
    }
    if label_read {
        verdicts.push(verdict("label", "has the statement of 15.19", "", if on_label {
            Answer::Held
        } else if in_manual {
            Answer::NotChecked("It is in the user information only. 15.19(a)(5) allows that for a device that is too small for it, with the statement on the packaging or on a removable label too.".into())
        } else {
            Answer::Crossed
        }));
    }
    verdicts.push(match (&report, &declared) {
        (Some(r), Some(d)) => verdict("declaration", "comes after the reports it rests on", format!("{d}, and the last report {r}"), if d >= r { Answer::Held } else { Answer::Crossed }),
        _ => verdict("declaration", "comes after the reports it rests on", "", Answer::NotChecked("A date is missing.".into())),
    });
    let place = if market == "fcc" { "47 CFR part 2 and part 15, supplier's declaration" } else { "2014/30/EU and 2011/65/EU" };
    let mut r = crate::rows_b::report("Compliance file", &opts, format!("{model}: {} files for {place}.", t.rows.len()), "Item", verdicts);
    r.parts = vec![Part::Table(Table { title: "The files".into(), head: ["Item", "File", "Text", "Model", "Date", "Signed by", "SHA-256"].map(String::from).into(), rows })];
    r.sources = sources;
    r.how = vec!["The words are looked for in the text as they stand in the rules, in small letters. The text beside a PDF is taken as its words: nobody compared the two here.".into()];
    r.last_word = "This says that the file is whole and not that the product complies: that is what the reports are for, and the person who signs answers for it. Not in it: whether the postal address of the maker is there, whether the responsible party is in the United States, the date and version of a standard, and a restriction to places that are not residential. Radio parts, lasers, batteries and mains voltage have rules of their own that are not in it.".into();
    crate::cmd::finish(&opts, &r, &more)
}
