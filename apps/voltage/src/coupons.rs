//! `voltage stackup BOARD.kicad_pcb COUPONS.csv` (row 94): the stackup of the board as a table for the fab house, with the test
//! coupons that go on the panel, and whether each coupon stands for something that is really on the board. With a board to write,
//! `--to NEW.kicad_pcb`, or with `--rules` the same command makes the stackup instead: see [`crate::stackup`].

use quarter_board::node::{parse, Node};
use quarter_report::{Answer, Cell, Part, Table, Verdict};

use crate::cmd::verdict;
use crate::gerber::{holes, Hole};
use crate::pcb::Pcb;

pub const USAGE: &str = "usage: voltage stackup BOARD.kicad_pcb COUPONS.csv [--planes \"In1.Cu In2.Cu\"] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the notes for the fab house: every layer with its material, thickness and dielectric constant, and the test coupons. COUPONS.csv: Coupon,Kind,Layer,Width,Ohms,Tolerance,Drill,Pad,Test. Kind is impedance (Layer, Width in mm, Ohms, Tolerance in percent), hole (Drill and Pad in mm) or other. Test says what the house does with it. An impedance coupon needs a width that is on the board on that layer and that gives the impedance by the stackup; a hole coupon needs the smallest plated hole of the board and its pad. --planes names the copper layers that are planes, where the board does not call them power; exit codes: 0 whole, 2 could not run, 3 a coupon does not stand for the board, or the layers do not add up, 5 something is missing";

/// A layer of the stackup, a row for each sheet of a dielectric.
struct Layer {
    name: String,
    kind: String,
    thick: Option<f64>,
    material: String,
    er: Option<f64>,
}

fn stack(root: &Node) -> Option<(Vec<Layer>, String)> {
    let s = root.one("setup")?.one("stackup")?;
    let mut out = vec![];
    for l in s.all("layer") {
        // The sheets of one dielectric stand one after the other, parted by the word addsublayer.
        for (k, sheet) in l.items().split(|i| i.is_word("addsublayer")).enumerate() {
            let one = |name: &str| sheet.iter().find(|n| n.name() == name);
            let number = |name: &str| one(name).and_then(|n| n.at(1).parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.);
            out.push(Layer {
                name: if k == 0 { l.at(1).to_string() } else { format!("{}, sheet {}", l.at(1), k + 1) },
                kind: l.one("type").map_or(String::new(), |t| t.at(1).to_string()),
                thick: number("thickness"),
                material: one("material").map_or(String::new(), |m| m.at(1).to_string()),
                er: number("epsilon_r"),
            });
        }
    }
    Some((out, s.one("copper_finish").map_or(String::new(), |c| c.at(1).to_string())))
}

fn is(l: &Layer, words: &[&str]) -> bool {
    let kind = l.kind.to_lowercase();
    words.iter().any(|w| kind.contains(w))
}

/// Whether the smallest plated hole, and the smallest pad around it, are these.
fn hole(board: &Pcb, plated: &[Hole], drill: f64, pad: f64) -> (String, Answer) {
    let Some(least) = crate::fab::smallest_drill(plated) else { return (String::new(), Answer::NotChecked("The board has no plated hole.".into())) };
    let same = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let pads = board.feet.iter().flat_map(|f| &f.pads).filter(|p| !p.unplated).filter_map(|p| p.drill.map(|d| (d.0 .0.min(d.0 .1), p.size.0.min(p.size.1))));
    let vias = plated[plated.len() - board.rings.len().min(plated.len())..].iter().zip(&board.rings).map(|(h, r)| (h.size.0, r.2));
    let ring = pads.chain(vias).filter(|x| same(x.0, least)).map(|x| x.1).fold(f64::INFINITY, f64::min);
    (format!("the board has {least} mm in a pad of {ring} mm"), if same(least, drill) && same(ring, pad) { Answer::Held } else { Answer::Crossed })
}

/// Whether the words ask for a board with a new stackup, and not for the notes.
fn writes(args: &[String]) -> bool {
    args.iter().any(|a| a == "--rules") || args.windows(2).any(|w| w[0] == "--to" && w[1].ends_with(".kicad_pcb"))
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    if writes(&args) {
        return crate::stackup::run(args.into_iter());
    }
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--planes"])?;
    let [file, coupons] = files.as_slice() else { return Err(format!("{USAGE}\n{}", crate::stackup::USAGE)) };
    let planes: Vec<String> = own.get("--planes").map_or(vec![], |p| p.split_whitespace().map(String::from).collect());
    let board = crate::pcb::load(file.as_ref())?;
    let raw = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
    let root = parse(&raw).map_err(|e| format!("{file}: {e}"))?;
    let (all, finish) = stack(&root).ok_or_else(|| format!("{file}: the board has no stackup. Fill in Board Setup, Physical Stackup in KiCad and save it"))?;
    let (plated, _) = holes(&root, &board).map_err(|e| format!("{file}: {e}"))?;
    let mut verdicts: Vec<Verdict> = vec![];
    // What the house has to know of each layer. Paste and silkscreen are no part of the thickness.
    let solid: Vec<&Layer> = all.iter().filter(|l| !is(l, &["silk", "paste"])).collect();
    let mut missing = vec![];
    for l in &solid {
        if l.thick.is_none() {
            missing.push(format!("{} has no thickness", l.name));
        }
        if !is(l, &["copper", "mask"]) {
            if l.er.is_none() {
                missing.push(format!("{} has no dielectric constant", l.name));
            }
            if l.material.is_empty() {
                missing.push(format!("{} has no material", l.name));
            }
        }
    }
    verdicts.push(verdict("Stackup", "says material, thickness and constant of every layer", format!("{} layers", solid.len()), if missing.is_empty() { Answer::Held } else { Answer::NotChecked(format!("{}.", missing.join("; "))) }));
    let sum: Option<f64> = solid.iter().map(|l| l.thick).sum();
    verdicts.push(match sum {
        Some(s) if board.thickness > 0. => verdict("Stackup", "adds up to the thickness of the board", format!("{s:.3} mm, and the board says {} mm", board.thickness), if (s - board.thickness).abs() <= 0.005 { Answer::Held } else { Answer::Crossed }),
        _ => verdict("Stackup", "adds up to the thickness of the board", "", Answer::NotChecked("A thickness is missing.".into())),
    });
    let copper: Vec<&Layer> = solid.iter().copied().filter(|l| is(l, &["copper"])).collect();
    verdicts.push(verdict("Stackup", "has every copper layer of the board", format!("{} and {}", copper.len(), board.copper), if copper.len() == board.copper { Answer::Held } else { Answer::Crossed }));
    let no_finish = finish.is_empty() || finish.eq_ignore_ascii_case("none");
    verdicts.push(verdict("Stackup", "says the finish", if no_finish { "" } else { finish.as_str() }, if no_finish { Answer::NotChecked("Board Setup has no copper finish.".into()) } else { Answer::Held }));
    let known = ["coupon", "kind", "layer", "width", "ohms", "tolerance", "drill", "pad", "test"];
    let table = crate::table::read(coupons, &known, &["coupon", "kind", "test"])?;
    let mut rows = vec![];
    let mut seen: Vec<String> = vec![];
    let mut kinds = vec![];
    for r in &table.rows {
        let get = |c: &str| table.get(r, c);
        let name = get("coupon");
        if name.is_empty() || seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
            return Err(format!("{coupons}: a row has no Coupon, or {name} has two rows"));
        }
        seen.push(name.into());
        let above = |c: &str| crate::rows_b::needed(coupons, name, c, get(c)).and_then(|v| if v > 0. { Ok(v) } else { Err(format!("{coupons}: {name}: {c} has to be above 0")) });
        let kind = get("kind").to_lowercase();
        verdicts.push(verdict(name, "says what the house tests", get("test"), if get("test").is_empty() { Answer::NotChecked("Test is empty.".into()) } else { Answer::Held }));
        match kind.as_str() {
            "impedance" => {
                let (layer, width, ohms, tolerance) = (get("layer"), above("width")?, above("ohms")?, above("tolerance")?);
                if tolerance >= 50. {
                    return Err(format!("{coupons}: {name}: a Tolerance of {tolerance} % is none"));
                }
                if !copper.iter().any(|l| l.name == layer) {
                    return Err(format!("{coupons}: {name}: the stackup has no copper layer \"{layer}\""));
                }
                let used = board.tracks.iter().filter(|t| t.layer == layer && (t.width - width).abs() < 1e-6).count();
                verdicts.push(verdict(name, format!("its width is on the board on {layer}"), format!("{used} tracks of {width} mm"), if used > 0 { Answer::Held } else { Answer::Crossed }));
                // A wide line has a low impedance: the width has to lie between those of the two ends of the tolerance.
                let of = |z: f64| -> Result<f64, String> {
                    crate::impedance::widths(&raw, z, &planes)?.into_iter().find(|w| w.layer == layer).ok_or_else(|| format!("{layer} is a plane"))?.width.map(|w| w.0)
                };
                let part = tolerance / 100.;
                let (found, answer) = match (of(ohms * (1. + part)), of(ohms), of(ohms * (1. - part))) {
                    (Ok(thin), Ok(mid), Ok(wide)) => (format!("{ohms} ohm needs {mid:.3} mm, and {thin:.3} to {wide:.3} mm is within {tolerance} %"), if (thin..=wide).contains(&width) { Answer::Held } else { Answer::Crossed }),
                    (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => (String::new(), Answer::NotChecked(format!("{e}."))),
                };
                verdicts.push(verdict(name, format!("a line of {width} mm gives its impedance"), found, answer));
            }
            "hole" => {
                let (drill, pad) = (above("drill")?, above("pad")?);
                let (found, answer) = hole(&board, &plated, drill, pad);
                verdicts.push(verdict(name, format!("{drill} mm in a pad of {pad} mm is the smallest hole of the board"), found, answer));
            }
            "other" => {}
            k => return Err(format!("{coupons}: {name}: the Kind \"{k}\" is not impedance, hole or other")),
        }
        rows.push(known.iter().map(|c| Cell::from(get(c))).collect());
        kinds.push(kind);
    }
    if !plated.is_empty() && !kinds.iter().any(|k| k == "hole") {
        verdicts.push(verdict("Coupons", "one for the plated holes", "", Answer::NotChecked("The board has plated holes, and no coupon shows how they are plated.".into())));
    }
    let mm = |v: Option<f64>| v.map_or(Cell::Empty, |v| Cell::from(format!("{v}")));
    let layers = all.iter().map(|l| vec![Cell::from(l.name.as_str()), Cell::from(l.kind.as_str()), mm(l.thick), Cell::from(l.material.as_str()), mm(l.er)]).collect();
    let more = all.iter().map(|l| format!("{}: {}{}{}{}\n", l.name, l.kind, l.thick.map_or(String::new(), |t| format!(", {t} mm")), if l.material.is_empty() { String::new() } else { format!(", {}", l.material) }, l.er.map_or(String::new(), |e| format!(", constant {e}")))).collect::<String>();
    let mut r = crate::rows_b::report("Stackup and test coupons for the fab house", &opts, format!("{}: {} copper layers, {} mm, {} coupons.", board.name, board.copper, board.thickness, table.rows.len()), "What", verdicts);
    r.parts = vec![
        Part::Table(Table { title: "Stackup, from the top".into(), head: ["Layer", "Type", "Thickness (mm)", "Material", "Dielectric constant"].map(String::from).into(), rows: layers }),
        Part::Table(Table { title: "Test coupons on the panel".into(), head: ["Coupon", "Kind", "Layer", "Width (mm)", "Impedance (ohm)", "Tolerance (%)", "Drill (mm)", "Pad (mm)", "Test"].map(String::from).into(), rows }),
        Part::Text("Please use your own stackup where it differs, and tell us the width that gives the impedance in it before you make the boards.".into()),
    ];
    r.how = vec!["The impedance is of a single line, by the formulas of voltage impedance, without the solder mask.".into()];
    r.sources = vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(coupons, &table.bytes)];
    r.last_word = "How a coupon is laid out, and how many a standard asks for, is in the standard that you order to. The formulas are a check of the order and not of the board: the coupon is.".into();
    crate::cmd::finish(&opts, &r, &more)
}
