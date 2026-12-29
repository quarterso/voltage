//! `voltage heat BOARD POWER.csv --air C --film W --outer-um UM` (row 62): the temperature of a board over its area, from the power of its
//! components, its copper and the cooling of its two faces.
//!
//! The board is a sheet of cells that are nearly square and fill its width and height. Heat goes from cell to cell through the copper and the board material and from both faces into
//! the air; through its thickness the board is taken as even. Copper that covers a cell in part is worked out two ways: spread evenly over
//! the cell, which carries more heat than it does, and left out, which carries less. The answer lies between, and it passes only when
//! the worse one does and fails only when the better one does. A second grid with cells of twice the size gives the error of the grid.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};
use crate::copper::{layers, nearest, on, Piece, Shape};
use crate::pcb::{closes, dist, pieces, to_polygon, within, Foot, P};

pub const USAGE: &str = "usage: voltage heat BOARD.kicad_pcb POWER.csv --air C --film W/M2K --outer-um UM [--inner-um UM] [--board-k W/MK] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the temperature of a board in steady state. POWER.csv: Reference,Watts and any of To board C/W,Most C. Watts is the heat of the component, To board the thermal resistance from its chip to the board (data sheet, junction to board), and Most the highest temperature of the chip, or of the board under it without To board. --air is the temperature of the air at the board, --film how well one face of the board gives heat to it (from your own measurement or a calculation for your air flow, with radiation in it), --outer-um and --inner-um the finished copper, --board-k the conductivity of the board material, 0.3 when it is not given. Fill the zones in KiCad and save before you run it; exit codes: 0 every limit is kept, 2 could not run, 3 one is not, 5 something could not be determined";

/// W/(m K) of copper.
const COPPER: f64 = 385.;
/// Cells along the longer side of the board.
const CELLS: f64 = 96.;

/// The board in cells: which of them are board, and how well each carries heat along the sheet, in W/K.
struct Grid {
    wide: usize,
    tall: usize,
    /// Width and height of a cell in mm, and the corner of the first.
    step: P,
    from: P,
    board: Vec<bool>,
    /// With copper in part of a cell spread over it, and with it left out.
    good: Vec<f64>,
    poor: Vec<f64>,
}

fn grid(step: f64, bounds: (P, P), outline: &[(P, P)], copper: &[(Vec<Piece>, f64)], bare: f64) -> Grid {
    let count = |a: f64, b: f64| ((b - a) / step - 1e-6).ceil().max(1.) as usize;
    let (wide, tall) = (count(bounds.0 .0, bounds.1 .0), count(bounds.0 .1, bounds.1 .1));
    let step = ((bounds.1 .0 - bounds.0 .0) / wide as f64, (bounds.1 .1 - bounds.0 .1) / tall as f64);
    let middle = |i: usize| (bounds.0 .0 + ((i % wide) as f64 + 0.5) * step.0, bounds.0 .1 + ((i / wide) as f64 + 0.5) * step.1);
    let n = wide * tall;
    let inside: Vec<bool> = (0..n).map(|i| within(middle(i), outline)).collect();
    let (mut good, mut poor) = (vec![bare; n], vec![bare; n]);
    // Nine parts of each cell. For the better way a part counts when copper comes into the circle around it, so that no narrow track is
    // missed; for the worse way a cell counts only when one piece covers all of it, so that no narrow gap is.
    let circle = (step.0 / 6.).hypot(step.1 / 6.) * (1. - 1e-6);
    for (all, thick) in copper {
        let (mut hits, mut full) = (vec![0u16; n], vec![false; n]);
        for p in all.iter().filter(|p| !p.shape.guess) {
            let (low, high) = p.shape.room();
            let cell = |v: f64, from: f64, one: f64, most: usize| (((v - from) / one).floor().max(0.) as usize).min(most - 1);
            for y in cell(low.1, bounds.0 .1, step.1, tall)..=cell(high.1, bounds.0 .1, step.1, tall) {
                for x in cell(low.0, bounds.0 .0, step.0, wide)..=cell(high.0, bounds.0 .0, step.0, wide) {
                    let i = y * wide + x;
                    let m = middle(i);
                    full[i] = full[i] || covers(&p.shape, m, step);
                    for k in 0..9u16 {
                        let q = (m.0 + (f64::from(k % 3) - 1.) * step.0 / 3., m.1 + (f64::from(k / 3) - 1.) * step.1 / 3.);
                        let dot = Shape { points: vec![q], ..Shape::default() };
                        if hits[i] & (1 << k) == 0 && p.shape.apart(&dot, circle).is_some() {
                            hits[i] |= 1 << k;
                        }
                    }
                }
            }
        }
        for i in 0..n {
            let part = f64::from(hits[i].count_ones()) / 9.;
            good[i] += COPPER * thick * part;
            if full[i] {
                poor[i] += COPPER * thick;
            }
        }
    }
    Grid { wide, tall, step, from: bounds.0, board: inside, good, poor }
}

/// Whether one piece of copper covers a cell: its middle is in the copper, and no border of the copper runs through it.
fn covers(s: &Shape, m: P, step: P) -> bool {
    let (w, h) = (step.0 / 2. * (1. - 1e-6), step.1 / 2. * (1. - 1e-6));
    let cell = Shape { points: vec![(m.0 - w, m.1 - h), (m.0 + w, m.1 - h), (m.0 + w, m.1 + h), (m.0 - w, m.1 + h)], closed: true, ..Shape::default() };
    if s.closed && to_polygon(m, &s.points) == 0. {
        // A border that is as wide as the radius lies outside of the points.
        let beside = |e: &(P, P)| e.0 .0.max(e.1 .0) < m.0 - w || e.0 .0.min(e.1 .0) > m.0 + w || e.0 .1.max(e.1 .1) < m.1 - h || e.0 .1.min(e.1 .1) > m.1 + h;
        return s.edges().iter().all(|e| beside(e) || Shape { points: vec![e.0, e.1], ..Shape::default() }.apart(&cell, 0.).is_none());
    }
    // A track or a round pad holds the cell when it holds its corners, all near one piece of its line.
    s.edges().iter().any(|e| cell.points.iter().all(|c| dist(*c, nearest(*c, e.0, e.1)) <= s.radius))
}

impl Grid {
    /// The cells of a component: those under its pads and between them.
    fn under(&self, f: &Foot) -> Vec<usize> {
        let points: Vec<P> = f.pads.iter().flat_map(crate::copper::pad).flat_map(|s| { let r = s.room(); [r.0, r.1] }).collect();
        let Some(first) = points.first() else { return vec![] };
        let (low, high) = points.iter().fold((*first, *first), |b, p| ((b.0 .0.min(p.0), b.0 .1.min(p.1)), (b.1 .0.max(p.0), b.1 .1.max(p.1))));
        let middle = |i: usize| (self.from.0 + ((i % self.wide) as f64 + 0.5) * self.step.0, self.from.1 + ((i / self.wide) as f64 + 0.5) * self.step.1);
        let cells: Vec<usize> = (0..self.board.len()).filter(|i| self.board[*i]).collect();
        let found: Vec<usize> = cells.iter().copied().filter(|i| { let m = middle(*i); m.0 >= low.0 && m.0 <= high.0 && m.1 >= low.1 && m.1 <= high.1 }).collect();
        if !found.is_empty() {
            return found;
        }
        // Smaller than a cell: the one that is nearest.
        let at = ((low.0 + high.0) / 2., (low.1 + high.1) / 2.);
        cells.into_iter().min_by(|a, b| crate::pcb::dist(middle(*a), at).total_cmp(&crate::pcb::dist(middle(*b), at))).into_iter().collect()
    }

    /// How much warmer than the air each cell gets, by conjugate gradients.
    fn solve(&self, carries: &[f64], heat: &[f64], film: f64) -> Option<Vec<f64>> {
        let n = self.board.len();
        let out = 2. * film * (self.step.0 / 1000.) * (self.step.1 / 1000.);
        // Between two cells their halves are in series.
        let link = |i: usize, j: usize| if self.board[i] && self.board[j] { 2. * carries[i] * carries[j] / (carries[i] + carries[j]) } else { 0. };
        let across: Vec<f64> = (0..n).map(|i| if i % self.wide + 1 < self.wide { link(i, i + 1) * self.step.1 / self.step.0 } else { 0. }).collect();
        let down: Vec<f64> = (0..n).map(|i| if i + self.wide < n { link(i, i + self.wide) * self.step.0 / self.step.1 } else { 0. }).collect();
        let apply = |t: &[f64]| {
            let mut r: Vec<f64> = (0..n).map(|i| if self.board[i] { out * t[i] } else { t[i] }).collect();
            for i in 0..n {
                if across[i] > 0. {
                    let q = across[i] * (t[i] - t[i + 1]);
                    r[i] += q;
                    r[i + 1] -= q;
                }
                if down[i] > 0. {
                    let q = down[i] * (t[i] - t[i + self.wide]);
                    r[i] += q;
                    r[i + self.wide] -= q;
                }
            }
            r
        };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let mut t = vec![0.; n];
        let mut r = heat.to_vec();
        let mut d = r.clone();
        let (first, mut now) = (dot(&r, &r), dot(&r, &r));
        for _ in 0..20 * n {
            if now <= first * 1e-20 {
                // What goes in comes out through the two faces.
                let (gone, came) = (t.iter().sum::<f64>() * out, heat.iter().sum::<f64>());
                return ((gone - came).abs() <= 1e-6 * came).then_some(t);
            }
            let a = apply(&d);
            let step = now / dot(&d, &a);
            for i in 0..n {
                t[i] += step * d[i];
                r[i] -= step * a[i];
            }
            let next = dot(&r, &r);
            for i in 0..n {
                d[i] = r[i] + next / now * d[i];
            }
            now = next;
        }
        None
    }
}

struct Load {
    name: String,
    watts: f64,
    to_board: Option<f64>,
    most: Option<f64>,
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--air", "--film", "--outer-um", "--inner-um", "--board-k"])?;
    let [board_file, power_file] = files.as_slice() else { return Err(USAGE.into()) };
    let value = |k: &str, low: f64, high: f64| own.get(k).map(|v| v.parse::<f64>().ok().filter(|v| (low..=high).contains(v)).ok_or_else(|| format!("{k} is a number from {low} to {high}"))).transpose();
    let air = value("--air", -100., 200.)?.ok_or(USAGE)?;
    let film = value("--film", 0.1, 100_000.)?.ok_or(USAGE)?;
    let outer = value("--outer-um", 1., 1000.)?.ok_or(USAGE)?;
    let inner = value("--inner-um", 1., 1000.)?;
    let material = value("--board-k", 0.01, 500.)?.unwrap_or(0.3);
    let board = crate::pcb::load(board_file.as_ref())?;
    let table = crate::table::read(power_file, &["reference", "watts", "to board c/w", "most c"], &["reference", "watts"])?;
    let mut loads: Vec<Load> = vec![];
    for r in &table.rows {
        let name = table.get(r, "reference").to_string();
        let cell = |c: &str| number(power_file, &name, c, table.get(r, c));
        let watts = cell("watts")?.filter(|w| *w >= 0.).ok_or_else(|| format!("{power_file}: {name} needs its watts, 0 or more"))?;
        let to_board = cell("to board c/w")?;
        if to_board.is_some_and(|v| v < 0.) || loads.iter().any(|l| l.name == name) {
            return Err(format!("{power_file}: {name} is there twice, or has a resistance below 0"));
        }
        let n = board.feet.iter().filter(|f| f.reference == name && !f.pads.is_empty()).count();
        if n != 1 {
            return Err(format!("the board has {n} components {name} with pads, and one is needed"));
        }
        loads.push(Load { watts, to_board, most: cell("most c")?, name });
    }
    if loads.iter().map(|l| l.watts).sum::<f64>() <= 0. {
        return Err(format!("{power_file} has no component that gives heat"));
    }
    let outline = pieces(&board.edges);
    if board.unknown_edges > 0 || !closes(&outline) {
        return Err("the outline of the board is not closed or not understood, and its area is needed".into());
    }
    let bounds = board.bounds().ok_or("the board has no outline")?;
    if board.thickness <= 0. {
        return Err("the board file does not say how thick the board is".into());
    }
    let mut copper = vec![];
    let mut doubts: Vec<String> = vec![];
    for l in layers(&board) {
        let um = if l == "F.Cu" || l == "B.Cu" { outer } else { inner.ok_or_else(|| format!("--inner-um is needed: the board has copper on {l}"))? };
        copper.push((on(&board, &l), um * 1e-6));
    }
    if !board.unfilled.is_empty() {
        doubts.push("A zone has no filled copper in the file".into());
    }
    if board.no_width > 0 {
        doubts.push("Tracks or vias have no width in the file".into());
    }
    let long = (bounds.1 .0 - bounds.0 .0).max(bounds.1 .1 - bounds.0 .1);
    let bare = material * board.thickness / 1000.;
    // For each load: with the better and with the worse copper, on the fine grid and on the coarse one.
    let mut rises: Vec<[f64; 4]> = vec![[0.; 4]; loads.len()];
    let mut hottest = [0f64; 4];
    for (g, cells) in [CELLS, CELLS / 2.].into_iter().enumerate() {
        let grid = grid(long / cells, bounds, &outline, &copper, bare);
        let spots: Vec<Vec<usize>> = loads.iter().map(|l| board.feet.iter().find(|f| f.reference == l.name).map_or(vec![], |f| grid.under(f))).collect();
        let mut heat = vec![0.; grid.board.len()];
        for (l, s) in loads.iter().zip(&spots) {
            if s.is_empty() {
                return Err(format!("{} is not on the board", l.name));
            }
            s.iter().for_each(|i| heat[*i] += l.watts / s.len() as f64);
        }
        for (k, carries) in [&grid.good, &grid.poor].into_iter().enumerate() {
            let t = grid.solve(carries, &heat, film).ok_or("the temperatures could not be worked out")?;
            hottest[2 * g + k] = t.iter().copied().fold(0., f64::max);
            for (r, s) in rises.iter_mut().zip(&spots) {
                r[2 * g + k] = s.iter().map(|i| t[*i]).fold(0., f64::max);
            }
        }
    }
    let (mut verdicts, mut rows) = (vec![], vec![]);
    for (l, r) in loads.iter().zip(&rises) {
        // The two ways to take the copper, each with what the grid changes.
        let (error_good, error_poor) = ((r[0] - r[2]).abs(), (r[1] - r[3]).abs());
        let chip = l.watts * l.to_board.unwrap_or(0.);
        let (low, high) = (air + chip + (r[0] - error_good).min(r[1] - error_poor), air + chip + (r[0] + error_good).max(r[1] + error_poor));
        rows.push(vec![l.name.as_str().into(), l.watts.to_string().into(), format!("{:.1} to {:.1}", low - chip, high - chip).into(), if l.to_board.is_some() { format!("{low:.1} to {high:.1}").into() } else { "".into() }]);
        let Some(most) = l.most else { continue };
        let what = format!("{} at most {most} °C", if l.to_board.is_some() { "chip" } else { "board under it" });
        let answer = if low > most && doubts.is_empty() {
            Answer::Crossed
        } else if high > most && doubts.is_empty() {
            Answer::NotChecked("The limit lies inside the range that can be told from the board file.".into())
        } else if !doubts.is_empty() {
            Answer::NotChecked(format!("{}.", doubts.join(". ")))
        } else {
            Answer::Held
        };
        verdicts.push(verdict(&l.name, what, format!("{low:.1} to {high:.1} °C"), answer));
    }
    if verdicts.is_empty() {
        verdicts.push(verdict("Board", "temperature limits", "", Answer::NotChecked("The table has no limit in Most C.".into())));
    }
    let total: f64 = loads.iter().map(|l| l.watts).sum();
    let named: BTreeSet<&str> = loads.iter().map(|l| l.name.as_str()).collect();
    let notes = rows_text(&loads, &rises, air) + &format!("The warmest place of the board is {:.1} to {:.1} °C.\n", air + hottest[0].min(hottest[1]), air + hottest[0].max(hottest[1]));
    let r = Report {
        title: "Temperature of the board".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{}: {total} W from {} components, air at {air} °C, {film} W/m²K on each face.", board.name, named.len()),
        places: vec!["Component".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Temperatures".into(), head: ["Component", "Heat (W)", "Board (°C)", "Chip (°C)"].map(String::from).into(), rows })],
        how: vec![format!("Steady state on a grid of {CELLS} cells along the board. Copper {COPPER} W/mK, board material {material} W/mK, {} mm thick.", board.thickness)],
        sources: vec![crate::cmd::source(&board.name, &board.bytes), crate::cmd::source(power_file, &table.bytes)],
        last_word: "The cooling of the faces is the number that you gave, and it decides most of the result. Not in it: heat that components give to the air themselves, a hot spot inside a component, whose heat is spread evenly between its pads, heat sinks, a case, components that cover the board, and the drop through the thickness under a hot pad without vias. Compare one point with a thermocouple before you trust the rest.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &notes)
}

fn rows_text(loads: &[Load], rises: &[[f64; 4]], air: f64) -> String {
    loads.iter().zip(rises).map(|(l, r)| format!("{}: {} W, board {:.1} to {:.1} °C.\n", l.name, l.watts, air + r[0].min(r[1]), air + r[0].max(r[1]))).collect()
}
