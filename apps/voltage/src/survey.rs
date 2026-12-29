//! `voltage measure BOARD.kicad_pcb` (row 74): what is on a board, the distance between two pads, and the copper of a net.
//! All lengths in millimetres, from the board file.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::copper::Shape;
use crate::pcb::{dist, net_named, turned, Bore, Foot, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage measure BOARD.kicad_pcb [--between R1.1 U1.3]... [--between H1 H2]... [--net NAME]... [--nets] [--json]\n         what is on a board (parts, pads, vias, tracks, layers, holes by size, outline size), the straight distance between two pads, holes or places x,y from middle to middle and from edge to edge (H1 is the hole of a footprint whose hole has no pad number, and J1.hole2 the second one of more), and the track length and vias of a net (--nets for all of them). All in mm. A length is all the track copper on a net, and the way from pad to pad is given beside it when the tracks make one line; the copper of zones is not in either; exit codes: 0 measured, 2 could not run, 5 something asked for could not be measured";

/// A pad, a hole or a place that a distance goes from or to.
struct Spot {
    at: P,
    shapes: Vec<Shape>,
    hole: Option<Bore>,
}

/// The wall of a hole, seen from above.
fn wall(b: &Bore) -> Shape {
    let (w, h) = (b.size.0 / 2., b.size.1 / 2.);
    let long = if w > h { (w - h, 0.) } else { (0., h - w) };
    let end = |s: f64| {
        let r = turned((long.0 * s, long.1 * s), b.turn);
        (b.at.0 + r.0, b.at.1 + r.1)
    };
    Shape { points: vec![end(-1.), end(1.)], closed: false, radius: w.min(h), guess: b.size.0 <= 0. }
}

/// What a person wrote: "R1.1" for a pad, "H1" for the hole of a footprint, "J1.hole2" for one of more, or "10.5,20" for a place in
/// mm as in the board file.
fn spot(board: &Pcb, written: &str) -> Result<Spot, String> {
    if let Some((x, y)) = written.split_once(',') {
        let number = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let at = number(x).zip(number(y)).ok_or_else(|| format!("{written} is not a place: write x,y in mm, such as 10.5,20"))?;
        return Ok(Spot { at, shapes: vec![Shape { points: vec![at], ..Default::default() }], hole: None });
    }
    let bored = |b: Bore| Spot { at: b.at, shapes: vec![wall(&b)], hole: Some(b) };
    let called = |name: &str| board.feet.iter().filter(|f| f.reference == name).collect::<Vec<&Foot>>();
    match called(written).as_slice() {
        [] => {}
        [foot] => return foot.main_hole().map(bored).ok_or_else(|| no_hole(foot)),
        feet => return Err(format!("{} footprints have the reference {written}", feet.len())),
    }
    let (part, number) = written.rsplit_once('.').ok_or_else(|| format!("{written} is not on the board. Write a pad as R1.1, a hole without a pad number as H1, or a place x,y in mm"))?;
    let feet = called(part);
    let [foot] = feet.as_slice() else { return Err(format!("{} footprints have the reference {part}", feet.len())) };
    let hint = || if foot.main_hole().is_some() { format!(". Write {part} for its hole") } else { String::new() };
    let mut at: Option<&Pad> = None;
    for p in foot.pads.iter().filter(|p| p.number == number) {
        if at.is_some_and(|a| dist(a.mid, p.mid) > 1e-6) {
            return Err(format!("{part} has more than one pad with the number {number}, at different places{}", hint()));
        }
        at = Some(p);
    }
    if let Some(p) = at {
        return Ok(Spot { at: p.mid, shapes: crate::copper::pad(p), hole: None });
    }
    let hole = foot.named_holes().into_iter().find(|h| h.0 == written);
    hole.map(|h| bored(h.1)).ok_or_else(|| format!("{part} has no pad {number}{}", hint()))
}

/// Why the reference alone names no hole.
fn no_hole(foot: &Foot) -> String {
    let holes: Vec<String> = foot.named_holes().iter().map(|(n, b)| format!("{n} at {:.3},{:.3}", b.at.0, b.at.1)).collect();
    let r = &foot.reference;
    if holes.is_empty() {
        format!("{r} has no hole without a pad number. Write one of its pads, such as {r}.1")
    } else {
        format!("{r} has {} holes without a pad number: write {}", holes.len(), holes.join(" or "))
    }
}

/// From the edge of one to the edge of the other, seen from above.
fn gap(a: &Spot, b: &Spot) -> Option<f64> {
    if a.shapes.iter().chain(&b.shapes).any(|s| s.guess) {
        return None;
    }
    a.shapes.iter().flat_map(|x| b.shapes.iter().filter_map(move |y| x.apart(y, f64::INFINITY))).map(|d| d.0).min_by(f64::total_cmp)
}

/// A hole in words: 3.200 mm, or 1.000 by 2.000 mm for a slot.
pub(crate) fn hole_size(b: &Bore) -> String {
    if b.size.0 == b.size.1 { format!("{:.3} mm", b.size.0) } else { format!("{:.3} by {:.3} mm", b.size.0, b.size.1) }
}

/// Holes by their size, plated and not, with the size as it is written.
fn holes(board: &Pcb) -> BTreeMap<(i64, i64), (usize, usize)> {
    let mut out: BTreeMap<(i64, i64), (usize, usize)> = BTreeMap::new();
    let um = |v: f64| (v * 1000.).round() as i64;
    for p in board.feet.iter().flat_map(|f| &f.pads) {
        if let Some((size, _)) = p.drill {
            let n = out.entry((um(size.0), um(size.1))).or_default();
            if p.unplated { n.1 += 1 } else { n.0 += 1 }
        }
    }
    for d in &board.via_holes {
        out.entry((um(*d), um(*d))).or_default().0 += 1;
    }
    out
}

struct Net {
    pads: usize,
    vias: usize,
    /// Length by layer.
    layers: BTreeMap<String, f64>,
}

fn nets(board: &Pcb) -> BTreeMap<String, Net> {
    let mut out: BTreeMap<String, Net> = BTreeMap::new();
    let new = || Net { pads: 0, vias: 0, layers: BTreeMap::new() };
    for p in board.feet.iter().flat_map(|f| &f.pads).filter(|p| !p.net.is_empty()) {
        out.entry(p.net.clone()).or_insert_with(new).pads += 1;
    }
    for t in board.tracks.iter().filter(|t| !t.net.is_empty()) {
        *out.entry(t.net.clone()).or_insert_with(new).layers.entry(t.layer.clone()).or_default() += t.length();
    }
    for (net, _) in board.vias.iter().filter(|v| !v.0.is_empty()) {
        out.entry(net.clone()).or_insert_with(new).vias += 1;
    }
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut between, mut asked, mut all, mut as_json) = (None, vec![], vec![], false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--between" => between.push((crate::cmd::next(&a, &mut args)?, crate::cmd::next(&a, &mut args)?)),
            "--net" => asked.push(crate::cmd::next(&a, &mut args)?),
            "--nets" => all = true,
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(a),
            _ => return Err(USAGE.into()),
        }
    }
    let Some(file) = file else { return Err(USAGE.into()) };
    let board = crate::pcb::load(file.as_ref())?;
    let nets = nets(&board);
    let (mut lines, mut open) = (vec![], vec![]);
    let (top, bottom) = (board.feet.iter().filter(|f| !f.back).count(), board.feet.iter().filter(|f| f.back).count());
    let pads: Vec<_> = board.feet.iter().flat_map(|f| &f.pads).collect();
    let (through, unplated) = (pads.iter().filter(|p| p.through).count(), pads.iter().filter(|p| p.unplated).count());
    let total: f64 = board.tracks.iter().map(|t| t.length()).sum();
    lines.push(format!("{}: {} footprints ({top} top, {bottom} bottom), {} pads ({through} through hole, {unplated} unplated holes), {} vias, {} track pieces of {total:.3} mm, {} copper layers, {} nets.", board.name, board.feet.len(), pads.len(), board.vias.len(), board.tracks.len(), board.copper, nets.len()));
    let size = board.size();
    match size {
        Some(s) => lines.push(format!("Outline: {:.3} mm wide, {:.3} mm high.", s.0, s.1)),
        None => open.push(if board.unknown_edges > 0 { format!("Outline size: {} shapes on Edge.Cuts are not understood.", board.unknown_edges) } else { "Outline size: the board has nothing on Edge.Cuts.".to_string() }),
    }
    let kind = |k: &str| board.feet.iter().filter(|f| f.has(k)).count();
    let (smd, tht) = (kind("smd"), kind("through_hole"));
    lines.push(format!("Mounting: {smd} surface mount, {tht} through hole, {} with neither attribute.", board.feet.len() - smd - tht));
    let drills = holes(&board);
    for ((w, h), (plated, bare)) in &drills {
        let size = if *w == 0 { "size not in the file".to_string() } else if w == h { format!("{:.3} mm", *w as f64 / 1000.) } else { format!("{:.3} by {:.3} mm", *w as f64 / 1000., *h as f64 / 1000.) };
        lines.push(format!("Holes, {size}: {plated} plated, {bare} unplated."));
    }
    let mut distances = vec![];
    for (a, b) in &between {
        match spot(&board, a).and_then(|p| spot(&board, b).map(|q| (p, q))) {
            Ok((from, to)) => {
                let (p, q, clear) = (from.at, to.at, gap(&from, &to));
                for (name, b) in [(a, from.hole), (b, to.hole)].into_iter().filter_map(|(n, h)| h.map(|h| (n, h))) {
                    let line = format!("{name}: a hole of {}, {}, at {:.3},{:.3} of the board file.", hole_size(&b), if b.plated { "plated" } else { "unplated" }, b.at.0, b.at.1);
                    if !lines.contains(&line) {
                        lines.push(line);
                    }
                }
                let of = match (from.hole.is_some(), to.hole.is_some()) { (true, true) => "centers of the holes", (false, false) => "middles of the pads", _ => "centers" };
                let (dx, dy, d) = ((q.0 - p.0).abs(), (q.1 - p.1).abs(), dist(p, q));
                lines.push(format!("{a} to {b}: {d:.3} mm between the {of} ({dx:.3} mm across, {dy:.3} mm up or down)."));
                match clear {
                    Some(c) => lines.push(format!("{a} to {b}: {c:.3} mm from edge to edge, seen from above.")),
                    None => open.push(format!("{a} to {b}, edge to edge: the shape of a pad is not understood.")),
                }
                distances.push(json!({"from": a, "to": b, "mm": d, "dx": dx, "dy": dy, "edge_to_edge": clear, "from_at": [p.0, p.1], "to_at": [q.0, q.1]}));
            }
            Err(e) => open.push(format!("{a} to {b}: {e}.")),
        }
    }
    let mut wanted: BTreeSet<&String> = BTreeSet::new();
    if all {
        wanted.extend(nets.keys());
    }
    for n in &asked {
        match net_named(nets.keys(), n) {
            Ok(found) => {
                wanted.insert(found);
            }
            Err(e) => open.push(format!("Net {n}: {e}.")),
        }
    }
    let mut shown = vec![];
    for name in wanted {
        let n = &nets[name];
        let length: f64 = n.layers.values().sum();
        let by_layer = n.layers.iter().map(|(l, v)| format!("{l} {v:.3}")).collect::<Vec<_>>().join(", ");
        let zone = board.zoned.contains(name);
        lines.push(format!("Net {name}: {} pads, {length:.3} mm of track{}, {} vias.{}", n.pads, if by_layer.is_empty() { String::new() } else { format!(" ({by_layer})") }, n.vias, if zone { " A copper zone is on this net, and its copper is not in the length." } else { "" }));
        let way = crate::matched::way(&board, name).ok();
        if let Some(w) = &way {
            lines.push(format!("Net {name}: {:.3} mm from the middle of one pad to the middle of the other.", w.mm));
        }
        shown.push(json!({"net": name, "pad_to_pad_mm": way.map(|w| w.mm), "pads": n.pads, "length_mm": length, "layers": n.layers, "vias": n.vias, "zone": zone}));
    }
    if as_json {
        println!("{:#}", json!({"footprints": board.feet.len(), "top": top, "bottom": bottom, "pads": pads.len(), "through_hole": through, "unplated": unplated, "vias": board.vias.len(), "track_pieces": board.tracks.len(), "track_mm": total, "copper_layers": board.copper, "surface_mount_parts": smd, "through_hole_parts": tht, "holes": drills.iter().map(|((w, h), (plated, bare))| json!({"mm": [*w as f64 / 1000., *h as f64 / 1000.], "plated": plated, "unplated": bare})).collect::<Vec<_>>(), "size_mm": size.map(|s| [s.0, s.1]), "distances": distances, "nets": shown, "not_checked": open}));
    } else {
        lines.iter().for_each(|l| println!("{l}"));
        open.iter().for_each(|l| println!("[not checked] {l}"));
    }
    Ok(if open.is_empty() { 0 } else { 5 })
}
