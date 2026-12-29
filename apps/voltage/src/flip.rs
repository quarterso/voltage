//! A footprint on the other side of the board, for `voltage arrange` (row 77). As KiCad does it with F: every place in the footprint is mirrored
//! up and down (y becomes -y), a layer of the front becomes the one of the back, and a text is mirrored too.
//!
//! In the file the angle of a pad or a text is the one on the board, so it holds the angle of the footprint. What this file does not know
//! is refused and not left as it was: a part that is mirrored in half would be a wrong board.

use quarter_board::node::Node;

use crate::arrange::{short, turned};
use crate::block::Cuts;
use crate::pcb::{dist, Edge, Foot, P};

/// What a footprint can hold that has no place and no side.
const SAME: &[&str] = &[
    "at", "uuid", "tstamp", "tedit", "descr", "tags", "path", "sheetname", "sheetfile", "attr", "solder_mask_margin", "solder_paste_margin", "solder_paste_ratio", "solder_paste_margin_ratio",
    "clearance", "zone_connect", "thermal_width", "thermal_gap", "net_tie_pad_groups", "embedded_fonts", "locked", "placed", "model", "units", "duplicate_pad_numbers_are_jumpers", "jumper_pad_groups", "component_classes",
];

/// The same for a pad.
const PAD: &[&str] = &[
    "size", "roundrect_rratio", "chamfer_ratio", "options", "net", "pinfunction", "pintype", "uuid", "tstamp", "die_length", "die_delay", "solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "clearance",
    "zone_connect", "thermal_width", "thermal_gap", "thermal_bridge_width", "property", "remove_unused_layers", "remove_unused_layer", "keep_end_layers", "teardrops", "locked",
];

/// The second number of a place, the other way round.
fn minus(n: &Node, cuts: &mut Cuts) -> Result<(), String> {
    let y = n.items().get(2).ok_or("a place in it has no y")?;
    let v = y.text().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("a place in it is not a number: {}", y.text()))?;
    cuts.push((y.place(), short(-v)));
    Ok(())
}

/// All points of a drawing.
fn points(n: &Node, cuts: &mut Cuts) -> Result<(), String> {
    for i in n.items() {
        if matches!(i.name(), "start" | "mid" | "end" | "center" | "xy") {
            minus(i, cuts)?;
        } else {
            points(i, cuts)?;
        }
    }
    Ok(())
}

/// The layers of a thing go to the other side. True when one did.
fn sides(n: &Node, name: &str, cuts: &mut Cuts) -> Result<bool, String> {
    let mut any = false;
    for w in n.all(name).flat_map(|l| l.items().iter().skip(1)) {
        let (from, rest) = w.text().split_once('.').unwrap_or(("", ""));
        let to = match from {
            "F" => "B",
            "B" => "F",
            x if x.starts_with("In") && name != "zone_layer_connections" => return Err(format!("something on the inner layer {}", w.text())),
            _ => continue,
        };
        cuts.push((w.place(), format!("\"{to}.{rest}\"")));
        any = true;
    }
    Ok(any)
}

fn angle(at: &Node) -> Result<f64, String> {
    match at.at(3) {
        "" | "unlocked" => Ok(0.),
        a => a.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("an angle that is not a number: {a}")),
    }
}

/// A text is written the other way round, or no more.
fn mirrored(n: &Node, cuts: &mut Cuts) {
    // Just before the closing bracket of a list.
    let inside = |l: &Node| {
        let end = l.place().end - 1;
        end..end
    };
    let Some(effects) = n.one("effects") else {
        cuts.push((inside(n), " (effects (justify mirror))".into()));
        return;
    };
    match effects.one("justify") {
        None => cuts.push((inside(effects), " (justify mirror)".into())),
        Some(j) => match j.items().iter().find(|w| w.is_word("mirror")) {
            None => cuts.push((inside(j), " mirror".into())),
            Some(_) if j.items().len() == 2 => cuts.push((j.place(), String::new())),
            Some(w) => cuts.push((w.place(), String::new())),
        },
    }
}

fn text(n: &Node, turn: (f64, f64), cuts: &mut Cuts) -> Result<(), String> {
    // Up to KiCad 7 a property has no place on the board.
    let Some(at) = n.one("at") else { return Ok(()) };
    if n.one("render_cache").is_some() {
        return Err("a text that is kept as a drawing".into());
    }
    minus(at, cuts)?;
    let old = angle(at)?;
    // Written the other way round, it reads from the other end: 180 degrees more.
    turned(at, 180. + turn.0 + turn.1 - 2. * old, cuts)?;
    if sides(n, "layer", cuts)? {
        mirrored(n, cuts);
    }
    Ok(())
}

fn pad(p: &Node, turn: (f64, f64), cuts: &mut Cuts) -> Result<(), String> {
    if !matches!(p.at(3), "circle" | "rect" | "oval" | "roundrect" | "custom") {
        return Err(format!("a pad of the shape {}", p.at(3)));
    }
    for n in p.items().iter().skip(4).filter(|n| !n.items().is_empty()) {
        match n.name() {
            "at" => {
                minus(n, cuts)?;
                turned(n, turn.0 + turn.1 - 2. * angle(n)?, cuts)?;
            }
            "drill" => {
                if let Some(o) = n.one("offset") {
                    minus(o, cuts)?;
                }
            }
            "layers" => {
                sides(p, "layers", cuts)?;
            }
            "zone_layer_connections" => {
                sides(p, "zone_layer_connections", cuts)?;
            }
            "chamfer" => {
                for c in n.items().iter().skip(1) {
                    let to = match c.text().split_once('_') {
                        Some(("top", side)) => format!("bottom_{side}"),
                        Some(("bottom", side)) => format!("top_{side}"),
                        _ => return Err(format!("a pad with the corner {}", c.text())),
                    };
                    cuts.push((c.place(), to));
                }
            }
            "primitives" => {
                for g in n.items().iter().skip(1) {
                    if !matches!(g.name(), "gr_line" | "gr_rect" | "gr_circle" | "gr_arc" | "gr_poly" | "gr_curve") || g.name() == "gr_arc" && g.one("mid").is_none() {
                        return Err(format!("a pad with the shape {}", g.name()));
                    }
                    points(g, cuts)?;
                }
            }
            // The arms of a thermal relief at 0, 45 or 90 degrees are the same in the mirror.
            "thermal_bridge_angle" if matches!(n.at(1), "0" | "45" | "90") => {}
            x if PAD.contains(&x) => {}
            x => return Err(format!("a pad with {x}")),
        }
    }
    Ok(())
}

/// Changes the side of all that a footprint has. `turn` is its angle before and after; its own place and angle are for the caller.
pub(crate) fn flip(f: &Node, turn: (f64, f64), cuts: &mut Cuts) -> Result<(), String> {
    sides(f, "layer", cuts)?;
    for n in f.items().iter().skip(2).filter(|n| !n.items().is_empty()) {
        match n.name() {
            "layer" => {}
            "fp_text" | "property" => text(n, turn, cuts)?,
            "fp_line" | "fp_rect" | "fp_circle" | "fp_arc" | "fp_poly" | "fp_curve" => {
                if n.one("angle").is_some() || n.name() == "fp_arc" && n.one("mid").is_none() {
                    return Err("an arc in the form of KiCad 5".into());
                }
                points(n, cuts)?;
                sides(n, "layer", cuts)?;
                sides(n, "layers", cuts)?;
            }
            "pad" => pad(n, turn, cuts)?,
            x if SAME.contains(&x) => {}
            x => return Err(x.to_string()),
        }
    }
    Ok(())
}

fn corners(e: &Edge) -> (Vec<P>, f64) {
    match *e {
        Edge::Line(a, b) => (vec![a, b], 0.),
        Edge::Arc(a, m, b) => (vec![a, m, b], 0.),
        Edge::Circle(c, r) => (vec![c], r),
    }
}

/// Whether the footprint that was read back is the old one at this place and angle, mirrored when it changed its side.
pub(crate) fn follows(new: &Foot, old: &Foot, at: P, turn: f64, flips: bool) -> bool {
    let near = |a: P, b: P| dist(a, b) < 1e-4;
    let around = |a: f64, b: f64| {
        let d = (a - b).rem_euclid(360.);
        d.min(360. - d) < 1e-5
    };
    let to = |p: P| -> P {
        let own = crate::pcb::turned((p.0 - old.at.0, p.1 - old.at.1), -old.turn);
        let there = crate::pcb::turned(if flips { (own.0, -own.1) } else { own }, turn);
        (at.0 + there.0, at.1 + there.1)
    };
    let swap = |s: (bool, bool)| if flips { (s.1, s.0) } else { s };
    let pads = new.pads.len() == old.pads.len() && new.pads.iter().zip(&old.pads).all(|(n, o)| {
        let angle = if flips { turn + old.turn - o.turn } else { turn - old.turn + o.turn };
        let hole = match (n.drill, o.drill) {
            (Some(a), Some(b)) => a.0 == b.0 && near(a.1, to(b.1)),
            (None, None) => true,
            _ => false,
        };
        let polys = n.polys.len() == o.polys.len() && n.polys.iter().zip(&o.polys).all(|(a, b)| a.1 == b.1 && a.0.len() == b.0.len() && a.0.iter().zip(&b.0).all(|(x, y)| near(*x, to(*y))));
        n.number == o.number && n.net == o.net && n.size == o.size && near(n.mid, to(o.mid)) && around(n.turn, angle) && (n.front, n.back) == swap((o.front, o.back)) && n.mask == swap(o.mask) && hole && polys
    });
    let same = |a: &[Edge], b: &[Edge]| {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| {
            let (x, y) = (corners(x), corners(y));
            (x.1 - y.1).abs() < 1e-4 && x.0.len() == y.0.len() && x.0.iter().zip(&y.0).all(|(p, q)| near(*p, to(*q)))
        })
    };
    let (front, back) = if flips { (&old.court.1, &old.court.0) } else { (&old.court.0, &old.court.1) };
    new.reference == old.reference && new.back == (old.back != flips) && near(new.at, at) && around(new.turn, turn) && pads && same(&new.court.0, front) && same(&new.court.1, back)
}
