//! `voltage mask BOARD --dam 0.1 --cover 0.05` (row 84): the openings of the solder mask. Between two openings a dam has to be left
//! that the board maker can print, or solder runs from pad to pad; and an opening may not lay bare the copper of another net.
//!
//! An opening is its pad made larger on every side by the margin of the pad, of its footprint or of the board, in that order.

use quarter_report::{Answer, Report};

use crate::cmd::verdict;
use crate::copper::{on, pad, Piece};
use crate::pcb::{Pad, Pcb};

pub const USAGE: &str = "usage: voltage mask BOARD.kicad_pcb --dam MM --cover MM [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the solder mask openings of a board. --dam is the least width of mask between two openings of different nets, --cover the least distance from an opening to copper of another net, both from the maker of your boards. Fill the zones in KiCad and save before you run it; exit codes: 0 every dam is wide enough, 2 could not run, 3 one is not, 5 something could not be checked";

struct Opening {
    piece: Piece,
    /// The footprint it is of, by its place in the file, and whether that allows bridges.
    foot: usize,
    bridges: bool,
}

/// The openings of a side, and the pads whose opening is not understood.
fn openings(board: &Pcb, back: bool) -> (Vec<Opening>, Vec<String>) {
    let (mut out, mut strange) = (vec![], vec![]);
    for (k, f) in board.feet.iter().enumerate() {
        for p in f.pads.iter().filter(|p| if back { p.mask.1 } else { p.mask.0 }) {
            let margin = p.mask_margin.or(f.mask_margin).unwrap_or(board.mask_margin);
            let what = format!("{} pad {}", f.reference, p.number);
            if p.more || margin < 0. {
                strange.push(what);
                continue;
            }
            // A rectangle keeps its sharp corners when it grows; every other shape grows round.
            let square = p.shape == "rect";
            let shapes = if square { pad(&Pad { size: (p.size.0 + 2. * margin, p.size.1 + 2. * margin), ..p.clone() }) } else { pad(p) };
            for mut shape in shapes {
                shape.radius += if square { 0. } else { margin };
                out.push(Opening { piece: Piece { what: what.clone(), net: p.net.clone(), shape }, foot: k, bridges: f.has("allow_soldermask_bridges") });
            }
        }
    }
    (out, strange)
}

/// Whether solder may run from one to the other without harm.
fn one_net(a: &Piece, b: &Piece) -> bool {
    a.net == b.net && (!a.net.is_empty() || a.what == b.what)
}

fn some(all: &[String]) -> String {
    let more = all.len().saturating_sub(20);
    format!("{}{}", all[..all.len() - more].join("; "), if more > 0 { format!("; and {more} more") } else { String::new() })
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--dam", "--cover"])?;
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let mm = |k: &str| own.get(k).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{k} is needed: a distance in mm above 0, from the maker of your boards"));
    let (dam, cover) = (mm("--dam")?, mm("--cover")?);
    let board = crate::pcb::load(file.as_ref())?;
    let mut verdicts = vec![];
    let mut allowed = 0;
    for (side, layer, back) in [("Top", "F.Cu", false), ("Bottom", "B.Cu", true)] {
        let (open, strange) = openings(&board, back);
        if open.is_empty() && strange.is_empty() {
            continue;
        }
        let mut thin = vec![];
        for (i, a) in open.iter().enumerate() {
            for b in open.iter().skip(i + 1).filter(|b| !one_net(&a.piece, &b.piece)) {
                let Some((d, ..)) = a.piece.shape.apart(&b.piece.shape, dam).filter(|d| d.0 < dam - 1e-6) else { continue };
                if a.foot == b.foot && a.bridges {
                    allowed += 1;
                } else if d < 1e-6 {
                    thin.push(format!("{} and {} are one opening", a.piece.what, b.piece.what));
                } else {
                    thin.push(format!("{} and {} {d:.3} mm", a.piece.what, b.piece.what));
                }
            }
        }
        let copper = on(&board, layer);
        let (mut bare, mut unsure) = (vec![], vec![]);
        for a in &open {
            for c in copper.iter().filter(|c| !one_net(&a.piece, c)) {
                if let Some((d, ..)) = a.piece.shape.apart(&c.shape, cover).filter(|d| d.0 < cover - 1e-6) {
                    if c.shape.guess {
                        unsure.push(format!("the copper of {} is not understood, or is a via that does not go through", c.what));
                        continue;
                    }
                    bare.push(if d < 1e-6 { format!("the opening of {} lays {} bare", a.piece.what, c.what) } else { format!("the opening of {} is {d:.3} mm from {}", a.piece.what, c.what) });
                }
            }
        }
        unsure.dedup();
        // What is there in the file and is not in these numbers.
        let mut doubts: Vec<String> = vec![];
        if !strange.is_empty() {
            doubts.push(format!("the openings of {} are not understood", some(&strange)));
        }
        if board.mask_art > 0 {
            doubts.push(format!("{} drawings on a solder mask layer open it too", board.mask_art));
        }
        if board.no_width > 0 {
            doubts.push(format!("{} tracks or vias have no width in the file", board.no_width));
        }
        if board.open_vias && !board.rings.is_empty() {
            doubts.push("vias are open in the solder mask".into());
        }
        let judge = |bad: &[String], more: Option<String>| {
            let all: Vec<String> = doubts.iter().cloned().chain(more).collect();
            if !bad.is_empty() { Answer::Crossed } else if all.is_empty() { Answer::Held } else { Answer::NotChecked(format!("Not measured: {}.", all.join("; "))) }
        };
        let said = |bad: &[String]| if bad.is_empty() { format!("{} openings", open.len()) } else { some(bad) };
        verdicts.push(verdict(side, format!("a dam of at least {dam} mm between openings of different nets"), said(&thin), judge(&thin, None)));
        let art = (board.copper_art > 0).then(|| format!("{} drawings or texts on copper layers have no net", board.copper_art));
        let empty = (!board.unfilled.is_empty()).then(|| "a zone has no filled copper in the file".to_string());
        let more: Vec<String> = art.into_iter().chain(empty).chain((!unsure.is_empty()).then(|| some(&unsure))).collect();
        verdicts.push(verdict(side, format!("at least {cover} mm from an opening to copper of another net"), said(&bare), judge(&bare, (!more.is_empty()).then(|| more.join("; ")))));
    }
    if verdicts.is_empty() {
        verdicts.push(verdict("Board", "solder mask openings", "", Answer::NotChecked("No pad of the board is open in the solder mask.".into())));
    }
    let more = if allowed > 0 { format!("{allowed} narrow dams are inside footprints that allow bridges in the solder mask, and are not counted.\n") } else { String::new() };
    let r = Report {
        title: "Solder mask openings".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: margin of the board {} mm.", board.name, board.mask_margin),
        places: vec!["Side".into()],
        limits: verdicts.len(),
        verdicts,
        how: vec!["An opening is the pad with its margin on every side. A dam is measured from edge to edge. Openings of one net may meet.".into()],
        sources: vec![crate::cmd::source(&board.name, &board.bytes)],
        last_word: "How far the maker's mask is out of line, and what the maker changes in the openings by itself, are not in these numbers. Vias count as covered unless the board or the via says that they are open.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
