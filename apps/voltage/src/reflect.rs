//! `voltage reflect BOARD NETS.csv` (row 87): the reflections of a net from its driver to its load, what a series resistor does to them,
//! and the plane under its tracks that its current goes back in.
//!
//! The line is taken as one impedance without loss, its driver and its load as resistors, and the edge as a straight ramp. Then the
//! voltage at the load is a sum of ramps, and its highest and lowest points are at their corners: they are worked out, not sampled.

use std::collections::BTreeSet;

use quarter_report::{Answer, Report};

use crate::cmd::{number, verdict};
use crate::copper::track;
use crate::pcb::{dist, net_named, to_polygon, Pcb, P};

pub const USAGE: &str = "usage: voltage reflect BOARD.kicad_pcb NETS.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         reflections, termination and return path of fast nets with one driver and one load. NETS.csv: Net,Edge ns,Driver ohm,Line ohm,Delay ps/mm and any of Series ohm (a resistor at the driver),Load ohm (empty for an input that takes no current),Overshoot %,Ringback %,Planes,Gap mm,Stitch mm. Edge is from 10 to 90 percent. Planes says which plane is under each layer, as F.Cu=In1.Cu=GND, with a space between two; Gap is the longest piece of track that may have no plane under it, Stitch how near a via of the plane net has to be where the net changes its layer. Fill the zones in KiCad and save before you run it; exit codes: 0 every limit is kept, 2 could not run, 3 one is not, 5 something could not be checked";

/// A track is looked at in steps of this length, mm.
const STEP: f64 = 0.05;

/// The load end of a line, as parts of what it settles to: the highest point, and the lowest after it first got there. `there` is
/// the time along the line and `ramp` that of the whole edge, in one unit.
fn swing(source: f64, line: f64, load: Option<f64>, there: f64, ramp: f64) -> Option<(f64, f64)> {
    let at_load = load.map_or(1., |r| (r - line) / (r + line));
    let at_source = (source - line) / (source + line);
    let first = line / (source + line) * (1. + at_load);
    let settled = load.map_or(1., |r| r / (r + source));
    // Each way there and back adds a ramp that is smaller by this factor.
    let k = at_load * at_source;
    let mut waves = vec![first];
    while waves[waves.len() - 1].abs() > 1e-7 * settled {
        if waves.len() > 1000 {
            return None;
        }
        waves.push(waves[waves.len() - 1] * k);
    }
    let at = |t: f64| -> f64 {
        waves.iter().enumerate().map(|(n, w)| w * ((t - (2 * n + 1) as f64 * there) / ramp).clamp(0., 1.)).sum()
    };
    let mut times: Vec<f64> = (0..waves.len()).flat_map(|n| {
        let t = (2 * n + 1) as f64 * there;
        [t, t + ramp]
    }).collect();
    times.sort_by(f64::total_cmp);
    let levels: Vec<f64> = times.iter().map(|t| at(*t) / settled).collect();
    let high = levels.iter().copied().fold(1., f64::max);
    let up = levels.iter().position(|v| *v >= 1. - 1e-6).unwrap_or(levels.len() - 1);
    let low = levels[up..].iter().copied().fold(1., f64::min);
    Some((high, low))
}

/// The longest piece of the tracks of a net on a layer that has no plane under it, over the whole width of the track.
fn bare(board: &Pcb, net: &str, layer: &str, plane: (&str, &str)) -> (f64, P) {
    let fills: Vec<(&Vec<P>, f64)> = board.fills.iter().filter(|f| f.1 == plane.0 && f.0 == plane.1).map(|f| (&f.2, f.3)).collect();
    let covered = |p: P| fills.iter().any(|f| to_polygon(p, f.0) <= f.1 / 2.);
    let mut worst = (0., (0., 0.));
    // Runs go on from one track to the next where they meet.
    let mut runs: Vec<(P, P, f64)> = vec![];
    for t in board.tracks.iter().filter(|t| t.net == net && t.layer == layer) {
        for w in track(t).points.windows(2) {
            let long = dist(w[0], w[1]);
            if long <= 0. {
                continue;
            }
            let n = (long / STEP).ceil().max(1.) as usize;
            let side = (-(w[1].1 - w[0].1) / long * t.width / 2., (w[1].0 - w[0].0) / long * t.width / 2.);
            let mut from: Option<usize> = None;
            let at = |i: usize| (w[0].0 + (w[1].0 - w[0].0) * i as f64 / n as f64, w[0].1 + (w[1].1 - w[0].1) * i as f64 / n as f64);
            for i in 0..=n {
                let ok = i < n && {
                    let (a, b) = (at(i), at(i + 1));
                    let m = ((a.0 + b.0) / 2., (a.1 + b.1) / 2.);
                    [0f64, 1., -1.].iter().all(|s| covered((m.0 + s * side.0, m.1 + s * side.1)))
                };
                match (from, ok || i == n) {
                    (None, false) => from = Some(i),
                    (Some(k), true) => {
                        runs.push((at(k), at(i), long * (i - k) as f64 / n as f64));
                        from = None;
                    }
                    _ => {}
                }
            }
        }
    }
    while let Some(mut run) = runs.pop() {
        while let Some(i) = runs.iter().position(|r| [r.0, r.1].iter().any(|p| dist(*p, run.0) < 1e-3 || dist(*p, run.1) < 1e-3)) {
            let r = runs.swap_remove(i);
            let (near, far) = if dist(r.0, run.0) < 1e-3 || dist(r.0, run.1) < 1e-3 { (r.0, r.1) } else { (r.1, r.0) };
            if dist(near, run.0) < 1e-3 { run.0 = far } else { run.1 = far }
            run.2 += r.2;
        }
        if run.2 > worst.0 {
            worst = (run.2, run.0);
        }
    }
    worst
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args, USAGE, &[])?;
    let [board_file, nets_file] = files.as_slice() else { return Err(USAGE.into()) };
    let board = crate::pcb::load(board_file.as_ref())?;
    let columns = ["net", "edge ns", "driver ohm", "line ohm", "delay ps/mm", "series ohm", "load ohm", "overshoot %", "ringback %", "planes", "gap mm", "stitch mm"];
    let table = crate::table::read(nets_file, &columns, &columns[..5])?;
    let mut names: BTreeSet<String> = board.feet.iter().flat_map(|f| &f.pads).map(|p| p.net.clone()).collect();
    names.extend(board.tracks.iter().map(|t| t.net.clone()));
    names.remove("");
    let (mut verdicts, mut notes, mut seen) = (vec![], String::new(), BTreeSet::new());
    for row in &table.rows {
        let net = net_named(&names, table.get(row, "net")).map_err(|e| format!("{nets_file}: {e}"))?;
        if !seen.insert(net) {
            return Err(format!("{nets_file}: {net} is there twice"));
        }
        let cell = |c: &str| number(nets_file, net, c, table.get(row, c)).and_then(|v| if v.is_some_and(|v| v < 0.) { Err(format!("{nets_file}: {net}: {c} is below 0")) } else { Ok(v) });
        let must = |c: &str| cell(c)?.filter(|v| *v > 0.).ok_or_else(|| format!("{nets_file}: {net}: {c} has to be above 0"));
        let (edge, driver, line, delay) = (must("edge ns")?, must("driver ohm")?, must("line ohm")?, must("delay ps/mm")?);
        let (series, load) = (cell("series ohm")?.unwrap_or(0.), cell("load ohm")?);
        if load == Some(0.) {
            return Err(format!("{nets_file}: {net}: a load of 0 ohm is a short. Leave the cell empty for an input that takes no current"));
        }
        let (over, back) = (cell("overshoot %")?, cell("ringback %")?);
        let (gap, stitch) = (cell("gap mm")?, cell("stitch mm")?);
        let mut planes: Vec<(&str, &str, &str)> = vec![];
        for p in table.get(row, "planes").split_whitespace() {
            let parts: Vec<&str> = p.splitn(3, '=').collect();
            let [layer, plane, of] = parts.as_slice() else { return Err(format!("{nets_file}: {net}: \"{p}\" is not LAYER=PLANE LAYER=NET, such as F.Cu=In1.Cu=GND")) };
            if planes.iter().any(|q| q.0 == *layer) {
                return Err(format!("{nets_file}: {net}: {layer} is there twice in Planes"));
            }
            let of = net_named(&names, of).map_err(|e| format!("{nets_file}: {net}: {e}"))?;
            planes.push((*layer, *plane, of.as_str()));
        }
        if over.is_none() && back.is_none() && gap.is_none() && stitch.is_none() {
            return Err(format!("{nets_file}: {net} has no limit"));
        }
        if (gap.is_some() || stitch.is_some()) && planes.is_empty() {
            return Err(format!("{nets_file}: {net}: Gap mm and Stitch mm need the column Planes"));
        }
        let way = crate::matched::way(&board, net);
        if over.is_some() || back.is_some() {
            let (what_over, what_back) = (over.map(|o| format!("goes at most {o} % over its level at the load")), back.map(|b| format!("falls back by at most {b} %")));
            // From 10 to 90 percent is 0.8 of a straight ramp.
            let worked = way.as_ref().map_err(String::clone).and_then(|w| {
                let there = w.mm * delay / 1000.;
                swing(driver + series, line, load, there, edge / 0.8).map(|s| (s, w.mm, there)).ok_or_else(|| "The reflections do not die out with these resistances.".to_string())
            });
            match worked {
                Err(why) => {
                    for what in [what_over, what_back].into_iter().flatten() {
                        verdicts.push(verdict(net, what, "", Answer::NotChecked(why.clone())));
                    }
                }
                Ok(((high, low), mm, there)) => {
                    let (up, down) = ((high - 1.) * 100., (1. - low) * 100.);
                    for (what, is, most) in [(what_over, up, over), (what_back, down, back)] {
                        if let (Some(what), Some(most)) = (what, most) {
                            verdicts.push(verdict(net, what, format!("{is:.1} %"), if is > most + 1e-6 { Answer::Crossed } else { Answer::Held }));
                        }
                    }
                    notes += &format!("{net}: {mm:.2} mm, {there:.3} ns one way.");
                    let want = line - driver;
                    notes += &if want > 0. { format!(" A series resistor of {want:.1} ohm at the driver matches the line.\n") } else { " The driver is as strong as the line or weaker, so a series resistor does not help.\n".to_string() };
                }
            }
        }
        let on: BTreeSet<&str> = board.tracks.iter().filter(|t| t.net == *net).map(|t| t.layer.as_str()).collect();
        if let Some(most) = gap {
            let what = format!("has at most {most} mm without a plane under it");
            if on.is_empty() {
                verdicts.push(verdict(net, what.clone(), "", Answer::NotChecked("The net has no track.".into())));
            }
            for layer in &on {
                let place = format!("{net} on {layer}");
                let Some((_, plane, of)) = planes.iter().find(|p| p.0 == *layer) else {
                    verdicts.push(verdict(&place, what.clone(), "", Answer::NotChecked(format!("Planes does not name the plane under {layer}."))));
                    continue;
                };
                // Without its width only the middle of the track would be looked at.
                if board.tracks.iter().any(|t| t.net == *net && t.layer == **layer && t.width <= 0.) {
                    verdicts.push(verdict(&place, what.clone(), "", Answer::NotChecked("A track has no width in the file.".into())));
                    continue;
                }
                let (mm, at) = bare(&board, net, layer, (*plane, *of));
                let answer = if mm == 0. || mm + 2. * STEP <= most {
                    Answer::Held
                } else if board.unfilled.contains(*of) {
                    Answer::NotChecked(format!("A zone of {of} has no filled copper in the file."))
                } else if mm - 2. * STEP > most {
                    Answer::Crossed
                } else {
                    Answer::NotChecked(format!("It is looked at in steps of {STEP} mm, and is too close to the limit."))
                };
                verdicts.push(verdict(&place, what.clone(), if mm > 0. { format!("{mm:.2} mm from {:.2}, {:.2}", at.0, at.1) } else { format!("{of} on {plane} all along") }, answer));
            }
        }
        if let Some(most) = stitch {
            let what = format!("has a via of its plane within {most} mm where it changes layer");
            let of: BTreeSet<&str> = planes.iter().map(|p| p.2).collect();
            let vias: Vec<P> = board.vias.iter().filter(|v| v.0 == *net).map(|v| v.1).collect();
            // With two planes of different nets a via of one does not join them.
            let answer_and_words = if of.len() > 1 {
                (Answer::NotChecked("Its planes are of different nets, which a capacitor has to join and a via cannot.".into()), String::new())
            } else if let Some(l) = on.iter().find(|l| !vias.is_empty() && !planes.iter().any(|p| p.0 == **l)) {
                (Answer::NotChecked(format!("Planes does not name the plane under {l}.")), String::new())
            } else if vias.is_empty() {
                (if on.len() > 1 { Answer::NotChecked("It is on more than one layer and has no via.".into()) } else if on.is_empty() { Answer::NotChecked("The net has no track.".into()) } else { Answer::Held }, "it changes no layer".to_string())
            } else {
                let through: Vec<P> = board.rings.iter().filter(|r| r.3 && of.contains(r.0.as_str())).map(|r| r.1).chain(board.feet.iter().flat_map(|f| &f.pads).filter(|p| p.through && of.contains(p.net.as_str())).map(|p| p.mid)).collect();
                let far: Vec<(P, f64)> = vias.iter().map(|v| (*v, through.iter().map(|t| dist(*v, *t)).fold(f64::INFINITY, f64::min))).collect();
                let worst = far.iter().fold(far[0], |b, x| if x.1 > b.1 { *x } else { b });
                let words = if worst.1.is_finite() { format!("{:.2} mm at {:.2}, {:.2}", worst.1, worst.0 .0, worst.0 .1) } else { "the plane has no via".to_string() };
                (if worst.1 > most + 1e-6 { Answer::Crossed } else { Answer::Held }, words)
            };
            verdicts.push(verdict(net, what, answer_and_words.1, answer_and_words.0));
        }
    }
    let r = Report {
        title: "Reflections and return paths".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {} nets, against {nets_file}.", board.name, table.rows.len()),
        places: vec!["Net".into()],
        limits: verdicts.len(),
        verdicts,
        how: vec!["Reflection at an end: (R - Z) / (R + Z). The voltage at the load is the sum of the ramps that come back and forth.".into()],
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(nets_file, &table.bytes)],
        last_word: "Not in it: how late a load gets to its level behind a driver that is weaker than the line, the capacitance of the load and of vias, the loss of the line, crosstalk, and a driver whose resistance changes with its level. The impedance and the delay are the ones of the table; voltage impedance gives the width for an impedance.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &notes)
}
