//! Works a circuit out: the operating point, sweeps, small signals over frequency, and time. The method is the one
//! every SPICE has: the currents into each node sum to zero, Newton's steps for what is not linear, and the
//! trapezoid rule for what stores charge or flux, with the step held by the error it makes.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::device::{BjtAt, DiodeAt, JfetAt, MosAt, Switch, VdmosAt, ZERO_C, given, limit_channel, limit_junction, thermal_voltage};
use crate::expr::{Expr, Inputs, eval};
use crate::matrix::Matrix;
use crate::netlist::{Analysis, Circuit, Fault, Input, Kind, MOST_CORNERS, Scale, Sweep, Wave};
use crate::num::C64;

/// The smallest conductance across a junction. It keeps a node that is shut off from having no voltage at all.
const GMIN: f64 = 1e-12;
const REL: f64 = 1e-6;
const VOLT: f64 = 1e-9;
const AMP: f64 = 1e-13;
/// What other SPICE programs take as still, as a part of the value and in volts. See `NOISY`.
const COARSE: (f64, f64) = (1e-3, 1e-6);
/// A node that only a shut junction holds, such as the far end of a diode that goes nowhere, moves by the rounding of
/// the numbers around it, more than `REL` allows, and for ever. After so many rounds within `COARSE`, and no further
/// than that from where they began, it is where it belongs.
const NOISY: usize = 30;
/// How far the charge of one step may be off.
const STEP_REL: f64 = 1e-4;
const CHARGE_TOL: f64 = 1e-15;
const MOST_POINTS: usize = 2_000_000;
/// The first step after a start or a corner, as a part of the widest step.
const FIRST_STEP: f64 = 1e-6;
/// A formula of `time` is looked at this often within a step, as a part of the whole run: what it does for longer is seen.
const SEEN: f64 = 1e-5;
/// How far such a formula may be from the straight line between two points, as a part of its span.
const BENT: f64 = 1e-3;
/// `.tran ... startup` turns the sources on over this time, as LTspice does.
const TURNED_ON: f64 = 20e-6;
/// A jump in a formula of `time` is taken in a step this short, as a part of the widest one.
const JUMP: f64 = 1e-5;

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    /// "V(out)", "I(R1)"
    pub name: String,
    pub unit: &'static str,
    pub values: Vec<f64>,
    /// The other part of a complex number, for small signals. Empty otherwise.
    pub imag: Vec<f64>,
    /// Of a node or a part inside a subcircuit or inside a part. Lists and drawings of curves leave it out.
    pub inner: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    /// "Operating point", "DC sweep", "AC", "Transient"
    pub title: &'static str,
    /// What runs along the bottom, and its unit. Empty for an operating point.
    pub axis: String,
    pub axis_unit: &'static str,
    pub log: bool,
    pub x: Vec<f64>,
    pub series: Vec<Series>,
    /// In a sweep of two sources: how many points each curve has.
    pub curve: usize,
    /// In a sweep of two sources: the second one, and its value for each curve. None for every other plot.
    pub outer: Option<(String, Vec<f64>)>,
}

impl Plot {
    pub fn get(&self, name: &str) -> Option<&Series> {
        self.series.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// The curves of a sweep of two sources, one after the other in every series, by their names: "V2=10". Empty for a
    /// plot with one curve.
    pub fn curve_names(&self) -> Vec<String> {
        if self.curve == 0 || self.curve >= self.x.len() {
            return vec![];
        }
        (0..self.x.len() / self.curve).map(|k| match self.outer.as_ref().and_then(|(what, v)| Some((what, *v.get(k)?))) {
            Some((what, v)) => crate::step::label(&[(crate::step::What::Param(what.clone()), v)]),
            None => format!("curve {}", k + 1),
        }).collect()
    }
}

/// Does every analysis of the circuit. Without one it does the operating point.
pub fn run(c: &Circuit, stop: &AtomicBool) -> Result<Vec<Plot>, Vec<Fault>> {
    run_noted(c, stop).map(|(plots, _)| plots)
}

/// The words by which a note says that an answer is only as good as `COARSE`.
pub const ROUGH: &str = "taken before the numbers had come to rest";

/// The same, with what a person should know of the answer: where it was taken before it had come to rest.
pub fn run_noted(c: &Circuit, stop: &AtomicBool) -> Result<(Vec<Plot>, Vec<Fault>), Vec<Fault>> {
    let faults = look(c);
    if !faults.is_empty() {
        return Err(faults);
    }
    let list = if c.analyses.is_empty() { vec![Analysis::Op] } else { c.analyses.clone() };
    let (mut out, mut notes) = (vec![], vec![]);
    for a in &list {
        let mut s = Sim::new(c);
        let plots = match a {
            Analysis::Op => s.op_plot().map(|p| vec![p]),
            Analysis::Dc(sweeps) => s.dc(sweeps, stop).map(|p| vec![p]),
            Analysis::Ac { scale, points, from, to } => s.ac(scale, *points, *from, *to, stop).map(|p| vec![p]),
            Analysis::Tran { stop: end, start, step, shown, from_rest } => s.tran(*end, *start, (*step, *shown), *from_rest, stop).map(|p| vec![p]),
            Analysis::Noise { out: at, src, scale, points, from, to } => s.noise(*at, src, scale, *points, *from, *to, stop),
            Analysis::Four { freq, harmonics, periods, outs } => noise::four(c, out.iter().rev().find(|p: &&Plot| p.title == "Transient"), *freq, *harmonics, *periods, outs),
            Analysis::Tf { out: at, src } => s.tf(*at, src),
        }
        .map_err(|f| vec![f])?;
        notes.extend(s.rough_note(plots.first().map_or("", |p| p.title)));
        out.extend(plots);
    }
    Ok((out, notes))
}

// ---------- what a person should hear before the equations have no answer

struct Groups(Vec<usize>);

impl Groups {
    fn top(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// False when the two were together already.
    fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.top(a), self.top(b));
        self.0[a] = b;
        a != b
    }
}

fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// Finds what would leave the equations without one answer.
pub fn look(c: &Circuit) -> Vec<Fault> {
    let mut out = vec![];
    if c.parts.is_empty() {
        return vec![Fault::new(0, "", "there is nothing in this circuit yet")];
    }
    let n = c.nodes.len();
    if !c.parts.iter().any(|p| p.nodes.contains(&0)) {
        return vec![Fault::new(0, "ground", "The circuit has no ground. A voltage is always measured against one point: put a ground where 0 V is, most often at the minus side of the supply.")];
    }
    let (mut reach, mut stiff) = (Groups((0..n).collect()), Groups((0..n).collect()));
    let mut loops: Vec<(usize, usize, usize)> = vec![];
    // What sets a voltage with no resistance of its own.
    let stiff_part = |k: &Kind| match k {
        Kind::V(s) => s.rser == 0.,
        Kind::L { rser, .. } => *rser == 0.,
        Kind::E(..) | Kind::H(..) | Kind::Bv(_) => true,
        _ => false,
    };
    for (i, p) in c.parts.iter().enumerate() {
        let v = &p.nodes;
        match &p.kind {
            Kind::C { .. } | Kind::I(_) | Kind::G(..) | Kind::F(..) | Kind::Bi(_) | Kind::K(..) => {}
            Kind::M { .. } => {
                reach.join(v[0], v[2]);
                reach.join(v[3], v[2]);
            }
            Kind::Vd { .. } => {
                reach.join(v[0], v[2]);
            }
            _ => {
                for w in v.windows(2) {
                    reach.join(w[0], w[1]);
                }
            }
        }
        if stiff_part(&p.kind) && !stiff.join(v[0], v[1]) {
            loops.push((i, v[0], v[1]));
        }
    }
    for (i, a, b) in loops {
        let me = &c.parts[i];
        let with: Vec<&str> = c.parts.iter().enumerate().filter(|(j, p)| *j != i && p.nodes.len() > 1 && stiff_part(&p.kind) && (p.nodes[..2] == [a, b] || p.nodes[..2] == [b, a])).map(|(_, p)| p.name.as_str()).collect();
        let say = if a == b {
            format!("Both ends of {} are on the same wire, so it is shorted.", me.name)
        } else if with.is_empty() {
            format!("{} closes a loop of sources and coils with no resistance in it, so its current has no limit. Put a small resistor in line.", me.name)
        } else {
            format!("{} and {} are side by side with nothing between them. Each sets the same voltage, so the current has no limit. Put a small resistor in line with one.", me.name, list(&with))
        };
        out.push(Fault::new(me.line, &me.name, say));
    }
    let ground = reach.top(0);
    let mut told: Vec<usize> = vec![];
    for i in 1..n {
        let g = reach.top(i);
        if g == ground || told.contains(&g) || !c.parts.iter().any(|p| p.nodes.contains(&i)) {
            continue;
        }
        told.push(g);
        let mut at: Vec<&str> = (1..n).filter(|j| reach.top(*j) == g).map(|j| c.nodes[j].as_str()).collect();
        let more = at.len().saturating_sub(4);
        at.truncate(4);
        let names = if more > 0 { format!("{} and {more} more", at.join(", ")) } else { list(&at) };
        let line = c.parts.iter().find(|p| p.nodes.contains(&i)).map_or(0, |p| p.line);
        out.push(Fault::new(line, at[0], format!("Nothing sets the voltage of {names}. Only capacitors, gates or current sources reach it, and no steady current can flow through those. Give it a way to ground, such as a 10Meg resistor.")));
    }
    out
}

/// Things that work and are probably not meant.
pub fn doubts(c: &Circuit) -> Vec<Fault> {
    let mut out = c.notes.clone();
    for (i, name) in c.nodes.iter().enumerate().skip(1) {
        let mut on = c.parts.iter().filter(|p| p.nodes.contains(&i));
        if let (Some(p), None) = (on.next(), on.next())
            && p.nodes.iter().filter(|x| **x == i).count() == 1
            && !c.inner.contains(&i)
        {
            out.push(Fault::new(p.line, name, format!("{name} touches only {}. Is a wire missing?", p.name)));
        }
    }
    out
}

mod noise;

// ---------- the equations

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Nothing moves.
    Still,
    /// `a` times the new charge, and how much of the last current counts: 0 for the first step after a corner.
    Time { a: f64, keep: f64 },
    /// Slopes only, with the capacitances on the side.
    Small,
}

/// One part, ready for the matrix: its model at this temperature, and the places of its inner nodes.
enum Ready {
    Plain,
    Branch(usize),
    Coil { at: usize, slot: usize, l: f64, with: Vec<(usize, f64)> },
    Cap { slot: usize },
    Diode { d: Box<DiodeAt>, inner: usize, slot: usize, old: usize },
    Bjt { q: Box<BjtAt>, sign: f64, c: usize, b: usize, e: usize, slot: usize, old: usize },
    Mos { m: Box<MosAt>, sign: f64, d: usize, s: usize, slot: usize, old: usize, meyer: usize },
    Vdmos { m: Box<VdmosAt>, sign: f64, d: usize, g: usize, s: usize, k: usize, slot: usize, old: usize },
    Jfet { j: Box<JfetAt>, sign: f64, d: usize, s: usize, slot: usize, old: usize },
    Switch { model: Switch, state: usize },
}

struct Sim<'a> {
    c: &'a Circuit,
    ready: Vec<Ready>,
    /// The values of the sources now, as a sweep may turn them.
    dc: Vec<f64>,
    temp_c: f64,
    size: usize,
    /// Voltages and branch currents. Place 0 is ground and stays 0.
    x: Vec<f64>,
    old: Vec<f64>,
    /// Charges and fluxes, the newest first, and the currents they make.
    q: [Vec<f64>; 4],
    i: [Vec<f64>; 2],
    /// Voltage and capacitance of the gates that SPICE adds up step by step.
    gate: Vec<[f64; 2]>,
    gate_new: Vec<[f64; 2]>,
    switch: Vec<bool>,
    switch_new: Vec<bool>,
    current: Vec<[f64; 3]>,
    time: f64,
    /// For a hard start: how much of every source is on, and a conductance from every node to ground.
    ramp: f64,
    shunt: f64,
    /// Where that conductance pulls each node to, for the last way to a point of rest. Empty: to ground.
    anchor: Vec<f64>,
    /// How much of the independent sources is on: less than all of it only in the first 20 us of `.tran ... startup`.
    turned_on: f64,
    /// Nodes held at a start value.
    held: Vec<(usize, f64)>,
    /// The first pass begins at voltages near which junctions conduct.
    fresh: bool,
    /// Of each formula: where it looked at its inputs.
    looks: Vec<Vec<Look>>,
    /// The last answer was taken by `NOISY`: the unknown that still moved most, and by how much.
    rough: Option<(usize, f64)>,
    /// Of the answers that were kept: how many were taken that way, and the one that moved most.
    rough_kept: (usize, usize, f64),
}

struct Pass<'m> {
    m: &'m mut Matrix<f64>,
    b: &'m mut [f64],
    x: &'m [f64],
    mode: Mode,
    q: &'m mut [f64],
    was: &'m [f64],
    i: &'m mut [f64],
    i_was: &'m [f64],
    /// Row, column, capacitance: only for small signals.
    caps: Vec<(usize, usize, f64)>,
}

/// Where a formula looked at one of its inputs, so that it does not jump from one side to the other for ever. An op amp
/// with a gain of a million does that: at one supply its answer is the other one. When an input turns round and has
/// not come nearer, it may only go half as far as before, and then a little further each time.
#[derive(Debug, Clone, Copy)]
struct Look {
    at: f64,
    step: f64,
    most: f64,
}

impl Look {
    /// Goes to `new`, or as far as it may. True when that was not the whole way.
    fn go(&mut self, new: f64) -> bool {
        let want = new - self.at;
        if want * self.step < 0. && want.abs() > 0.5 * self.step.abs() {
            self.most = 0.5 * self.step.abs();
        } else {
            self.most *= 1.3;
        }
        self.step = want.clamp(-self.most, self.most);
        self.at = if self.step == want { new } else { self.at + self.step };
        self.step != want
    }
}

/// How a current follows a voltage: between which nodes, by how much, and the voltage it was worked out at.
type By = (usize, usize, f64, f64);

impl Pass<'_> {
    fn add(&mut self, r: usize, c: usize, v: f64) {
        if r > 0 && c > 0 {
            self.m.add(r - 1, c - 1, v);
        }
    }

    fn rhs(&mut self, r: usize, v: f64) {
        if r > 0 {
            self.b[r - 1] += v;
        }
    }

    fn v(&self, a: usize, b: usize) -> f64 {
        self.x[a] - self.x[b]
    }

    fn conduct(&mut self, a: usize, b: usize, g: f64) {
        self.add(a, a, g);
        self.add(b, b, g);
        self.add(a, b, -g);
        self.add(b, a, -g);
    }

    /// A current from `a` to `b` through the part.
    fn current(&mut self, a: usize, b: usize, i: f64, by: &[By]) {
        let mut rest = i;
        for &(p, n, g, v) in by {
            self.add(a, p, g);
            self.add(a, n, -g);
            self.add(b, p, -g);
            self.add(b, n, g);
            rest -= g * v;
        }
        self.rhs(a, -rest);
        self.rhs(b, rest);
    }

    /// A charge between `a` and `b`. Returns the current that fills it.
    fn charge(&mut self, slot: usize, a: usize, b: usize, q: f64, by: &[By]) -> f64 {
        self.q[slot] = q;
        match self.mode {
            Mode::Still => {
                self.i[slot] = 0.;
                0.
            }
            Mode::Time { a: k, keep } => {
                let i = k * (q - self.was[slot]) - keep * self.i_was[slot];
                self.i[slot] = i;
                let by: Vec<By> = by.iter().map(|&(p, n, c, v)| (p, n, c * k, v)).collect();
                self.current(a, b, i, &by);
                i
            }
            Mode::Small => {
                for &(p, n, c, _) in by {
                    for (r, col, v) in [(a, p, c), (a, n, -c), (b, p, -c), (b, n, c)] {
                        if r > 0 && col > 0 {
                            self.caps.push((r - 1, col - 1, v));
                        }
                    }
                }
                0.
            }
        }
    }
}

fn unknown_is_node(c: &Circuit, u: usize) -> Option<&str> {
    c.nodes.get(u).map(String::as_str)
}

impl<'a> Sim<'a> {
    fn new(c: &'a Circuit) -> Sim<'a> {
        let dc = c.parts.iter().map(|p| match &p.kind { Kind::V(s) | Kind::I(s) => s.dc, _ => 0. }).collect();
        let mut s = Sim {
            c, ready: vec![], dc, temp_c: c.temp_c, size: 0, x: vec![], old: vec![], q: Default::default(), i: Default::default(), gate: vec![], gate_new: vec![], switch: vec![], switch_new: vec![],
            current: vec![[0.; 3]; c.parts.len()], time: 0., ramp: 1., shunt: 0., anchor: vec![], turned_on: 1., held: vec![], fresh: true, looks: vec![vec![]; c.parts.len()], rough: None, rough_kept: (0, 0, 0.),
        };
        s.prepare();
        s
    }

    /// Makes the models at the temperature that holds now, and gives every inner node and branch its place.
    fn prepare(&mut self) {
        let t = self.temp_c + ZERO_C;
        let mut next = self.c.nodes.len() - 1;
        let (mut slots, mut olds, mut gates, mut switches) = (0, 0, 0, 0);
        let mut coils: Vec<Option<(usize, f64)>> = vec![None; self.c.parts.len()];
        self.ready = vec![];
        for (n, p) in self.c.parts.iter().enumerate() {
            let mut inner = |need: bool, or: usize| {
                if need {
                    next += 1;
                    next
                } else {
                    or
                }
            };
            let mut take = |count: usize| {
                slots += count;
                slots - count
            };
            let mut keep = |count: usize| {
                olds += count;
                olds - count
            };
            let v = &p.nodes;
            self.ready.push(match &p.kind {
                Kind::V(_) | Kind::E(..) | Kind::H(..) | Kind::Bv(_) => Ready::Branch(inner(true, 0)),
                Kind::L { l, .. } => {
                    let at = inner(true, 0);
                    coils[n] = Some((at, *l));
                    Ready::Coil { at, slot: take(1), l: *l, with: vec![] }
                }
                Kind::C { .. } => Ready::Cap { slot: take(1) },
                Kind::D { model, area } => {
                    let d = model.at(t, area.max(1e-12));
                    Ready::Diode { inner: inner(d.gs > 0., v[0]), d: Box::new(d), slot: take(1), old: keep(1) }
                }
                Kind::Q { model, sign, area } => {
                    let q = model.at(t, area.max(1e-12));
                    let (c, b, e) = (inner(q.grc > 0., v[0]), inner(q.has_rb(), v[1]), inner(q.gre > 0., v[2]));
                    Ready::Bjt { q: Box::new(q), sign: *sign, c, b, e, slot: take(4), old: keep(2) }
                }
                Kind::M { model, sign, size } => {
                    let m = model.at(t, *sign, size);
                    let (d, s) = (inner(m.grd > 0., v[0]), inner(m.grs > 0., v[2]));
                    gates += 3;
                    Ready::Mos { m: Box::new(m), sign: *sign, d, s, slot: take(5), old: keep(4), meyer: gates - 3 }
                }
                Kind::Vd { model, sign } => {
                    let m = model.at(t, *sign);
                    let (d, g, s, k) = (inner(m.mos.grd > 0., v[0]), inner(m.grg > 0., v[1]), inner(m.mos.grs > 0., v[2]), inner(m.body.gs > 0., v[2]));
                    Ready::Vdmos { m: Box::new(m), sign: *sign, d, g, s, k, slot: take(3), old: keep(3) }
                }
                Kind::J { model, sign, area } => {
                    let j = model.at(t, area.max(1e-12));
                    let (d, s) = (inner(j.grd > 0., v[0]), inner(j.grs > 0., v[2]));
                    Ready::Jfet { j: Box::new(j), sign: *sign, d, s, slot: take(2), old: keep(3) }
                }
                Kind::S { model, .. } | Kind::W { model, .. } => {
                    switches += 1;
                    Ready::Switch { model: model.clone(), state: switches - 1 }
                }
                _ => Ready::Plain,
            });
        }
        for p in &self.c.parts {
            if let Kind::K(a, b, k) = p.kind
                && let (Some((pa, la)), Some((pb, lb))) = (coils[a], coils[b])
            {
                let m = k * (la * lb).abs().sqrt();
                for (one, other) in [(a, pb), (b, pa)] {
                    if let Ready::Coil { with, .. } = &mut self.ready[one] {
                        with.push((other, m));
                    }
                }
            }
        }
        self.size = next;
        self.x = vec![0.; next + 1];
        self.old = vec![0.; olds];
        self.q = std::array::from_fn(|_| vec![0.; slots]);
        self.i = std::array::from_fn(|_| vec![0.; slots]);
        self.gate = vec![[0.; 2]; gates];
        self.gate_new = self.gate.clone();
        self.switch = vec![false; switches];
        self.switch_new = self.switch.clone();
        self.fresh = true;
    }

    /// Fills the equations at the voltages `self.x`. True when a junction had to be held back.
    #[allow(clippy::too_many_lines)]
    fn load(&mut self, m: &mut Matrix<f64>, b: &mut [f64], mode: Mode) -> Result<(bool, Vec<(usize, usize, f64)>), Fault> {
        m.clear();
        b.fill(0.);
        let mut held_back = false;
        let x = self.x.clone();
        let [q_new, q_was, ..] = &mut self.q;
        let [i_new, i_was] = &mut self.i;
        let mut p = Pass { m, b, x: &x, mode, q: q_new, was: q_was, i: i_new, i_was, caps: vec![] };
        let (time, temp_c, ramp, fresh) = (self.time, self.temp_c, self.ramp, self.fresh);
        // The place of the current of a part that has a branch.
        let branch = |ready: &[Ready], i: usize| match ready[i] {
            Ready::Branch(at) | Ready::Coil { at, .. } => at,
            _ => 0,
        };
        let vt = thermal_voltage(temp_c + ZERO_C);
        for (n, part) in self.c.parts.iter().enumerate() {
            let v = &part.nodes;
            let mut out = [0.; 3];
            match (&part.kind, &self.ready[n]) {
                (Kind::R(r), _) => {
                    let r = r.at(temp_c);
                    p.conduct(v[0], v[1], 1. / r);
                    out[0] = p.v(v[0], v[1]) / r;
                }
                (Kind::C { c, .. }, Ready::Cap { slot }) => {
                    let u = p.v(v[0], v[1]);
                    out[0] = p.charge(*slot, v[0], v[1], c * u, &[(v[0], v[1], *c, u)]);
                }
                (Kind::L { rser, .. }, Ready::Coil { at, slot, l, with }) => {
                    p.add(*at, *at, -rser);
                    p.add(v[0], *at, 1.);
                    p.add(v[1], *at, -1.);
                    p.add(*at, v[0], 1.);
                    p.add(*at, v[1], -1.);
                    let all = || std::iter::once((*at, *l)).chain(with.iter().copied());
                    let flux: f64 = all().map(|(k, l)| l * x[k]).sum();
                    p.q[*slot] = flux;
                    match mode {
                        Mode::Still => p.i[*slot] = 0.,
                        Mode::Time { a, keep } => {
                            for (k, l) in all() {
                                p.add(*at, k, -a * l);
                            }
                            let past = a * p.was[*slot] + keep * p.i_was[*slot];
                            p.rhs(*at, -past);
                            p.i[*slot] = a * flux - past;
                        }
                        Mode::Small => p.caps.extend(all().map(|(k, l)| (at - 1, k - 1, -l))),
                    }
                    out[0] = x[*at];
                }
                (Kind::V(s), Ready::Branch(at)) => {
                    let e = { let w = &s.wave; match mode { Mode::Time { .. } => w.at(time).unwrap_or(self.dc[n]), _ => self.dc[n] } } * ramp * self.turned_on;
                    for (r, c, g) in [(v[0], *at, 1.), (v[1], *at, -1.), (*at, v[0], 1.), (*at, v[1], -1.)] {
                        p.add(r, c, g);
                    }
                    p.add(*at, *at, -s.rser);
                    p.rhs(*at, e);
                    out[0] = x[*at];
                }
                (Kind::I(s), _) => {
                    let i = match mode { Mode::Time { .. } => s.wave.at(time).unwrap_or(self.dc[n]), _ => self.dc[n] } * ramp * self.turned_on;
                    p.current(v[0], v[1], i, &[]);
                    out[0] = i;
                }
                (Kind::E(a, b, g), Ready::Branch(at)) => {
                    for (r, c, g) in [(v[0], *at, 1.), (v[1], *at, -1.), (*at, v[0], 1.), (*at, v[1], -1.), (*at, *a, -g), (*at, *b, *g)] {
                        p.add(r, c, g);
                    }
                    out[0] = x[*at];
                }
                (Kind::G(a, b, g), _) => {
                    let u = p.v(*a, *b);
                    p.current(v[0], v[1], g * u, &[(*a, *b, *g, u)]);
                    out[0] = g * u;
                }
                (Kind::F(by, g), _) => {
                    let k = branch(&self.ready, *by);
                    p.add(v[0], k, *g);
                    p.add(v[1], k, -g);
                    out[0] = g * x[k];
                }
                (Kind::H(by, r), Ready::Branch(at)) => {
                    for (row, c, g) in [(v[0], *at, 1.), (v[1], *at, -1.), (*at, v[0], 1.), (*at, v[1], -1.), (*at, branch(&self.ready, *by), -r)] {
                        p.add(row, c, g);
                    }
                    out[0] = x[*at];
                }
                (Kind::Bv(f) | Kind::Bi(f), r) => {
                    let at: Vec<(usize, usize)> = f.inputs.iter().map(|i| match i { Input::Volt(a, b) => (*a, *b), Input::Cur(i) => (branch(&self.ready, *i), 0) }).collect();
                    let mut vars: Vec<f64> = at.iter().map(|(a, b)| x[*a] - x[*b]).collect();
                    let looks = &mut self.looks[n];
                    if fresh || looks.len() != vars.len() {
                        *looks = vars.iter().map(|v| Look { at: *v, step: 0., most: f64::MAX }).collect();
                    } else if mode != Mode::Small {
                        for (l, v) in looks.iter_mut().zip(&mut vars) {
                            held_back |= l.go(*v);
                            *v = l.at;
                        }
                    }
                    let ask = |e: &Expr, seed| eval(e, &Inputs { vars: &vars, seed, time, temp_c }).map_err(|w| Fault::new(part.line, &part.name, w));
                    let value = ask(&f.expr, None)?.v;
                    if !value.is_finite() {
                        return Err(Fault::new(part.line, &part.name, format!("the formula of {} has no number as its answer here. Does it divide by zero?", part.name)));
                    }
                    let mut by: Vec<By> = vec![];
                    for (k, (a, b)) in at.iter().enumerate() {
                        let d = ask(&f.expr, Some(k))?.d;
                        by.push((*a, *b, if d.is_finite() { d.clamp(-1e15, 1e15) } else { 0. }, vars[k]));
                    }
                    if let Ready::Branch(at) = r {
                        for (row, c, g) in [(v[0], *at, 1.), (v[1], *at, -1.), (*at, v[0], 1.), (*at, v[1], -1.)] {
                            p.add(row, c, g);
                        }
                        let mut rest = value * ramp;
                        for (a, b, g, u) in by {
                            p.add(*at, a, -g * ramp);
                            p.add(*at, b, g * ramp);
                            rest -= g * u * ramp;
                        }
                        p.rhs(*at, rest);
                        out[0] = x[*at];
                    } else {
                        p.current(v[0], v[1], value, &by);
                        out[0] = value;
                    }
                }
                (Kind::D { .. }, Ready::Diode { d, inner, slot, old }) => {
                    if *inner != v[0] {
                        p.conduct(v[0], *inner, d.gs);
                    }
                    let mut u = p.v(*inner, v[1]);
                    if fresh {
                        u = if d.vcrit.is_finite() { d.vcrit } else { 0. };
                        held_back = true;
                    } else {
                        held_back |= d.limit(&mut u, self.old[*old]);
                    }
                    self.old[*old] = u;
                    let (i, g) = d.current(u);
                    let (i, g) = (i + GMIN * u, g + GMIN);
                    p.current(*inner, v[1], i, &[(*inner, v[1], g, u)]);
                    out[0] = i;
                    if d.has_charge() {
                        let (q, c) = d.charge(u);
                        out[0] += p.charge(*slot, *inner, v[1], q, &[(*inner, v[1], c, u)]);
                    }
                }
                (Kind::Q { .. }, Ready::Bjt { q, sign, c, b, e, slot, old }) => {
                    let s = *sign;
                    if *c != v[0] {
                        p.conduct(v[0], *c, q.grc);
                    }
                    if *e != v[2] {
                        p.conduct(v[2], *e, q.gre);
                    }
                    let (mut be, mut bc) = (s * p.v(*b, *e), s * p.v(*b, *c));
                    if fresh {
                        (be, bc) = (q.vcrit, 0.);
                        held_back = true;
                    } else {
                        held_back |= limit_junction(&mut be, self.old[*old], vt, q.vcrit);
                        held_back |= limit_junction(&mut bc, self.old[*old + 1], vt, q.vcrit);
                    }
                    (self.old[*old], self.old[*old + 1]) = (be, bc);
                    let k = q.point(be, bc);
                    if *b != v[1] {
                        p.conduct(v[1], *b, 1. / k.rb.max(1e-6));
                    }
                    let by = |d: [f64; 2]| [(*b, *e, d[0], s * be), (*b, *c, d[1], s * bc)];
                    p.current(*c, *e, s * k.ic.v, &by(k.ic.d));
                    p.current(*b, *e, s * k.ib.v, &by(k.ib.d));
                    p.conduct(*b, *e, GMIN);
                    p.conduct(*b, *c, GMIN);
                    let ibe = p.charge(*slot, *b, *e, s * k.qbe.v, &by(k.qbe.d));
                    let ibc = p.charge(*slot + 1, *b, *c, s * k.qbc.v, &by(k.qbc.d));
                    let outer = s * p.v(v[1], *c);
                    let (qx, cx) = q.outer(outer);
                    let ix = p.charge(*slot + 2, v[1], *c, s * qx, &[(v[1], *c, cx, s * outer)]);
                    let sub = v.get(3).copied().unwrap_or(0);
                    let u = s * p.v(sub, *c);
                    let (qs, cs) = q.js.charge(u);
                    let is = p.charge(*slot + 3, sub, *c, s * qs, &[(sub, *c, cs, s * u)]);
                    let (ic, ib) = (s * k.ic.v - ibc - ix - is, s * k.ib.v + ibe + ibc + ix);
                    // What goes into the substrate comes out at the emitter too.
                    out = [ic, ib, -(ic + ib + is)];
                }
                (Kind::M { .. }, Ready::Mos { m, sign, d, s, slot, old, meyer }) => {
                    let (g, bulk, sg) = (v[1], v[3], *sign);
                    if *d != v[0] {
                        p.conduct(v[0], *d, m.grd);
                    }
                    if *s != v[2] {
                        p.conduct(v[2], *s, m.grs);
                    }
                    let (mut gs, mut ds, mut bs) = (sg * p.v(g, *s), sg * p.v(*d, *s), sg * p.v(bulk, *s));
                    if fresh {
                        (gs, ds, bs) = (m.threshold() + 0.1, 0., -1.);
                        held_back = true;
                    } else {
                        let was = &self.old[*old..*old + 3];
                        held_back |= limit_channel(&mut gs, &mut ds, [was[0], was[1]], m.threshold());
                        if ds >= 0. {
                            held_back |= limit_junction(&mut bs, was[2], m.vt, m.body_s.vcrit);
                        } else {
                            // The drain is the lower end, so its junction is the one that may conduct.
                            let mut bd = bs - ds;
                            if limit_junction(&mut bd, was[2] - was[1], m.vt, m.body_d.vcrit) {
                                bs = bd + ds;
                                held_back = true;
                            }
                        }
                    }
                    self.old[*old..*old + 3].copy_from_slice(&[gs, ds, bs]);
                    let bd = bs - ds;
                    let (id, von) = channel(m, &mut p, sg, [*d, g, *s, bulk], [gs, ds, bs]);
                    let junction = |p: &mut Pass, body: &crate::device::Body, to: usize, u: f64, slot: usize| {
                        let e = crate::expr::safe_exp(u / m.vt);
                        let (i, c) = (body.is * (e.0 - 1.) + GMIN * u, body.is / m.vt * e.1 + GMIN);
                        p.current(bulk, to, sg * i, &[(bulk, to, c, sg * u)]);
                        let (q, c) = body.charge(u);
                        sg * i + p.charge(slot, bulk, to, sg * q, &[(bulk, to, c, sg * u)])
                    };
                    let ibd = junction(&mut p, &m.body_d, *d, bd, *slot + 3);
                    let ibs = junction(&mut p, &m.body_s, *s, bs, *slot + 4);
                    // The gate: fixed overlap, and what the channel adds, summed up step by step as SPICE does.
                    let (forward, vgs, vds) = if ds >= 0. { (true, gs, ds) } else { (false, gs - ds, -ds) };
                    let [near, far, under] = m.meyer(vgs, vds, von);
                    let c = if forward { [near, far, under] } else { [far, near, under] };
                    let ends = [(*s, gs), (*d, gs - ds), (bulk, gs - bs)];
                    let mut gates = [0.; 3];
                    for (k, (to, u)) in ends.into_iter().enumerate() {
                        let cap = c[k] + m.overlap[k];
                        let [u_was, c_was] = self.gate[*meyer + k];
                        self.gate_new[*meyer + k] = [u, cap];
                        let q = if matches!(mode, Mode::Time { .. }) { p.was[*slot + k] * sg + 0.5 * (cap + c_was) * (u - u_was) } else { cap * u };
                        gates[k] = p.charge(*slot + k, g, to, sg * q, &[(g, to, cap, sg * u)]);
                    }
                    // What comes through the gate leaves at the end it went to, as a wire there would see it.
                    out = [id - ibd - gates[1], gates.iter().sum(), -id - ibs - gates[0]];
                }
                (Kind::Vd { .. }, Ready::Vdmos { m, sign, d, g, s, k, slot, old }) => {
                    let sg = *sign;
                    for (a, b, c) in [(v[0], *d, m.mos.grd), (v[1], *g, m.grg), (v[2], *s, m.mos.grs), (v[2], *k, m.body.gs)] {
                        if a != b {
                            p.conduct(a, b, c);
                        }
                    }
                    if m.grds > 0. {
                        p.conduct(v[0], v[2], m.grds);
                    }
                    let (mut gs, mut ds, mut sd) = (sg * p.v(*g, *s), sg * p.v(*d, *s), sg * p.v(*k, v[0]));
                    if fresh {
                        (gs, ds, sd) = (m.mos.threshold() + 0.1, 0., -1.);
                        held_back = true;
                    } else {
                        held_back |= limit_channel(&mut gs, &mut ds, [self.old[*old], self.old[*old + 1]], m.mos.threshold());
                        held_back |= m.body.limit(&mut sd, self.old[*old + 2]);
                    }
                    self.old[*old..*old + 3].copy_from_slice(&[gs, ds, sd]);
                    let (id, _) = channel(&m.mos, &mut p, sg, [*d, *g, *s, *s], [gs, ds, 0.]);
                    let (i, c) = m.body.current(sd);
                    let (i, c) = (i + GMIN * sd, c + GMIN);
                    p.current(*k, v[0], sg * i, &[(*k, v[0], c, sg * sd)]);
                    let (q, c) = m.body.charge(sd);
                    let ib = sg * i + p.charge(*slot, *k, v[0], sg * q, &[(*k, v[0], c, sg * sd)]);
                    let igs = p.charge(*slot + 1, *g, *s, sg * m.cgs * gs, &[(*g, *s, m.cgs, sg * gs)]);
                    let gd = gs - ds;
                    let (q, c) = m.gate_drain(gd);
                    let igd = p.charge(*slot + 2, *g, *d, sg * q, &[(*g, *d, c, sg * gd)]);
                    let idd = id - ib - igd;
                    out = [idd, igs + igd, -(idd + igs + igd)];
                }
                (Kind::J { .. }, Ready::Jfet { j, sign, d, s, slot, old }) => {
                    let (g, sg) = (v[1], *sign);
                    for (a, b, c) in [(v[0], *d, j.grd), (v[2], *s, j.grs)] {
                        if a != b {
                            p.conduct(a, b, c);
                        }
                    }
                    let (mut gs, mut ds) = (sg * p.v(g, *s), sg * p.v(*d, *s));
                    if fresh {
                        (gs, ds) = (-1., 0.);
                        held_back = true;
                    } else {
                        held_back |= limit_junction(&mut gs, self.old[*old], j.vt, j.vcrit);
                        held_back |= limit_channel(&mut gs, &mut ds, [self.old[*old], self.old[*old + 1]], j.vto);
                    }
                    self.old[*old..*old + 2].copy_from_slice(&[gs, ds]);
                    let gd = gs - ds;
                    let id = if ds >= 0. {
                        let k = j.channel(gs, ds);
                        p.current(*d, *s, sg * k.v, &[(g, *s, k.d[0], sg * gs), (*d, *s, k.d[1], sg * ds)]);
                        sg * k.v
                    } else {
                        let k = j.channel(gd, -ds);
                        p.current(*s, *d, sg * k.v, &[(g, *d, k.d[0], sg * gd), (*s, *d, k.d[1], -sg * ds)]);
                        -sg * k.v
                    };
                    let mut gate = 0.;
                    let mut back = 0.;
                    for (n, (to, u, junction)) in [(*s, gs, &j.gs), (*d, gd, &j.gd)].into_iter().enumerate() {
                        let (i, c) = j.gate(u, junction);
                        let (i, c) = (i + GMIN * u, c + GMIN);
                        p.current(g, to, sg * i, &[(g, to, c, sg * u)]);
                        let (q, c) = junction.charge(u);
                        let all = sg * i + p.charge(*slot + n, g, to, sg * q, &[(g, to, c, sg * u)]);
                        gate += all;
                        if n == 1 {
                            back = all;
                        }
                    }
                    out = [id - back, gate, -(id - back) - gate];
                }
                (Kind::S { p: a, n: b, .. }, Ready::Switch { model, state }) => {
                    let u = p.v(*a, *b);
                    let (g, slope) = switch(model, true, u, self.switch[*state], &mut self.switch_new[*state]);
                    let w = p.v(v[0], v[1]);
                    p.current(v[0], v[1], g * w, &[(v[0], v[1], g, w), (*a, *b, slope * w, u)]);
                    out[0] = g * w;
                }
                (Kind::W { by, .. }, Ready::Switch { model, state }) => {
                    let k = branch(&self.ready, *by);
                    let (g, slope) = switch(model, false, x[k], self.switch[*state], &mut self.switch_new[*state]);
                    let w = p.v(v[0], v[1]);
                    p.current(v[0], v[1], g * w, &[(v[0], v[1], g, w), (k, 0, slope * w, x[k])]);
                    out[0] = g * w;
                }
                _ => {}
            }
            self.current[n] = out;
        }
        for u in 1..self.c.nodes.len() {
            if self.shunt > 0. {
                p.add(u, u, self.shunt);
                p.rhs(u, self.shunt * self.anchor.get(u).copied().unwrap_or(0.));
            }
        }
        for &(u, volts) in &self.held {
            p.add(u, u, 1e6);
            p.rhs(u, 1e6 * volts);
        }
        let caps = std::mem::take(&mut p.caps);
        self.fresh = false;
        Ok((held_back, caps))
    }

    /// Newton's steps until nothing moves any more.
    fn settle(&mut self, mode: Mode, most: usize) -> Result<(), Fault> {
        let mut m = Matrix::new(self.size);
        let mut b = vec![0.; self.size];
        let (mut worst, mut moved) = (0, 0.);
        self.rough = None;
        let mut quiet: Option<(usize, Vec<f64>)> = None;
        self.looks.iter_mut().flatten().for_each(|l| (l.step, l.most) = (0., f64::MAX));
        for round in 0..most {
            let (held_back, _) = self.load(&mut m, &mut b, mode)?;
            m.solve(&mut b).map_err(|s| self.stuck(s.unknown + 1))?;
            let mut still = !held_back && round > 0;
            let mut far = 0.;
            let coarse = |a: f64, b: f64| (a - b).abs() <= COARSE.0 * a.abs().max(b.abs()) + COARSE.1;
            let mut calm = still;
            for (u, new) in b.iter().enumerate() {
                let u = u + 1;
                if !new.is_finite() {
                    return Err(self.stuck(u));
                }
                let floor = if u < self.c.nodes.len() { VOLT } else { AMP };
                let off = (new - self.x[u]).abs() / (REL * new.abs().max(self.x[u].abs()) + floor);
                if off > 1. {
                    still = false;
                }
                if off > far {
                    (far, worst, moved) = (off, u, (new - self.x[u]).abs());
                }
                calm &= coarse(*new, self.x[u]);
                self.x[u] = *new;
            }
            quiet = match quiet {
                Some((n, from)) if calm => Some((n + 1, from)),
                _ if calm => Some((1, self.x.clone())),
                _ => None,
            };
            if quiet.as_ref().is_some_and(|(n, from)| *n >= NOISY && from.iter().zip(&self.x).all(|(a, b)| coarse(*a, *b))) && !still {
                still = true;
                self.rough = Some((worst, moved));
            }
            if still {
                // Once more at the answer, for the currents and charges of every part.
                self.load(&mut m, &mut b, mode)?;
                return Ok(());
            }
        }
        Err(self.stuck(worst))
    }

    /// Counts the last answer when it was taken before it had come to rest. Called for the answers that are kept.
    fn keep_rough(&mut self) {
        if let Some((u, moved)) = self.rough.take() {
            self.rough_kept.0 += 1;
            if moved >= self.rough_kept.2 {
                (self.rough_kept.1, self.rough_kept.2) = (u, moved);
            }
        }
    }

    fn rough_note(&self, title: &str) -> Option<Fault> {
        let (count, u, moved) = self.rough_kept;
        if count == 0 {
            return None;
        }
        let part = || self.ready.iter().position(|r| matches!(r, Ready::Branch(at) | Ready::Coil { at, .. } if *at == u)).map(|i| self.c.parts[i].name.as_str());
        let (about, what, unit) = match (unknown_is_node(self.c, u), part()) {
            (Some(n), _) => (n, format!("the voltage of {n}"), "V"),
            (None, Some(p)) => (p, format!("the current of {p}"), "A"),
            _ => ("", "a voltage inside a part".to_string(), "V"),
        };
        let times = if count == 1 { "1 answer was".to_string() } else { format!("{count} answers were") };
        Some(Fault::new(0, about, format!("{title}: {times} {ROUGH}. After {NOISY} rounds {what} still moved by {} (within 0.1 % or 1 uV), so digits finer than that are not checked", crate::units::eng(moved, unit))))
    }

    fn stuck(&self, u: usize) -> Fault {
        match unknown_is_node(self.c, u) {
            Some(n) => Fault::new(0, n, format!("The voltage of {n} could not be worked out.")),
            None => {
                let part = self.ready.iter().position(|r| matches!(r, Ready::Branch(at) | Ready::Coil { at, .. } if *at == u));
                let name = part.map(|i| self.c.parts[i].name.clone()).unwrap_or_default();
                Fault::new(part.map_or(0, |i| self.c.parts[i].line), name.clone(), if name.is_empty() { "The circuit could not be worked out.".to_string() } else { format!("The current of {name} could not be worked out.") })
            }
        }
    }

    /// The point where everything rests, with every switch where that point puts it.
    fn rest(&mut self) -> Result<(), Fault> {
        for _ in 0..20 {
            self.rest_as_is()?;
            if self.switch == self.switch_new {
                self.keep_rough();
                return Ok(());
            }
            self.switch.clone_from(&self.switch_new);
        }
        let name = self.c.parts.iter().find(|p| matches!(p.kind, Kind::S { .. } | Kind::W { .. })).map(|p| p.name.clone()).unwrap_or_default();
        Err(Fault::new(0, name.clone(), format!("{name} opens and closes without end, so there is no point of rest.")))
    }

    /// By three ways, each slower and surer than the one before.
    fn rest_as_is(&mut self) -> Result<(), Fault> {
        let start = self.x.clone();
        // A formula that jumps needs some rounds more until its steps are small enough.
        let most = if self.c.parts.iter().any(|p| matches!(p.kind, Kind::Bv(_) | Kind::Bi(_))) { 400 } else { 100 };
        let Err(first) = self.settle(Mode::Still, most) else { return Ok(()) };
        let reset = |s: &mut Self| {
            s.x.clone_from(&start);
            s.fresh = true;
        };
        // A conductance from every node to ground, taken away bit by bit.
        // Where one step is too long, a shorter one is tried from the last that went well.
        reset(self);
        if self.let_go(false) {
            return Ok(());
        }
        // Every source turned up from zero.
        reset(self);
        (self.ramp, self.x) = (0., vec![0.; self.size + 1]);
        let mut step = 0.05f64;
        let mut at = 0f64;
        let mut good = (self.x.clone(), self.old.clone());
        while at < 1. && step > 1e-5 {
            self.ramp = (at + step).min(1.);
            if self.settle(Mode::Still, 60).is_ok() {
                at = self.ramp;
                good = (self.x.clone(), self.old.clone());
                step *= 1.8;
            } else {
                (self.x, self.old) = (good.0.clone(), good.1.clone());
                step /= 4.;
            }
        }
        self.ramp = 1.;
        if at >= 1. {
            return Ok(());
        }
        // Each node held near where it was, and let go step by step: as a circuit finds its rest in time.
        reset(self);
        if self.let_go(true) {
            return Ok(());
        }
        reset(self);
        Err(Fault { message: format!("{} The circuit has no point of rest that could be found. Look for a wrong value or a wrong model there.", first.message), ..first })
    }

    /// A conductance from every node, taken away bit by bit: to ground, or to where the node was one step before. True when the
    /// circuit rests without it.
    fn let_go(&mut self, follow: bool) -> bool {
        let (mut by, mut last, mut tries) = (10f64, if follow { 1. } else { 1e-2 }, 0);
        self.anchor = if follow { vec![0.; self.size + 1] } else { vec![] };
        let mut good: Option<(Vec<f64>, Vec<f64>)> = None;
        self.shunt = last;
        let mut ok = false;
        while tries < 150 {
            tries += 1;
            if self.settle(Mode::Still, 60).is_ok() {
                good = Some((self.x.clone(), self.old.clone()));
                if follow {
                    self.anchor.clone_from(&self.x);
                }
                last = self.shunt;
                if last <= 1e-12 {
                    ok = true;
                    break;
                }
                self.shunt = last / by;
                by = (by * 1.5).min(10.);
                continue;
            }
            match &good {
                // The largest conductance is too small already: a larger one to begin with.
                None if last < 1e3 => {
                    (last, self.fresh) = (last * 100., true);
                    self.shunt = last;
                    self.x.fill(0.);
                }
                None => break,
                Some((x, old)) => {
                    (self.x, self.old) = (x.clone(), old.clone());
                    by = by.sqrt();
                    if by < 1.02 {
                        break;
                    }
                    self.shunt = last / by;
                }
            }
        }
        self.shunt = 0.;
        self.anchor.clear();
        ok && self.settle(Mode::Still, 100).is_ok()
    }

    fn names(&self) -> Vec<Series> {
        let one = |name: String, unit, inner| Series { name, unit, values: vec![], imag: vec![], inner };
        let mut out: Vec<Series> = self.c.nodes.iter().enumerate().skip(1).map(|(i, n)| one(format!("V({n})"), "V", self.c.inner.contains(&i))).collect();
        for p in &self.c.parts {
            match p.kind {
                Kind::K(..) => {}
                Kind::Q { .. } => out.extend(["Ic", "Ib", "Ie"].map(|w| one(format!("{w}({})", p.name), "A", p.inner))),
                Kind::M { .. } | Kind::Vd { .. } | Kind::J { .. } => out.extend(["Id", "Ig", "Is"].map(|w| one(format!("{w}({})", p.name), "A", p.inner))),
                _ => out.push(one(format!("I({})", p.name), "A", p.inner)),
            }
        }
        out
    }

    fn keep(&self, out: &mut [Series]) {
        let mut it = out.iter_mut();
        for u in 1..self.c.nodes.len() {
            if let Some(s) = it.next() {
                s.values.push(self.x[u]);
            }
        }
        for (p, i) in self.c.parts.iter().zip(&self.current) {
            let n = match p.kind {
                Kind::K(..) => 0,
                Kind::Q { .. } | Kind::M { .. } | Kind::Vd { .. } | Kind::J { .. } => 3,
                _ => 1,
            };
            for v in &i[..n] {
                if let Some(s) = it.next() {
                    s.values.push(*v);
                }
            }
        }
    }

    fn op_plot(&mut self) -> Result<Plot, Fault> {
        self.rest()?;
        let mut series = self.names();
        self.keep(&mut series);
        Ok(Plot { title: "Operating point", axis: String::new(), axis_unit: "", log: false, x: vec![0.], series, curve: 1, outer: None })
    }

    fn turn(&mut self, what: &str, v: f64) -> Result<(), Fault> {
        if what.eq_ignore_ascii_case("temp") {
            let x = self.x.clone();
            self.temp_c = v;
            self.prepare();
            self.x = x;
            return Ok(());
        }
        match self.c.parts.iter().position(|p| p.name.eq_ignore_ascii_case(what) && matches!(p.kind, Kind::V(_) | Kind::I(_))) {
            Some(i) => {
                self.dc[i] = v;
                Ok(())
            }
            None => Err(Fault::new(0, what, format!("the sweep turns {what}, which is not a source in this circuit"))),
        }
    }

    fn dc(&mut self, sweeps: &[Sweep], stop: &AtomicBool) -> Result<Plot, Fault> {
        let first = &sweeps[0];
        let mut series = self.names();
        let mut x = vec![];
        let outer: Vec<Option<(&str, f64)>> = match sweeps.get(1) {
            Some(s) => s.values.iter().map(|v| Some((s.what.as_str(), *v))).collect(),
            None => vec![None],
        };
        for o in outer {
            if let Some((what, v)) = o {
                self.turn(what, v)?;
            }
            for v in &first.values {
                if stop.load(Ordering::Relaxed) {
                    return Err(Fault::new(0, "", "stopped"));
                }
                self.turn(&first.what, *v)?;
                self.rest()?;
                x.push(*v);
                self.keep(&mut series);
            }
        }
        let unit = if first.what.to_ascii_lowercase().starts_with('i') { "A" } else if first.what.eq_ignore_ascii_case("temp") { "°C" } else { "V" };
        Ok(Plot { title: "DC sweep", axis: first.what.clone(), axis_unit: unit, log: false, x, series, curve: first.values.len(), outer: sweeps.get(1).map(|s| (s.what.clone(), s.values.clone())) })
    }

    fn ac(&mut self, scale: &Scale, points: usize, from: f64, to: f64, stop: &AtomicBool) -> Result<Plot, Fault> {
        self.rest()?;
        let (mut g, mut b) = (Matrix::new(self.size), vec![0.; self.size]);
        let (_, caps) = self.load(&mut g, &mut b, Mode::Small)?;
        let mut flat = vec![];
        g.each(|r, c, v| flat.push((r, c, v)));
        let mut drive = vec![C64::real(0.); self.size];
        let mut any = false;
        for (p, r) in self.c.parts.iter().zip(&self.ready) {
            let (Kind::V(s) | Kind::I(s)) = &p.kind else { continue };
            let e = C64::polar(s.ac.0, s.ac.1);
            any |= s.ac.0 != 0.;
            if let Ready::Branch(at) = r {
                drive[at - 1] = drive[at - 1] + e;
            } else {
                for (u, sign) in [(p.nodes[0], -1.), (p.nodes[1], 1.)] {
                    if u > 0 {
                        drive[u - 1] = drive[u - 1] + e * C64::real(sign);
                    }
                }
            }
        }
        if !any {
            return Err(Fault::new(0, "", "No source has a small signal, so every answer would be zero. Give the input source an AC value of 1."));
        }
        let decades = (to / from).log10();
        let count = match scale {
            Scale::Decade => (decades * points as f64).round() as usize + 1,
            Scale::Octave => (decades / std::f64::consts::LOG10_2 * points as f64).round() as usize + 1,
            Scale::Linear => points,
        }
        .clamp(1, MOST_POINTS);
        let mut series: Vec<Series> = self.names().into_iter().filter(|s| s.unit == "V").collect();
        let shown: Vec<(usize, &str)> = self.c.parts.iter().enumerate().filter(|(_, p)| matches!(p.kind, Kind::R(_) | Kind::C { .. } | Kind::L { .. } | Kind::V(_))).map(|(i, p)| (i, p.name.as_str())).collect();
        series.extend(shown.iter().map(|(i, n)| Series { name: format!("I({n})"), unit: "A", values: vec![], imag: vec![], inner: self.c.parts[*i].inner }));
        let mut x = vec![];
        let mut m = Matrix::<C64>::new(self.size);
        for k in 0..count {
            if stop.load(Ordering::Relaxed) {
                return Err(Fault::new(0, "", "stopped"));
            }
            let part = if count > 1 { k as f64 / (count - 1) as f64 } else { 0. };
            let f = if *scale == Scale::Linear { from + (to - from) * part } else { from * (to / from).powf(part) };
            let w = std::f64::consts::TAU * f;
            m.clear();
            for &(r, c, v) in &flat {
                m.add(r, c, C64::real(v));
            }
            for &(r, c, v) in &caps {
                m.add(r, c, C64 { re: 0., im: w * v });
            }
            let mut v = drive.clone();
            m.solve(&mut v).map_err(|s| self.stuck(s.unknown + 1))?;
            x.push(f);
            let at = |u: usize| if u > 0 { v[u - 1] } else { C64::real(0.) };
            let nodes = self.c.nodes.len() - 1;
            for (u, s) in series[..nodes].iter_mut().enumerate() {
                s.values.push(v[u].re);
                s.imag.push(v[u].im);
            }
            for ((i, _), s) in shown.iter().zip(&mut series[nodes..]) {
                let p = &self.c.parts[*i];
                let across = at(p.nodes[0]) - at(p.nodes[1]);
                let c = match (&p.kind, &self.ready[*i]) {
                    (Kind::R(r), _) => across / C64::real(r.at(self.temp_c)),
                    (Kind::C { c, .. }, _) => across * C64 { re: 0., im: w * c },
                    (_, Ready::Branch(at) | Ready::Coil { at, .. }) => v[at - 1],
                    _ => C64::real(0.),
                };
                s.values.push(c.re);
                s.imag.push(c.im);
            }
        }
        Ok(Plot { title: "AC", axis: "Frequency".into(), axis_unit: "Hz", log: *scale != Scale::Linear, x, series, curve: count, outer: None })
    }

    /// The largest step that keeps the error of every charge small, from how the last charges bend.
    fn next_step(&self, h: &[f64; 3], order: usize, known: usize) -> f64 {
        let mut best = f64::INFINITY;
        if known < order + 1 {
            return best;
        }
        for s in 0..self.q[0].len() {
            let q: Vec<f64> = (0..=order + 1).map(|k| self.q[k][s]).collect();
            // Divided differences over the steps as they were.
            let mut d = q.clone();
            for level in 1..=order + 1 {
                for k in 0..=order + 1 - level {
                    let span: f64 = h[k..k + level].iter().sum();
                    d[k] = (d[k] - d[k + 1]) / span;
                }
            }
            let i = self.i[0][s].abs().max(self.i[1][s].abs());
            let most = q[0].abs().max(q[1].abs());
            let tol = (STEP_REL * i + AMP).max(STEP_REL * most.max(CHARGE_TOL) / h[0]);
            let bend = d[0].abs() * if order == 1 { 1. } else { 0.5 };
            let step = if order == 1 { tol / bend.max(1e-300) } else { (tol / bend.max(1e-300)).sqrt() };
            best = best.min(step);
        }
        best
    }

    /// The largest step from `from` on in which every formula of `time` is a straight line, near enough. A charge shows by how
    /// it bends that a step was too long; a formula into a resistor has no charge, and a sine of 1 kHz in steps of 2.5 ms read
    /// as 200 Hz. So each is worked out between the two points as well, at uneven places, that no wave fits all of them.
    /// `timed` has each such part with the lowest and the highest that it was. A step of `least` is a jump, and is taken.
    fn straight(&self, was: &[f64], (from, h): (f64, f64), end: f64, least: f64, timed: &mut [(usize, f64, f64)]) -> f64 {
        let looks = (h / (end * SEEN)).ceil().clamp(4., 2000.) as usize;
        let mut room = f64::INFINITY;
        for (i, low, high) in timed {
            let (Kind::Bv(f) | Kind::Bi(f)) = &self.c.parts[*i].kind else { continue };
            let at: Vec<(usize, usize)> = f.inputs.iter().map(|x| match x {
                Input::Volt(a, b) => (*a, *b),
                Input::Cur(k) => (match self.ready[*k] { Ready::Branch(at) | Ready::Coil { at, .. } => at, _ => 0 }, 0),
            }).collect();
            let value = |part: f64| {
                let vars: Vec<f64> = at.iter().map(|(a, b)| {
                    let (u, v) = (was[*a] - was[*b], self.x[*a] - self.x[*b]);
                    u + (v - u) * part
                }).collect();
                eval(&f.expr, &Inputs { vars: &vars, seed: None, time: from + h * part, temp_c: self.temp_c }).map_or(f64::NAN, |s| s.v)
            };
            let (a, b) = (value(0.), value(1.));
            let mut off = 0f64;
            for k in 0..=looks + 1 {
                let part = if k == 0 { 0. } else if k > looks { 1. } else { (k as f64 - 0.5 + 0.3 * (2.4 * k as f64).sin()) / looks as f64 };
                let v = value(part);
                if v.is_finite() {
                    (*low, *high) = (f64::min(*low, v), f64::max(*high, v));
                }
                let away = (v - (a + (b - a) * part)).abs();
                off = off.max(if away.is_finite() { away } else { f64::INFINITY });
            }
            let most = (BENT * (*high - *low)).max(1e-9 * f64::max(high.abs(), low.abs())).max(1e-15);
            if off > most {
                room = room.min(h * (most / off).sqrt());
            }
        }
        if h <= least { f64::INFINITY } else { room }
    }

    /// `step` is the longest step that `.tran` allows, and the step of its printout; 0 for one that it does not give.
    #[allow(clippy::too_many_lines)]
    fn tran(&mut self, end: f64, start: f64, (step, shown): (f64, f64), from_rest: bool, cancel: &AtomicBool) -> Result<Plot, Fault> {
        let mut corners = vec![end];
        let mut widest = if step > 0. { step.min(end / 50.) } else { (end - start) / 400. };
        for p in &self.c.parts {
            if let Kind::V(s) | Kind::I(s) = &p.kind {
                if !s.wave.corners(end, &mut corners) {
                    return Err(Fault::new(p.line, &p.name, format!("Not checked: {} bends more often in this run than is worked out ({MOST_CORNERS} corners for all sources, four for each period of a pulse), so the run was not made. Stop it earlier", p.name)));
                }
                // A wave needs points to look like one.
                match s.wave {
                    Wave::Sin([_, _, f, ..]) | Wave::Sffm([_, _, f, ..]) if f > 0. => widest = widest.min(1. / (40. * f)),
                    _ => {}
                }
            }
        }
        let mut timed: Vec<(usize, f64, f64)> = self.c.parts.iter().enumerate().filter(|(_, p)| matches!(&p.kind, Kind::Bv(f) | Kind::Bi(f) if f.expr.reads_time())).map(|(i, _)| (i, f64::INFINITY, f64::NEG_INFINITY)).collect();
        // For these the step of the printout is a longest step too, as in ngspice, unless it makes more points than a run may
        // have: `.tran 1u 3` is written for LTspice, which does not step by it. The look between the points holds for both.
        if !timed.is_empty() && shown > 0. && end / shown < MOST_POINTS as f64 / 2. {
            widest = widest.min(shown);
        }
        // Where a formula holds `time` against a number it may jump, for less long than the looks between points are apart.
        for (i, ..) in &timed {
            if let Kind::Bv(f) | Kind::Bi(f) = &self.c.parts[*i].kind {
                corners.extend(f.expr.moments());
            }
        }
        if self.c.startup {
            corners.push(TURNED_ON.min(end));
        }
        corners.retain(|t| *t > 0. && *t <= end);
        corners.sort_by(f64::total_cmp);
        corners.dedup_by(|a, b| (*a - *b).abs() <= end * 1e-12);
        // The sources as they are at the start, not their DC value.
        let dc = self.dc.clone();
        for (i, p) in self.c.parts.iter().enumerate() {
            if let Kind::V(s) | Kind::I(s) = &p.kind {
                self.dc[i] = s.wave.at(0.).unwrap_or(dc[i]);
            }
        }
        if from_rest {
            for &(u, v) in &self.c.start_at {
                self.x[u] = v;
            }
            for (p, r) in self.c.parts.iter().zip(&self.ready) {
                match (&p.kind, r) {
                    (Kind::C { c, ic }, Ready::Cap { slot }) => self.q[0][*slot] = c * ic.unwrap_or(self.x[p.nodes[0]] - self.x[p.nodes[1]]),
                    (Kind::L { ic, .. }, Ready::Coil { at, .. }) => self.x[*at] = ic.unwrap_or(0.),
                    _ => {}
                }
            }
            // The flux of a coil is also what its neighbours send through it, so every current is set first.
            for r in &self.ready {
                if let Ready::Coil { at, slot, l, with } = r {
                    self.q[0][*slot] = l * self.x[*at] + with.iter().map(|(k, m)| m * self.x[*k]).sum::<f64>();
                }
            }
        } else {
            self.held = self.c.start_at.clone();
            self.turned_on = if self.c.startup { 0. } else { 1. };
            let out = self.rest();
            self.held.clear();
            out?;
            self.gate.clone_from(&self.gate_new);
            self.switch.clone_from(&self.switch_new);
        }
        self.dc = dc;
        for k in 1..4 {
            self.q[k] = self.q[0].clone();
        }
        self.i = std::array::from_fn(|_| vec![0.; self.q[0].len()]);
        let (mut series, mut x) = (self.names(), vec![]);
        if start <= 0. && !from_rest {
            x.push(0.);
            self.keep(&mut series);
        }
        let least = end * 1e-14;
        let mut t = 0.;
        // The steps right after a start or a corner have no past to be judged by, so they are far shorter than
        // anything the run can show, and grow from there.
        let first = widest * FIRST_STEP;
        let mut h = first.min(corners[0] / 10.).max(least * 10.);
        let mut steps = [h; 3];
        let (mut order, mut known, mut next) = (1, 0, 0);
        let mut count = 0usize;
        while t < end - least {
            if cancel.load(Ordering::Relaxed) {
                return Err(Fault::new(0, "", "stopped"));
            }
            h = h.min(widest);
            while next < corners.len() && corners[next] <= t + least {
                next += 1;
            }
            let corner = corners.get(next).copied().unwrap_or(end);
            let mut hit = false;
            if t + h >= corner - least {
                h = corner - t;
                hit = true;
            } else if t + 2. * h > corner {
                // Two equal steps instead of a long one and a sliver.
                h = (corner - t) / 2.;
            }
            let before = (self.x.clone(), self.old.clone());
            let mode = if order == 1 { Mode::Time { a: 1. / h, keep: 0. } } else { Mode::Time { a: 2. / h, keep: 1. } };
            self.q.rotate_right(1);
            self.i.rotate_right(1);
            self.time = if hit { corner } else { t + h };
            if self.c.startup {
                self.turned_on = (self.time / TURNED_ON).min(1.);
            }
            let solved = self.settle(mode, if count == 0 { 200 } else { 50 });
            let mut trial = steps;
            trial.rotate_right(1);
            trial[0] = h;
            let room = if solved.is_ok() { self.next_step(&trial, order, known) } else { 0. };
            let failed = solved.is_err();
            // A switch moved: come close to the moment at which it did.
            let flips = !failed && self.switch != self.switch_new;
            let room = if flips && h > widest / 200. { room.min(h / 4.) } else { room };
            let room = if failed || timed.is_empty() { room } else { room.min(self.straight(&before.0, (t, h), end, widest * JUMP, &mut timed)) };
            if failed || room < 0.8 * h && h > least * 100. {
                self.q.rotate_left(1);
                self.i.rotate_left(1);
                (self.x, self.old) = before;
                self.switch_new.clone_from(&self.switch);
                h = if failed { h / 8. } else { (room * 0.9).max(h / 10.) };
                if failed {
                    order = 1;
                }
                if h < least {
                    let f = solved.err().unwrap_or_else(|| Fault::new(0, "", ""));
                    return Err(Fault { message: format!("The run stopped at {}. {} A value there changes too suddenly: give the source a rise time, or a switch some resistance.", crate::units::eng(t, "s"), f.message), ..f });
                }
                continue;
            }
            self.keep_rough();
            steps = trial;
            t = self.time;
            known = (known + 1).min(3);
            count += 1;
            self.gate.clone_from(&self.gate_new);
            self.switch.clone_from(&self.switch_new);
            if t >= start - least {
                x.push(t);
                self.keep(&mut series);
            }
            if x.len() > MOST_POINTS {
                return Err(Fault::new(0, "", "The run has more than two million points. Stop it earlier."));
            }
            if hit || flips {
                // After a corner the past says nothing about what comes.
                order = 1;
                known = 0;
                let ahead = corners.iter().find(|c| **c > t + least).map_or(end - t, |c| c - t);
                h = first.min(ahead / 10.).max(least * 10.);
            } else {
                order = 2;
                h = (room * 0.9).min(2. * h);
            }
        }
        Ok(Plot { title: "Transient", axis: "Time".into(), axis_unit: "s", log: false, curve: x.len(), x, series, outer: None })
    }
}

/// The current of a channel from drain to source, in either direction. Returns it with the threshold.
fn channel(m: &MosAt, p: &mut Pass, sg: f64, [d, g, s, b]: [usize; 4], [gs, ds, bs]: [f64; 3]) -> (f64, f64) {
    if ds >= 0. {
        let k = m.channel(gs, ds, bs);
        p.current(d, s, sg * k.id.v, &[(g, s, k.id.d[0], sg * gs), (d, s, k.id.d[1] + GMIN, sg * ds), (b, s, k.id.d[2], sg * bs)]);
        (sg * k.id.v, k.von)
    } else {
        let k = m.channel(gs - ds, -ds, bs - ds);
        p.current(s, d, sg * k.id.v, &[(g, d, k.id.d[0], sg * (gs - ds)), (s, d, k.id.d[1] + GMIN, -sg * ds), (b, d, k.id.d[2], sg * (bs - ds))]);
        (-sg * k.id.v, k.von)
    }
}

/// Conductance of a switch, and its slope along what opens it: a voltage, or a current.
fn switch(m: &Switch, volts: bool, u: f64, was: bool, now: &mut bool) -> (f64, f64) {
    // PSpice's, on at one value and off at another. Off may be the higher of the two.
    let (on, off) = if volts { (m.von, m.voff) } else { (m.ion, m.ioff) };
    if let (Some(on), Some(off)) = (given(on), given(off)) {
        return m.smooth(u, (on + off) / 2., (on - off) / 2.);
    }
    let (at, half) = if volts { (m.vt, m.vh) } else { (m.it, m.ih) };
    if half > 0. {
        *now = if u > at + half { true } else if u < at - half { false } else { was };
        // Within one step it stays as it was, or the solver would chase its own switch.
        return (1. / if was { m.ron } else { m.roff }, 0.);
    }
    // Between off and on the resistance slides, or the solver would have nothing to hold on to.
    m.smooth(u, at, if half < 0. { -half } else { 1e-3 * (1. + at.abs()) })
}

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;
