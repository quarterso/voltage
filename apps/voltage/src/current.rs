//! `voltage current BOARD CURRENTS.csv` (row 81): the copper of a board for its currents and its heat. The narrowest track and the vias
//! of a net against the current it carries (IPC-2221), and for pads the copper that spreads their heat, the vias under them, and how
//! wide the copper is by which they meet their zone: wide for heat, narrow (thermal relief) for a pad that has to be soldered.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};
use crate::copper::{nearest, pad, Shape};
use crate::pcb::{dist, net_named, to_polygon, Pad, Pcb, P};

pub const USAGE: &str = "usage: voltage current BOARD.kicad_pcb CURRENTS.csv --outer-um UM [--inner-um UM] [--plate-um UM] [--pads PADS.csv] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         copper for current and heat. CURRENTS.csv: Net,Amps,Rise C, where every track of the net has to carry the current with that rise in temperature, by IPC-2221. --outer-um and --inner-um are the finished copper thickness of the layers, --plate-um that of the wall of a via. PADS.csv: Pad (U1.9) and any of Area mm2 (least copper of its net on its layer), Vias (least number in the pad), Join least mm and Join most mm (width of copper between the pad and its zone, added up around it). Fill the zones in KiCad and save before you run it; exit codes: 0 every limit is kept, 2 could not run, 3 one is not, 5 something could not be checked";

/// Amperes by IPC-2221 for a cross section in square mm.
fn carries(mm2: f64, rise: f64, outside: bool) -> f64 {
    let mils = mm2 / (0.0254 * 0.0254);
    let k = if outside { 0.048 } else { 0.024 };
    k * rise.powf(0.44) * mils.powf(0.725)
}

fn area(points: &[P]) -> f64 {
    let n = points.len();
    let twice: f64 = (0..n).map(|i| {
        let (a, b) = (points[i], points[(i + 1) % n]);
        a.0 * b.1 - b.0 * a.1
    }).sum();
    twice.abs() / 2.
}

/// The area of a shape with its round border, for one without a dent.
fn whole(s: &Shape) -> f64 {
    let round: f64 = s.edges().iter().map(|e| dist(e.0, e.1)).sum();
    let inner = if s.closed { area(&s.points) } else { 0. };
    let border = if s.closed { round } else { 2. * round };
    inner + border * s.radius + std::f64::consts::PI * s.radius * s.radius
}

/// Whether a point lies in the copper of a zone.
fn in_zone(p: P, points: &[P], line: f64) -> bool {
    to_polygon(p, points) <= line / 2.
}

/// The rim of a pad, `by` outside of it, as points all around. None when its shape is not understood.
fn rim(p: &Pad, by: f64) -> Option<Vec<P>> {
    let shapes = pad(p);
    let [s] = shapes.as_slice() else { return None };
    if s.guess {
        return None;
    }
    let far = p.size.0 + p.size.1 + by;
    let outside = |q: P| !(s.closed && to_polygon(q, &s.points) == 0.) && s.edges().iter().all(|e| dist(q, nearest(q, e.0, e.1)) > s.radius + by);
    Some((0..1440).map(|k| {
        let a = (f64::from(k) / 4.).to_radians();
        let at = |r: f64| (p.mid.0 + r * a.cos(), p.mid.1 + r * a.sin());
        let (mut low, mut high) = (0., far);
        for _ in 0..40 {
            let m = (low + high) / 2.;
            if outside(at(m)) { high = m } else { low = m }
        }
        at(high)
    }).collect())
}

/// How wide the copper is that crosses the rim of a pad 0.02 mm outside of it.
fn join(p: &Pad, zones: &[(&Vec<P>, f64)]) -> Option<f64> {
    let rim = rim(p, 0.02)?;
    Some((0..rim.len()).map(|i| {
        let (a, b) = (rim[i], rim[(i + 1) % rim.len()]);
        let m = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
        if zones.iter().any(|z| in_zone(m, z.0, z.1)) { dist(a, b) } else { 0. }
    }).sum())
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--outer-um", "--inner-um", "--plate-um", "--pads"])?;
    let [board_file, nets_file] = files.as_slice() else { return Err(USAGE.into()) };
    let um = |k: &str| own.get(k).map(|v| v.parse::<f64>().ok().filter(|v| (1. ..=1000.).contains(v)).ok_or_else(|| format!("{k} is a thickness from 1 to 1000 micrometres"))).transpose();
    let (outer, inner, plate) = (um("--outer-um")?.ok_or(USAGE)?, um("--inner-um")?, um("--plate-um")?);
    let board = crate::pcb::load(board_file.as_ref())?;
    let table = crate::table::read(nets_file, &["net", "amps", "rise c"], &["net", "amps", "rise c"])?;
    let mut names: BTreeSet<String> = board.feet.iter().flat_map(|f| &f.pads).map(|p| p.net.clone()).collect();
    names.extend(board.tracks.iter().map(|t| t.net.clone()));
    names.remove("");
    let (mut verdicts, mut rows, mut seen) = (vec![], vec![], BTreeSet::new());
    for row in &table.rows {
        let net = net_named(&names, table.get(row, "net")).map_err(|e| format!("{nets_file}: {e}"))?;
        if !seen.insert(net) {
            return Err(format!("{nets_file}: {net} is there twice"));
        }
        let cell = |c: &str| number(nets_file, net, c, table.get(row, c))?.filter(|v| *v > 0.).ok_or_else(|| format!("{nets_file}: {net}: {c} has to be above 0"));
        let (amps, rise) = (cell("amps")?, cell("rise c")?);
        // A fitted curve is not carried on without end.
        let known = amps <= 35. && (10. ..=100.).contains(&rise);
        let beyond = || Answer::NotChecked("Voltage uses this formula up to 35 A and for a rise from 10 to 100 °C only.".into());
        let mut worst: Option<(f64, String)> = None;
        let mut open: Option<String> = None;
        let tracks: Vec<_> = board.tracks.iter().filter(|t| t.net == *net).collect();
        for t in &tracks {
            let outside = matches!(t.layer.as_str(), "F.Cu" | "B.Cu");
            let Some(thick) = (if outside { Some(outer) } else { inner }) else {
                open = Some(format!("--inner-um is not given, and {net} has a track on {}.", t.layer));
                continue;
            };
            if t.width <= 0. {
                open = Some("A track has no width in the file.".into());
                continue;
            }
            // A wider track counts as 10 mm.
            let can = carries(t.width.min(10.) * thick / 1000., rise, outside);
            if worst.as_ref().map_or(true, |w| can < w.0) {
                worst = Some((can, format!("{} mm on {} at {:.2}, {:.2} carries {can:.2} A", t.width, t.layer, t.from.0, t.from.1)));
            }
        }
        if board.zoned.contains(net) {
            open = Some("A zone is on this net, and how narrow its copper gets is not measured.".into());
        } else if tracks.is_empty() {
            open = Some("The net has no track.".into());
        }
        let found = worst.as_ref().map_or(String::new(), |w| w.1.clone());
        let answer = match &worst {
            _ if !known => beyond(),
            Some(w) if w.0 < amps * (1. - 1e-9) => Answer::Crossed,
            _ => open.map_or(Answer::Held, Answer::NotChecked),
        };
        verdicts.push(verdict(net, format!("tracks carry {amps} A at {rise} °C rise"), found, answer));

        let vias: Vec<f64> = board.rings.iter().zip(&board.via_holes).filter(|v| v.0 .0 == *net).map(|v| *v.1).collect();
        let mut each = String::new();
        if !vias.is_empty() {
            let hole = vias.iter().copied().fold(f64::INFINITY, f64::min);
            let (found, answer) = match plate {
                _ if hole <= 0. => (String::new(), Answer::NotChecked("A via has no hole size in the file.".into())),
                None => (String::new(), Answer::NotChecked("--plate-um is not given.".into())),
                Some(um) => {
                    // The hole is the finished one, and its wall stands around it.
                    let t = um / 1000.;
                    let one = |hole: f64| carries(std::f64::consts::PI * (hole + t) * t, rise, false);
                    let can = one(hole);
                    // All together, at best: vias of a larger hole carry more.
                    let all: f64 = vias.iter().map(|h| one(*h)).sum();
                    each = format!("{can:.2}");
                    let words = format!("the smallest of {} carries {can:.2} A", vias.len());
                    let answer = if !known {
                        beyond()
                    } else if can >= amps * (1. - 1e-9) {
                        Answer::Held
                    } else if all < amps * (1. - 1e-9) {
                        Answer::Crossed
                    } else {
                        Answer::NotChecked("One via is not enough, and how the current is shared between them is not known.".into())
                    };
                    (words, answer)
                }
            };
            verdicts.push(verdict(net, format!("vias carry {amps} A at {rise} °C rise"), found, answer));
        }
        rows.push(vec![net.as_str().into(), amps.to_string().into(), rise.to_string().into(), worst.map_or(String::new(), |w| format!("{:.2}", w.0)).into(), vias.len().to_string().into(), each.into()]);
    }
    let mut sources = vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(nets_file, &table.bytes)];
    if let Some(file) = own.get("--pads") {
        sources.push(crate::cmd::source(file, &pads(&board, file, &mut verdicts)?));
    }
    let r = Report {
        title: "Copper for current and heat".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} nets, outer copper {outer} µm.", board.name, table.rows.len()),
        places: vec!["Net or pad".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "What the copper carries".into(), head: ["Net", "Current (A)", "Rise (°C)", "Narrowest track carries (A)", "Vias", "One via carries (A)"].map(String::from).into(), rows })],
        how: vec!["IPC-2221: I = k · ΔT^0.44 · A^0.725, k = 0.048 outside and 0.024 inside, A in square mils. A via counts as an inner conductor with the area of its wall.".into()],
        sources,
        last_word: "The rise is that of a track alone in still air. Tracks beside each other, a hot part near by and a closed case add to it. Every track of a net counts, also one that carries less of the current.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}

/// The rows of PADS.csv: the bytes of the file, and a verdict for each limit.
fn pads(board: &Pcb, file: &str, verdicts: &mut Vec<quarter_report::Verdict>) -> Result<Vec<u8>, String> {
    let limits = ["area mm2", "vias", "join least mm", "join most mm"];
    let table = crate::table::read(file, &["pad", limits[0], limits[1], limits[2], limits[3]], &["pad"])?;
    let mut seen = BTreeSet::new();
    for row in &table.rows {
        let name = table.get(row, "pad");
        if !seen.insert(name) {
            return Err(format!("{file}: {name} is there twice"));
        }
        let (part, pin) = name.rsplit_once('.').ok_or_else(|| format!("{file}: \"{name}\" is not a pad such as U1.9"))?;
        let found: Vec<&Pad> = board.feet.iter().filter(|f| f.reference == part).flat_map(|f| &f.pads).filter(|p| p.number == pin).collect();
        let [p] = found.as_slice() else { return Err(format!("{file}: the board has {} pads {name}, and one is needed", found.len())) };
        let mut values = vec![];
        for c in limits {
            let v = number(file, name, c, table.get(row, c))?;
            if v.is_some_and(|v| v < 0.) {
                return Err(format!("{file}: {name}: {c} is below 0"));
            }
            values.push(v);
        }
        if values.iter().all(Option::is_none) {
            return Err(format!("{file}: {name} has no limit"));
        }
        let hidden = board.unfilled.contains(&p.net);
        let here = |layer: &str| match layer { "F.Cu" => p.front, "B.Cu" => p.back, _ => p.through };
        let near: Vec<&(String, String, Vec<P>, f64)> = board.fills.iter().filter(|f| f.0 == p.net && !p.net.is_empty() && here(&f.1)).collect();
        let shapes = pad(p);
        let odd = shapes.iter().any(|s| s.guess) || shapes.len() != 1;
        let unknown = || if hidden { Some("Its zone has no filled copper in the file.".to_string()) } else if odd { Some("The shape of the pad is not understood.".to_string()) } else { None };
        // A limit that asks for more passes only when all is known, and one that is kept already is kept.
        let mut least = |what: String, is: f64, words: String, want: f64| {
            let answer = if is >= want - 1e-6 && !odd { Answer::Held } else { unknown().map_or(Answer::Crossed, Answer::NotChecked) };
            verdicts.push(verdict(name, what, words, answer));
        };
        if let Some(want) = values[0] {
            // The layer with the most copper at the pad; the pad itself lies partly in it and counts once.
            let mut best: f64 = 0.;
            let layers: BTreeSet<&str> = near.iter().map(|f| f.1.as_str()).collect();
            for l in layers {
                let touching: f64 = near.iter().filter(|f| f.1 == l).filter(|f| {
                    let zone = Shape { points: f.2.clone(), closed: true, radius: f.3 / 2., ..Shape::default() };
                    shapes.iter().any(|s| s.apart(&zone, 1e-6).is_some())
                }).map(|f| area(&f.2)).sum();
                best = best.max(touching);
            }
            let own = if odd { 0. } else { whole(&shapes[0]) };
            least(format!("at least {want} mm² of copper on one layer"), best.max(own), format!("{:.2} mm²", best.max(own)), want);
        }
        if let Some(want) = values[1] {
            let n = board.rings.iter().filter(|v| v.0 == p.net && !p.net.is_empty() && shapes.iter().any(|s| !s.guess && s.apart(&Shape { points: vec![v.1], ..Shape::default() }, 1e-6).is_some())).count();
            least(format!("at least {want} vias in the pad"), n as f64, format!("{n}"), want);
        }
        let zones: Vec<(&Vec<P>, f64)> = near.iter().map(|f| (&f.2, f.3)).collect();
        let layers: BTreeSet<&str> = near.iter().map(|f| f.1.as_str()).collect();
        // Added up over the layers that the pad is on.
        let wide: Option<f64> = if zones.is_empty() { Some(0.) } else { layers.iter().map(|l| join(p, &near.iter().filter(|f| f.1 == *l).map(|f| (&f.2, f.3)).collect::<Vec<_>>())).sum() };
        if let Some(want) = values[2] {
            least(format!("meets its zone over at least {want} mm"), wide.unwrap_or(0.), wide.map_or(String::new(), |w| format!("{w:.2} mm")), want);
        }
        if let Some(most) = values[3] {
            let answer = match wide {
                Some(w) if w > most + 1e-6 => Answer::Crossed,
                Some(_) => unknown().map_or(Answer::Held, Answer::NotChecked),
                None => Answer::NotChecked("The shape of the pad is not understood.".into()),
            };
            verdicts.push(verdict(name, format!("meets its zone over at most {most} mm"), wide.map_or(String::new(), |w| format!("{w:.2} mm")), answer));
        }
    }
    Ok(table.bytes)
}
