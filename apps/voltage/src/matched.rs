//! `voltage match BOARD GROUPS.csv` (row 79): the rules of fast nets on a routed board. The lengths of a group against each
//! other, the gap of a differential pair and how much of it runs apart, the longest way and the vias.
//!
//! A length is the way from the middle of one pad to the middle of the other, and is given only for a net whose tracks make one
//! line between two pads. A net with a branch, a loose end, a third pad or a zone is Not checked. The height of a via counts when
//! it goes from the front to the back and the file says how thick the board is; else only when every net of a group changes
//! between the same layers.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};
use crate::copper::{pad, track, Shape};
use crate::pcb::{dist, net_named, Pcb, Track, P};

pub const USAGE: &str = "usage: voltage match BOARD.kicad_pcb GROUPS.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         length matching, differential pairs and limits of fast nets. GROUPS.csv: Group,Nets and any of Within mm,Most mm,Vias,Gap mm,Gap tolerance mm,Uncoupled mm. Nets stand in one cell with spaces between them. Within is the most that two lengths of the group may differ, Most the longest way, Vias the most vias of a net. A row with Gap is a pair of two nets: Gap is the room between their tracks, and Uncoupled the length that may run with another gap; exit codes: 0 every rule is kept, 2 could not run, 3 one is not, 5 one could not be checked";

/// Two ends of tracks that meet.
const MEET: f64 = 1e-3;
/// A pair is looked at in steps of this length, mm.
const STEP: f64 = 0.05;

/// The way of a net from pad to pad.
pub(crate) struct Way {
    pub(crate) mm: f64,
    vias: usize,
    /// Each change of layer, "B.Cu F.Cu", in order of their names.
    changes: Vec<String>,
}

/// A place where ends of tracks meet: its middle, its layer or "*" at a via, and the ends as track and side.
struct Joint {
    at: P,
    layer: String,
    ends: Vec<(usize, bool)>,
}

pub(crate) fn way(board: &Pcb, net: &str) -> Result<Way, String> {
    if board.zoned.contains(net) {
        return Err(format!("A copper zone is on {net}, so its way is not one line."));
    }
    let pads: Vec<_> = board.feet.iter().flat_map(|f| f.pads.iter().map(move |p| (format!("{}.{}", f.reference, p.number), p))).filter(|p| p.1.net == net && !p.1.unplated).collect();
    if pads.len() != 2 {
        return Err(format!("{net} has {} pads, and a way goes between two.", pads.len()));
    }
    let tracks: Vec<&Track> = board.tracks.iter().filter(|t| t.net == net).collect();
    let vias: Vec<P> = board.vias.iter().filter(|v| v.0 == net).map(|v| v.1).collect();
    let mut joints: Vec<Joint> = vec![];
    for (i, t) in tracks.iter().enumerate() {
        for (first, at) in [(true, t.from), (false, t.to)] {
            let layer = if vias.iter().any(|v| dist(*v, at) < MEET) { "*" } else { t.layer.as_str() };
            match joints.iter_mut().find(|j| j.layer == layer && dist(j.at, at) < MEET) {
                Some(j) => j.ends.push((i, first)),
                None => joints.push(Joint { at, layer: layer.into(), ends: vec![(i, first)] }),
            }
        }
    }
    if joints.iter().any(|j| j.ends.len() > 2) {
        return Err(format!("{net} has a branch, so its way is not one line."));
    }
    // The two loose ends lie one in each pad.
    let loose: Vec<usize> = (0..joints.len()).filter(|k| joints[*k].ends.len() == 1).collect();
    let lies_in = |k: usize| -> Option<usize> {
        let j = &joints[k];
        let layer = tracks[j.ends[0].0].layer.as_str();
        let dot = Shape { points: vec![j.at], ..Shape::default() };
        pads.iter().position(|(_, p)| {
            let here = match layer { "F.Cu" => p.front, "B.Cu" => p.back, _ => p.through };
            here && pad(p).iter().any(|s| !s.guess && s.apart(&dot, 1e-6).is_some())
        })
    };
    let (start, end) = match loose.as_slice() {
        [a, b] => match (lies_in(*a), lies_in(*b)) {
            (Some(x), Some(y)) if x != y => ((*a, x), (*b, y)),
            _ => return Err(format!("A track of {net} ends beside its pads.")),
        },
        _ => return Err(format!("The tracks of {net} do not make one line from {} to {}.", pads[0].0, pads[1].0)),
    };
    let mut mm = dist(joints[start.0].at, pads[start.1].1.mid) + dist(joints[end.0].at, pads[end.1].1.mid);
    let mut changes = vec![];
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut here = start.0;
    while let Some((i, first)) = joints[here].ends.iter().find(|e| !used.contains(&e.0)).copied() {
        used.insert(i);
        mm += tracks[i].length();
        let Some(next) = joints.iter().position(|j| j.ends.contains(&(i, !first))) else { break };
        here = next;
        if let Some(on) = joints[here].ends.iter().find(|e| !used.contains(&e.0)) {
            let mut two = [tracks[i].layer.as_str(), tracks[on.0].layer.as_str()];
            two.sort();
            if two[0] != two[1] {
                changes.push(two.join(" "));
            }
        }
    }
    if here != end.0 || used.len() != tracks.len() {
        return Err(format!("{net} has tracks that are not on its way from pad to pad."));
    }
    changes.sort();
    Ok(Way { mm, vias: vias.len(), changes })
}

impl Way {
    /// The height of its vias, when it is known.
    fn height(&self, thick: f64) -> Option<f64> {
        if self.changes.is_empty() {
            return Some(0.);
        }
        (thick > 0. && self.changes.iter().all(|c| c == "B.Cu F.Cu")).then(|| thick * self.changes.len() as f64)
    }
}

/// How much of the tracks of `a` has no track of `b` beside it at the gap, mm.
fn apart(board: &Pcb, a: &str, b: &str, gap: f64, within: f64) -> f64 {
    let others: Vec<(&str, Shape)> = board.tracks.iter().filter(|t| t.net == b).map(|t| (t.layer.as_str(), track(t))).collect();
    let mut out = 0.;
    for t in board.tracks.iter().filter(|t| t.net == a) {
        for w in track(t).points.windows(2) {
            let long = dist(w[0], w[1]);
            let n = (long / STEP).ceil().max(1.) as usize;
            for i in 0..n {
                let s = (i as f64 + 0.5) / n as f64;
                let dot = Shape { points: vec![(w[0].0 + s * (w[1].0 - w[0].0), w[0].1 + s * (w[1].1 - w[0].1))], radius: t.width / 2., ..Shape::default() };
                let near = others.iter().filter(|o| o.0 == t.layer).filter_map(|o| dot.apart(&o.1, f64::INFINITY)).map(|d| d.0).fold(f64::INFINITY, f64::min);
                if (near - gap).abs() > within + 1e-6 {
                    out += long / n as f64;
                }
            }
        }
    }
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args, USAGE, &[])?;
    let [board_file, groups_file] = files.as_slice() else { return Err(USAGE.into()) };
    let board = crate::pcb::load(board_file.as_ref())?;
    let columns = ["group", "nets", "within mm", "most mm", "vias", "gap mm", "gap tolerance mm", "uncoupled mm"];
    let table = crate::table::read(groups_file, &columns, &columns[..2])?;
    let mut names: BTreeSet<String> = board.feet.iter().flat_map(|f| &f.pads).map(|p| p.net.clone()).collect();
    names.extend(board.tracks.iter().map(|t| t.net.clone()));
    names.remove("");
    let mut verdicts = vec![];
    let mut rows = vec![];
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let over = |is: f64, most: f64| is > most + 1e-6;
    for row in &table.rows {
        let group = table.get(row, "group");
        if group.is_empty() || !seen.insert(group) {
            return Err(format!("{groups_file}: a row has no Group, or {group} has two rows"));
        }
        let cell = |c: &str| number(groups_file, group, c, table.get(row, c)).and_then(|v| if v.is_some_and(|v| v < 0.) { Err(format!("{groups_file}: {group}: {c} is below 0")) } else { Ok(v) });
        let (within, most, vias) = (cell("within mm")?, cell("most mm")?, cell("vias")?);
        let (gap, tolerance, uncoupled) = (cell("gap mm")?, cell("gap tolerance mm")?, cell("uncoupled mm")?);
        let mut nets: Vec<&String> = vec![];
        for n in table.get(row, "nets").split_whitespace() {
            let net = net_named(&names, n).map_err(|e| format!("{groups_file}: {group}: {e}"))?;
            if nets.contains(&net) {
                return Err(format!("{groups_file}: {group}: {n} is there twice"));
            }
            nets.push(net);
        }
        if nets.is_empty() || nets.len() < 2 && within.is_some() || gap.is_some() && nets.len() != 2 {
            return Err(format!("{groups_file}: {group}: Within needs two nets or more, and Gap needs two"));
        }
        if gap.is_some() != tolerance.is_some() || gap.is_some() != uncoupled.is_some() {
            return Err(format!("{groups_file}: {group}: Gap mm, Gap tolerance mm and Uncoupled mm go together"));
        }
        if within.is_none() && most.is_none() && vias.is_none() && gap.is_none() {
            return Err(format!("{groups_file}: {group} has no rule"));
        }
        let ways: Vec<(&String, Result<Way, String>)> = nets.iter().map(|n| (*n, way(&board, n))).collect();
        for (net, w) in &ways {
            let place = format!("{group} {net}");
            match w {
                Err(why) => {
                    verdicts.push(verdict(&place, "goes in one line from pad to pad", "", Answer::NotChecked(why.clone())));
                    rows.push(vec![group.into(), net.as_str().into(), "".into(), "".into(), "".into()]);
                }
                Ok(w) => {
                    let height = w.height(board.thickness);
                    if let Some(m) = most {
                        let all = w.mm + height.unwrap_or(0.);
                        let answer = if over(all, m) { Answer::Crossed } else if height.is_none() { Answer::NotChecked("How high its vias are is not known, so the way is longer than this.".into()) } else { Answer::Held };
                        verdicts.push(verdict(&place, format!("is at most {m} mm long"), format!("{all:.3} mm"), answer));
                    }
                    if let Some(v) = vias {
                        verdicts.push(verdict(&place, format!("has at most {v} vias"), w.vias.to_string(), if w.vias as f64 > v { Answer::Crossed } else { Answer::Held }));
                    }
                    rows.push(vec![group.into(), net.as_str().into(), format!("{:.3}", w.mm).into(), w.vias.to_string().into(), height.map_or("not known".to_string(), |h| format!("{h:.3}")).into()]);
                }
            }
        }
        if let Some(d) = within {
            let what = format!("lengths differ by at most {d} mm");
            let good: Vec<(&String, &Way)> = ways.iter().filter_map(|(n, w)| w.as_ref().ok().map(|w| (*n, w))).collect();
            let alike = good.windows(2).all(|w| w[0].1.changes == w[1].1.changes);
            // With the same changes of layer the height is the same in each, whatever it is.
            let lengths: Vec<Option<f64>> = good.iter().map(|(_, w)| if alike { Some(w.mm) } else { w.height(board.thickness).map(|h| w.mm + h) }).collect();
            if good.len() < nets.len() {
                verdicts.push(verdict(group, what, "", Answer::NotChecked("The length of a net is not known.".into())));
            } else if lengths.iter().any(Option::is_none) {
                verdicts.push(verdict(group, what, "", Answer::NotChecked("The nets change between other layers, and how high their vias are is not known.".into())));
            } else {
                let all: Vec<(&String, f64)> = good.iter().map(|g| g.0).zip(lengths.into_iter().flatten()).collect();
                let least = all.iter().fold(all[0], |b, x| if x.1 < b.1 { *x } else { b });
                let longest = all.iter().fold(all[0], |b, x| if x.1 > b.1 { *x } else { b });
                let differ = longest.1 - least.1;
                verdicts.push(verdict(group, what, format!("{differ:.3} mm, from {} with {:.3} mm to {} with {:.3} mm", least.0, least.1, longest.0, longest.1), if over(differ, d) { Answer::Crossed } else { Answer::Held }));
            }
        }
        if let (Some(g), Some(t), Some(most)) = (gap, tolerance, uncoupled) {
            let what = format!("runs at a gap of {g} mm but for {most} mm");
            let (a, b) = (nets[0].as_str(), nets[1].as_str());
            let tracks = |n: &str| board.tracks.iter().any(|t| t.net == n);
            let answer_and_words = if !tracks(a) || !tracks(b) {
                (String::new(), Answer::NotChecked("One of the two has no track.".into()))
            } else if board.tracks.iter().any(|t| (t.net == a || t.net == b) && t.width <= 0.) {
                (String::new(), Answer::NotChecked("A track of the pair has no width in the file.".into()))
            } else {
                let off = apart(&board, a, b, g, t).max(apart(&board, b, a, g, t));
                // At each end of a part that runs apart a step can count for the other side.
                let answer = if off == 0. || !over(off + 2. * STEP, most) {
                    Answer::Held
                } else if over(off - 2. * STEP, most) {
                    Answer::Crossed
                } else {
                    Answer::NotChecked(format!("It is looked at in steps of {STEP} mm, and is too close to the limit."))
                };
                (format!("{off:.2} mm run with another gap"), answer)
            };
            verdicts.push(verdict(group, what, answer_and_words.0, answer_and_words.1));
        }
    }
    let r = Report {
        title: "Length matching and differential pairs".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} groups of {}, against {groups_file}.", table.rows.len(), board.name),
        places: vec!["Group".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Ways from pad to pad".into(), head: ["Group", "Net", "Tracks (mm)", "Vias", "Height of the vias (mm)"].map(String::from).into(), rows })],
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(groups_file, &table.bytes)],
        last_word: "Lengths are of copper in mm. A signal is faster on an outer layer than on an inner one, and the way inside a chip's package is not in the board file. The width for an impedance is in voltage impedance; the plane under the tracks is not looked at here.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, "")
}
