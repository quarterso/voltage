//! `voltage drawings BOARD.kicad_pcb NOTES.csv --out DRAWINGS.html` (row 93): the fabrication drawing (outline with its size, a
//! mark on every hole, the table of holes, the notes) and the assembly drawings of both sides with the list of parts.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

use quarter_report::Answer;

use crate::board_check::order;
use crate::cmd::verdict;
use crate::gerber::{holes, Hole};
use crate::pcb::Pcb;
use crate::print11::{outline, xml};

pub const USAGE: &str = "usage: voltage drawings BOARD.kicad_pcb NOTES.csv --out DRAWINGS.html --title NAME --revision R --by NAME [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the fabrication and assembly drawings of a board as one page to print, with its notes, and a check that nothing is missing. NOTES.csv: Item,Note. These items are needed: material, thickness, copper, finish, solder mask, silkscreen, workmanship, solder, assembly workmanship; more rows are free. Thickness is a number in mm and is held against the board. --to writes the checks; exit codes: 0 written and whole, 2 could not run, 3 written, and the notes contradict the board or two parts have one reference, 5 written, and something is missing";

/// The item, whether it stands on the fabrication drawing, and what it is for.
const NEEDED: [(&str, bool); 9] = [("material", true), ("thickness", true), ("copper", true), ("finish", true), ("solder mask", true), ("silkscreen", true), ("workmanship", true), ("solder", false), ("assembly workmanship", false)];

/// A hole size with its mark: smaller and larger side in thousandths of a mm, and whether it is plated.
type Sizes = BTreeMap<(i64, i64, bool), (String, usize)>;

fn key(h: &Hole, plated: bool) -> (i64, i64, bool) {
    let um = |v: f64| (v * 1e3).round() as i64;
    (um(h.size.0.min(h.size.1)), um(h.size.0.max(h.size.1)), plated)
}

/// A, B to Z, then A1, B1.
fn mark(k: usize) -> String {
    let c = char::from(b'A' + (k % 26) as u8);
    if k < 26 { c.to_string() } else { format!("{c}{}", k / 26) }
}

fn fabrication(board: &Pcb, all: &[(Hole, bool)], sizes: &Sizes) -> Option<String> {
    let (low, high) = board.bounds()?;
    let (w, h) = (high.0 - low.0, high.1 - low.1);
    let edge = 14.;
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{:.3} {:.3} {:.3} {:.3}\">\n", low.0 - edge, low.1 - edge, w + 2. * edge, h + 2. * edge);
    board.edges.iter().for_each(|e| o += &outline(e));
    for (hole, plated) in all {
        let name = sizes.get(&key(hole, *plated)).map_or("", |s| s.0.as_str());
        let _ = writeln!(o, "<path d=\"M {x0:.3} {y:.3} H {x1:.3} M {x:.3} {y0:.3} V {y1:.3}\" stroke=\"#000\" stroke-width=\"0.08\"/><text x=\"{tx:.3}\" y=\"{ty:.3}\" font-size=\"0.9\">{name}</text>", x = hole.at.0, y = hole.at.1, x0 = hole.at.0 - 0.5, x1 = hole.at.0 + 0.5, y0 = hole.at.1 - 0.5, y1 = hole.at.1 + 0.5, tx = hole.at.0 + 0.2, ty = hole.at.1 - 0.2);
    }
    // The size of the board, under it and to its right.
    let (y, x) = (high.1 + 6., high.0 + 6.);
    let _ = writeln!(o, "<path d=\"M {a:.3} {y:.3} H {b:.3} M {a:.3} {:.3} V {:.3} M {b:.3} {:.3} V {:.3}\" stroke=\"#000\" stroke-width=\"0.1\"/><text x=\"{:.3}\" y=\"{:.3}\" font-size=\"2.5\" text-anchor=\"middle\">{w:.2}</text>", y - 5., y + 1., y - 5., y + 1., (low.0 + high.0) / 2., y - 0.8, a = low.0, b = high.0);
    let (tx, ty) = (x + 3., (low.1 + high.1) / 2.);
    let _ = writeln!(o, "<path d=\"M {x:.3} {a:.3} V {b:.3} M {:.3} {a:.3} H {:.3} M {:.3} {b:.3} H {:.3}\" stroke=\"#000\" stroke-width=\"0.1\"/><text x=\"{tx:.3}\" y=\"{ty:.3}\" font-size=\"2.5\" text-anchor=\"middle\" transform=\"rotate(-90 {tx:.3} {ty:.3})\">{h:.2}</text>", x - 5., x + 1., x - 5., x + 1., a = low.1, b = high.1);
    Some(o + "</svg>\n")
}

fn table(head: &[&str], rows: &[Vec<String>]) -> String {
    let line = |cells: &[String], t: &str| format!("<tr>{}</tr>\n", cells.iter().map(|c| format!("<{t}>{}</{t}>", xml(c))).collect::<String>());
    let first: Vec<String> = head.iter().map(|h| (*h).to_string()).collect();
    format!("<table>\n{}{}</table>\n", line(&first, "th"), rows.iter().map(|r| line(r, "td")).collect::<String>())
}

const CSS: &str = "body{font:13px/1.45 system-ui,sans-serif;color:#000;background:#fff;margin:24px auto;max-width:1000px;padding:0 20px}svg{display:block;width:100%;height:auto;max-height:240mm;margin:12px 0}svg text{font-family:sans-serif}table{border-collapse:collapse;margin:12px 0}th,td{border:1px solid #999;padding:3px 9px;text-align:left}section{break-after:page}li.no{font-weight:600}@page{margin:12mm}";

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--out", "--title", "--revision", "--by"])?;
    let [file, notes_file] = files.as_slice() else { return Err(USAGE.into()) };
    let given = |k: &str| own.get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).ok_or_else(|| format!("{k} is needed"));
    let (out, title, revision, by) = (given("--out")?, given("--title")?, given("--revision")?, given("--by")?);
    if !out.to_lowercase().ends_with(".html") {
        return Err(format!("{out} does not end with .html"));
    }
    let board = crate::pcb::load(file.as_ref())?;
    let raw = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
    let root = quarter_board::node::parse(&raw).map_err(|e| format!("{file}: {e}"))?;
    let notes = crate::table::read(notes_file, &["item", "note"], &["item", "note"])?;
    let mut said: Vec<(String, String)> = vec![];
    for r in &notes.rows {
        let (item, note) = (notes.get(r, "item").to_lowercase(), notes.get(r, "note").to_string());
        if item.is_empty() || said.iter().any(|s| s.0 == item) {
            return Err(format!("{notes_file}: a row has no Item, or {item} has two rows"));
        }
        said.push((item, note));
    }
    let note = |item: &str| said.iter().find(|s| s.0 == item).map_or("", |s| s.1.as_str());
    let mut verdicts = vec![];
    for (item, _) in NEEDED {
        let n = note(item);
        let open = n.is_empty() || ["tbd", "tba", "tbc", "todo", ""].contains(&n.to_lowercase().trim_matches(|c: char| c.is_whitespace() || matches!(c, '?' | '-' | '.')));
        verdicts.push(verdict("Notes", format!("say the {item}"), n, if open { Answer::NotChecked("The board house or the assembly house would have to ask.".into()) } else { Answer::Held }));
    }
    let thick = note("thickness").trim_end_matches("mm").trim();
    verdicts.push(match thick.parse::<f64>().ok() {
        _ if board.thickness <= 0. => verdict("Notes", "thickness as in the board file", "", Answer::NotChecked("The board file has no thickness.".into())),
        None => verdict("Notes", "thickness as in the board file", note("thickness"), Answer::NotChecked("The note is not a number in mm.".into())),
        Some(t) => verdict("Notes", "thickness as in the board file", format!("{t} mm in the notes, {} mm in the board", board.thickness), if (t - board.thickness).abs() < 1e-6 { Answer::Held } else { Answer::Crossed }),
    });
    let size = board.size();
    verdicts.push(match size {
        Some(s) => verdict("Fabrication", "has the outline and its size", format!("{:.2} by {:.2} mm", s.0, s.1), Answer::Held),
        None => verdict("Fabrication", "has the outline and its size", "", Answer::NotChecked("The outline is missing or has shapes that are not understood.".into())),
    });
    let (plated, bare) = holes(&root, &board).map_err(|e| format!("{file}: {e}"))?;
    let all: Vec<(Hole, bool)> = plated.into_iter().map(|h| (h, true)).chain(bare.into_iter().map(|h| (h, false))).collect();
    let mut sizes: Sizes = BTreeMap::new();
    all.iter().for_each(|(h, p)| sizes.entry(key(h, *p)).or_default().1 += 1);
    sizes.values_mut().enumerate().for_each(|(k, s)| s.0 = mark(k));
    let mm = |v: i64| format!("{:.3}", v as f64 / 1e3);
    let hole_rows: Vec<Vec<String>> = sizes.iter().map(|((a, b, p), (name, n))| vec![name.clone(), n.to_string(), if a == b { mm(*a) } else { format!("{} by {} slot", mm(*b), mm(*a)) }, if *p { "yes" } else { "no" }.into()]).collect();
    // A via that does not go through needs its layers on the drawing, which has none.
    let blind = board.rings.iter().filter(|v| !v.3).count();
    verdicts.push(verdict("Fabrication", "has every hole", format!("{} holes of {} kinds", all.len(), sizes.len()), if blind > 0 { Answer::NotChecked(format!("{blind} vias do not go through the board, and the drawing does not say from where to where.")) } else { Answer::Held }));
    let twice = board.twice();
    verdicts.push(verdict("Assembly", "every reference once", twice.join(", "), if twice.is_empty() { Answer::Held } else { Answer::Crossed }));
    let unnamed = board.feet.iter().filter(|f| !f.pads.is_empty() && (f.reference.is_empty() || f.reference.contains('*') || f.reference.ends_with('?'))).count();
    verdicts.push(verdict("Assembly", "every footprint with pads has a reference", if unnamed > 0 { format!("{unnamed} have none") } else { String::new() }, if unnamed > 0 { Answer::NotChecked("Annotate the schematic and update the board.".into()) } else { Answer::Held }));
    let mut feet: Vec<_> = board.feet.iter().filter(|f| !f.reference.is_empty() && !f.reference.contains('*')).collect();
    feet.sort_by_key(|f| order(&f.reference));
    let parts: Vec<Vec<String>> = feet.iter().map(|f| vec![f.reference.clone(), f.value.clone(), f.package.clone(), if f.back { "bottom" } else { "top" }.into(), if f.has("dnp") { "DO NOT FIT" } else { "yes" }.into()]).collect();
    let mut sheets = String::new();
    let date = quarter_report::today();
    let block = |sheet: &str| format!("<h1>{} {}</h1>\n<p>Revision {}. {sheet}. Drawn by {}, {date}. {}</p>\n", xml(&opts.company), xml(&title), xml(&revision), xml(&by), xml(&board.name));
    let list = |fabrication: bool| {
        let own = said.iter().filter(|s| NEEDED.iter().find(|n| n.0 == s.0).map_or(true, |n| n.1 == fabrication));
        let there = own.map(|s| format!("<li><b>{}</b>: {}</li>\n", xml(&s.0), if s.1.is_empty() { "NOT GIVEN".into() } else { xml(&s.1) })).collect::<String>();
        let missing = NEEDED.iter().filter(|n| n.1 == fabrication && !said.iter().any(|s| s.0 == n.0)).map(|n| format!("<li class=\"no\">{}: NOT GIVEN</li>\n", n.0)).collect::<String>();
        format!("<h2>Notes</h2>\n<ol>\n{there}{missing}</ol>\n")
    };
    let drawing = fabrication(&board, &all, &sizes).unwrap_or_else(|| "<p>The board has no outline.</p>\n".into());
    let _ = write!(sheets, "<section>{}<p>Seen from the top, all sizes in mm, {} copper layers. Holes are finished sizes.</p>{drawing}<h2>Holes</h2>\n{}{}</section>\n", block("Fabrication drawing"), board.copper, table(&["Mark", "Count", "Size (mm)", "Plated"], &hole_rows), list(true));
    for (bottom, word) in [(false, "top"), (true, "bottom")] {
        let (svg, odd) = crate::print11::page(&board, bottom).map_err(|e| format!("{file}: {e}"))?;
        // Only the picture: what stands before it belongs to a file of its own.
        let svg = svg.find("<svg").map_or(svg.as_str(), |i| &svg[i..]);
        let odd: Vec<String> = odd.into_iter().filter(|o| !o.contains("outline")).collect();
        verdicts.push(verdict("Assembly", format!("has the {word} side"), "", if odd.is_empty() { Answer::Held } else { Answer::NotChecked(format!("{}.", odd.join("; "))) }));
        let _ = write!(sheets, "<section>{}{svg}</section>\n", block(&format!("Assembly drawing, {word} side{}", if bottom { ", seen from below" } else { "" })));
    }
    let _ = write!(sheets, "<section>{}{}{}</section>\n", block("Parts and assembly notes"), table(&["Reference", "Value", "Package", "Side", "Fit"], &parts), list(false));
    let page = format!("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title><style>{CSS}</style></head><body>\n{sheets}</body></html>\n", xml(&title));
    let mut open = std::fs::OpenOptions::new();
    if opts.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&out).and_then(|mut f| f.write_all(page.as_bytes())).map_err(|e| format!("{out} was not written: {e}. A file that is there is replaced with --force only"))?;
    let mut r = crate::rows_b::report("Fabrication and assembly drawings", &opts, format!("{title}, revision {revision}: {} parts, {} holes. Written to {out}.", parts.len(), all.len()), "Drawing", verdicts);
    r.sources = vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(notes_file, &notes.bytes)];
    r.last_word = "The checks say that the drawings are whole, and not that the notes are right for the product. Tolerances of the outline and of the holes are those that the notes name.".into();
    crate::cmd::finish(&opts, &r, "")
}
