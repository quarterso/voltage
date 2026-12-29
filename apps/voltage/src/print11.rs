//! `voltage print BOARD.kicad_pcb --to BOARD.svg` (row 96): the board at its true size, to print on paper and lay the parts
//! on their footprints. Pads, holes, the outline and the references of one side, with a ruler that shows the scale.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;

use crate::pcb::{arc, turned, Edge, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage print BOARD.kicad_pcb --to BOARD.svg [--side top|bottom] [--force]\n         the pads, holes, outline and references of one side of a board at 1:1, to print and check the footprints with the parts in hand. The bottom is drawn as seen from below. Print at 100 % and measure the ruler; exit codes: 0 written, 2 could not run, 5 written, and something of the board is not on the page as it is";

/// Room around the board, and under it for the ruler, in mm.
const EDGE: f64 = 10.;
const RULER: f64 = 50.;

pub(crate) fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The box around the outline and every pad.
fn room(board: &Pcb) -> Option<(P, P)> {
    let mut points: Vec<P> = board.bounds().map_or(vec![], |b| vec![b.0, b.1]);
    for p in board.feet.iter().flat_map(|f| &f.pads) {
        let (w, h) = (p.size.0 / 2., p.size.1 / 2.);
        for c in [(-w, -h), (w, -h), (w, h), (-w, h)] {
            let r = turned(c, p.turn);
            points.push((p.mid.0 + r.0, p.mid.1 + r.1));
        }
        for (poly, wide) in &p.polys {
            points.extend(poly.iter().flat_map(|q| [(q.0 - wide / 2., q.1 - wide / 2.), (q.0 + wide / 2., q.1 + wide / 2.)]));
        }
    }
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |b, p| ((b.0 .0.min(p.0), b.0 .1.min(p.1)), (b.1 .0.max(p.0), b.1 .1.max(p.1)))))
}

/// A rectangle, a circle or a rounded one at a place, turned as KiCad turns it: against the clock, so minus in SVG.
fn shape(at: P, size: P, turn: f64, round: f64, fill: &str) -> String {
    format!(
        "<rect x=\"{:.4}\" y=\"{:.4}\" width=\"{:.4}\" height=\"{:.4}\" rx=\"{round:.4}\" fill=\"{fill}\" transform=\"rotate({:.4} {:.4} {:.4})\"/>\n",
        at.0 - size.0 / 2.,
        at.1 - size.1 / 2.,
        size.0,
        size.1,
        -turn,
        at.0,
        at.1
    )
}

fn pad(p: &Pad) -> String {
    let short = p.size.0.min(p.size.1) / 2.;
    let round = match p.shape.as_str() {
        "circle" | "oval" => short,
        "roundrect" => short / 2.,
        "custom" if p.round_anchor => short,
        _ => 0.,
    };
    let mut out = shape(p.mid, p.size, p.turn, round, "#888");
    for (poly, wide) in &p.polys {
        let points = poly.iter().map(|q| format!("{:.4},{:.4}", q.0, q.1)).collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "<polygon points=\"{points}\" fill=\"#888\" stroke=\"#888\" stroke-width=\"{wide:.4}\" stroke-linejoin=\"round\"/>");
    }
    out
}

pub(crate) fn outline(e: &Edge) -> String {
    let style = "fill=\"none\" stroke=\"#000\" stroke-width=\"0.15\"";
    let line = |a: P, b: P| format!("<line x1=\"{:.4}\" y1=\"{:.4}\" x2=\"{:.4}\" y2=\"{:.4}\" {style}/>\n", a.0, a.1, b.0, b.1);
    match *e {
        Edge::Line(a, b) => line(a, b),
        Edge::Circle(c, r) => format!("<circle cx=\"{:.4}\" cy=\"{:.4}\" r=\"{r:.4}\" {style}/>\n", c.0, c.1),
        Edge::Arc(a, m, b) => match arc(a, m, b) {
            Some((_, r, _, sweep)) => format!("<path d=\"M {:.4} {:.4} A {r:.4} {r:.4} 0 {} {} {:.4} {:.4}\" {style}/>\n", a.0, a.1, u8::from(sweep.abs() > std::f64::consts::PI), u8::from(sweep > 0.), b.0, b.1),
            None => line(a, m) + &line(m, b),
        },
    }
}

/// The page, and what of the board is not on it as it is.
pub(crate) fn page(board: &Pcb, bottom: bool) -> Result<(String, Vec<String>), String> {
    let (low, high) = room(board).ok_or("the board has no pad and no outline")?;
    let (w, h) = (high.0 - low.0, high.1 - low.1);
    let (wide, tall) = ((w + 2. * EDGE).max(RULER + 2. * EDGE), h + 2. * EDGE + 15.);
    if !(wide < 2000. && tall < 2000.) {
        return Err("the board and its pads reach over 2 m, which is not printed".into());
    }
    let mut out = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{wide:.4}mm\" height=\"{tall:.4}mm\" viewBox=\"0 0 {wide:.4} {tall:.4}\">\n");
    let (dx, dy) = (EDGE - low.0, EDGE - low.1);
    // Seen from below, left and right change places.
    let flip = |x: f64| if bottom { EDGE + (high.0 - x) } else { x + dx };
    let place = if bottom { format!("translate({:.4} {dy:.4}) scale(-1 1)", EDGE + high.0) } else { format!("translate({dx:.4} {dy:.4})") };
    let _ = writeln!(out, "<g transform=\"{place}\">");
    let mut odd = vec![];
    let mut labels = String::new();
    for f in &board.feet {
        let here: Vec<&Pad> = f.pads.iter().filter(|p| if bottom { p.back } else { p.front }).collect();
        for p in &here {
            if !p.unplated {
                out += &pad(p);
            }
            if p.more {
                odd.push(format!("{} pad {} is a {} shape, and not all of its copper is drawn", f.reference, p.number, p.shape));
            }
        }
        if !here.is_empty() && f.back == bottom {
            let _ = writeln!(labels, "<text x=\"{:.4}\" y=\"{:.4}\" font-size=\"1\" text-anchor=\"middle\" font-family=\"sans-serif\">{}</text>", flip(f.at.0), f.at.1 + dy, xml(&f.reference));
        }
    }
    // The holes go over the pads.
    for p in board.feet.iter().flat_map(|f| &f.pads) {
        if let Some((size, at)) = p.drill {
            out += &shape(at, size, p.turn, size.0.min(size.1) / 2., "#fff");
            if p.unplated {
                out += &shape(at, size, p.turn, size.0.min(size.1) / 2., "none").replace("fill=\"none\"", "fill=\"none\" stroke=\"#000\" stroke-width=\"0.1\"");
            }
        }
    }
    for e in &board.edges {
        out += &outline(e);
    }
    out += "</g>\n";
    out += &labels;
    let y = h + 2. * EDGE + 5.;
    let _ = writeln!(out, "<path d=\"M {EDGE} {y:.4} h {RULER} M {EDGE} {:.4} v 4 M {:.4} {:.4} v 4\" fill=\"none\" stroke=\"#000\" stroke-width=\"0.2\"/>", y - 2., EDGE + RULER, y - 2.);
    let _ = writeln!(out, "<text x=\"{EDGE}\" y=\"{:.4}\" font-size=\"2.5\" font-family=\"sans-serif\">This line is {RULER} mm long. If it is not, print at 100 %. {}, {} side.</text>", y + 6., xml(&board.name), if bottom { "bottom" } else { "top" });
    out += "</svg>\n";
    if board.unknown_edges > 0 {
        odd.push(format!("{} shapes of the outline are not understood and are not drawn", board.unknown_edges));
    }
    if board.edges.is_empty() {
        odd.push("the board has no outline".into());
    }
    Ok((out, odd))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut to, mut bottom, mut force) = (None, None, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--side" => bottom = match crate::cmd::next(&a, &mut args)?.as_str() {
                "top" => false,
                "bottom" => true,
                _ => return Err("--side is top or bottom".into()),
            },
            "--force" => force = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(a),
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(file), Some(to)) = (file, to) else { return Err(USAGE.into()) };
    if !to.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return Err(format!("{} does not end with .svg", to.display()));
    }
    let board = crate::pcb::load(file.as_ref())?;
    let (svg, odd) = page(&board, bottom)?;
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| o.write_all(svg.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", to.display()))?;
    println!("Written: {}. Print it at 100 %, not fitted to the page, and measure the {RULER} mm line first.", to.display());
    odd.iter().for_each(|o| println!("[not checked] {o}."));
    Ok(if odd.is_empty() { 0 } else { 5 })
}
