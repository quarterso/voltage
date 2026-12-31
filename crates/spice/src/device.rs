//! Device equations: diode, bipolar, MOSFET, JFET and switches. No matrix code here.
//! Every function works in the "N type" frame; the caller flips signs for PNP and P-channel parts.

use crate::num::{BOLTZMANN, CHARGE, Dual};
use std::collections::HashMap;

/// 27 C, the temperature SPICE measures models at.
pub(crate) const TNOM: f64 = 300.15;
pub(crate) const ZERO_C: f64 = 273.15;

pub(crate) fn thermal_voltage(kelvin: f64) -> f64 {
    BOLTZMANN * kelvin / CHARGE
}

/// The `name=value` pairs of one `.model` line.
pub(crate) type Params = HashMap<String, f64>;

/// Builds a model struct from its parameters. Each line is: field, SPICE name, default.
macro_rules! model {
    ($(#[$doc:meta])* $name:ident { $($field:ident = $default:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug)]
        pub(crate) struct $name { $(pub $field: f64),* }
        impl $name {
            pub fn from_params(p: &Params) -> Self {
                $(let $field = p.get(stringify!($field)).copied().unwrap_or($default);)*
                $name { $($field),* }
            }
            pub const NAMES: &'static [&'static str] = &[$(stringify!($field)),*];
        }
    };
}

/// Marks a parameter that was not given.
pub(crate) const UNSET: f64 = f64::NEG_INFINITY;
pub(crate) fn given(v: f64) -> Option<f64> {
    (v != UNSET).then_some(v)
}

model!(Diode {
    is = 1e-14, rs = 0.0, n = 1.0, tt = 0.0, cjo = 0.0, vj = 1.0, m = 0.5, eg = 1.11, xti = 3.0,
    kf = 0.0, af = 1.0, fc = 0.5, bv = UNSET, ibv = 1e-3, nbv = UNSET, isr = 0.0, nr = 2.0, ikf = UNSET,
    tnom = 27.0,
    // PSpice's second breakdown, and how the series resistance, the breakdown and the knee go with the temperature.
    ibvl = 0.0, nbvl = 1.0, trs1 = 0.0, trs2 = 0.0, tbv1 = 0.0, tbv2 = 0.0, tikf = 0.0,
    // The LTspice straight-line diode. Giving any of these selects it.
    ron = UNSET, roff = UNSET, vfwd = UNSET, vrev = UNSET, rrev = UNSET,
});

model!(Bjt {
    is = 1e-16, bf = 100.0, nf = 1.0, vaf = UNSET, ikf = UNSET, ise = 0.0, ne = 1.5,
    br = 1.0, nr = 1.0, var = UNSET, ikr = UNSET, isc = 0.0, nc = 2.0,
    rb = 0.0, irb = UNSET, rbm = UNSET, re = 0.0, rc = 0.0,
    cje = 0.0, vje = 0.75, mje = 0.33, tf = 0.0, xtf = 0.0, vtf = UNSET, itf = 0.0,
    cjc = 0.0, vjc = 0.75, mjc = 0.33, xcjc = 1.0, tr = 0.0, cjs = 0.0, vjs = 0.75, mjs = 0.0,
    xtb = 0.0, eg = 1.11, xti = 3.0, kf = 0.0, af = 1.0, fc = 0.5, tnom = 27.0,
    // How steeply the gain falls at high current, and the resistances over the temperature.
    nk = 0.5, trb1 = 0.0, trb2 = 0.0, trm1 = 0.0, trm2 = 0.0, trc1 = 0.0, trc2 = 0.0, tre1 = 0.0, tre2 = 0.0,
});

model!(Mos {
    vto = UNSET, kp = UNSET, gamma = UNSET, phi = UNSET, lambda = 0.0, rd = 0.0, rs = 0.0,
    cbd = UNSET, cbs = UNSET, is = 1e-14, pb = 0.8, cgso = 0.0, cgdo = 0.0, cgbo = 0.0, rsh = 0.0,
    cj = UNSET, mj = 0.5, cjsw = 0.0, mjsw = 0.5, js = 0.0, tox = UNSET, nsub = UNSET, nss = 0.0,
    tpg = 1.0, ld = 0.0, uo = 600.0, kf = 0.0, af = 1.0, fc = 0.5, tnom = 27.0, w = 100e-6, l = 100e-6,
});

model!(Vdmos {
    vto = 0.0, kp = 1.0, lambda = 0.0, rd = 0.0, rs = 0.0, rg = 0.0, rds = UNSET, rb = 0.0, mtriode = 1.0,
    ksubthres = 0.1, cgdmax = 0.0, cgdmin = 0.0, a = 1.0, cgs = 0.0, cjo = 0.0, vj = 0.8, m = 0.5, fc = 0.5,
    is = 1e-14, n = 1.0, tt = 0.0, bv = UNSET, ibv = 1e-10, nbv = UNSET, eg = 1.11, xti = 3.0, tnom = 27.0,
    vtotc = 0.0, bex = -1.5,
});

model!(Jfet {
    vto = -2.0, beta = 1e-4, lambda = 0.0, rd = 0.0, rs = 0.0, cgs = 0.0, cgd = 0.0, pb = 1.0, m = 0.5,
    is = 1e-14, n = 1.0, b = 1.0, kf = 0.0, af = 1.0, fc = 0.5, tnom = 27.0,
    isr = 0.0, nr = 2.0, xti = 0.0, vtotc = 0.0, betatce = 0.0,
});

model!(Switch {
    ron = 1.0, roff = 1e12, vt = 0.0, vh = 0.0, it = 0.0, ih = 0.0,
    // PSpice's: closed at the first and open at the second, and the resistance slides between them.
    von = UNSET, voff = UNSET, ion = UNSET, ioff = UNSET,
});

/// The other names that programs have for a parameter: PSpice writes `VA` for the Early voltage, others `CJ0` with a zero.
/// `part` is the letter that the part begins with.
pub(crate) fn plain_key(part: char, key: &str) -> &str {
    match (part, key) {
        ('d' | 'm', "cj0") => "cjo",
        ('d', "ik") => "ikf",
        ('d' | 'j', "vjo") => if part == 'd' { "vj" } else { "pb" },
        ('q', "va") => "vaf",
        ('q', "vb") => "var",
        ('q', "ik") => "ikf",
        ('q', "pe") => "vje",
        ('q', "me") => "mje",
        ('q', "pc") => "vjc",
        ('q', "mc") => "mjc",
        ('q', "ps") => "vjs",
        ('q', "ms") => "mjs",
        ('q', "ccs") => "cjs",
        ('q', "nkf") => "nk",
        ('m' | 'j', "vt0") => "vto",
        ('m', "u0") => "uo",
        (_, "t_measured") => "tnom",
        (_, k) => k,
    }
}

/// A parameter that is read by no equation here, and that changes nothing in this model: it is 0, or it belongs to an effect
/// that the model leaves off.
pub(crate) fn says_no_more(part: char, key: &str, p: &Params) -> bool {
    let off = |k: &str| p.get(k).is_none_or(|v| *v == 0.0);
    p.get(key) == Some(&0.0)
        || part == 'q' && matches!(key, "vo" | "gamma" | "qco" | "cn" | "d" | "vg" | "quasimod" | "trco1") && off("rco")
        || part == 'q' && key == "ns" && off("iss")
        || part == 'j' && key == "vk" && off("alpha")
}

/// How a junction's built-in voltage and capacitance move with temperature. Returns both at `t`.
fn junction_at(vj: f64, cj: f64, m: f64, tnom: f64, t: f64) -> (f64, f64) {
    let band = |t: f64| 1.16 - 7.02e-4 * t * t / (t + 1108.0);
    let shift = |t: f64| {
        let vt = thermal_voltage(t);
        let arg = -band(t) / (2.0 * vt) + 1.115_087_7 / (2.0 * thermal_voltage(TNOM));
        -2.0 * vt * (1.5 * (t / TNOM).ln() + arg)
    };
    let v0 = (vj - shift(tnom)) / (tnom / TNOM);
    let c0 = cj / (1.0 + m * (4e-4 * (tnom - TNOM) - (vj - v0) / v0));
    let v = t / TNOM * v0 + shift(t);
    (v, c0 * (1.0 + m * (4e-4 * (t - TNOM) - (v - v0) / v0)))
}

/// A depletion capacitance. Above `fc*vj` it goes on as a straight line, as in SPICE.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Junction {
    pub c: f64,
    pub vj: f64,
    pub m: f64,
    pub fc: f64,
}

impl Junction {
    fn at(c: f64, vj: f64, m: f64, fc: f64, tnom: f64, t: f64) -> Junction {
        let (vj, c) = junction_at(vj, c, m, tnom, t);
        Junction { c, vj: vj.max(0.05), m: m.clamp(0.0, 0.95), fc: fc.clamp(0.0, 0.95) }
    }

    /// Charge and capacitance at `v`.
    pub fn charge(&self, v: f64) -> (f64, f64) {
        if self.c == 0.0 {
            return (0.0, 0.0);
        }
        let Junction { c, vj, m, fc } = *self;
        if v < fc * vj {
            let s = (1.0 - v / vj).powf(-m);
            (vj * c * (1.0 - s * (1.0 - v / vj)) / (1.0 - m), c * s)
        } else {
            let f1 = vj * (1.0 - (1.0 - fc).powf(1.0 - m)) / (1.0 - m);
            let f2 = (1.0 - fc).powf(1.0 + m);
            let f3 = 1.0 - fc * (1.0 + m);
            let x = fc * vj;
            (c * (f1 + (f3 * (v - x) + m / (2.0 * vj) * (v * v - x * x)) / f2), c / f2 * (f3 + m * v / vj))
        }
    }

    fn charge_dual<const N: usize>(&self, v: Dual<N>) -> Dual<N> {
        let (q, c) = self.charge(v.v);
        v.map(q, c)
    }
}

fn critical(is: f64, vte: f64) -> f64 {
    vte * (vte / (std::f64::consts::SQRT_2 * is.max(1e-300))).ln()
}

/// Keeps a junction voltage from jumping so far that `exp` explodes. Returns true when it changed `v`.
pub(crate) fn limit_junction(v: &mut f64, old: f64, vt: f64, vcrit: f64) -> bool {
    let new = *v;
    if new > vcrit && (new - old).abs() > 2.0 * vt {
        *v = if old > 0.0 {
            let arg = 1.0 + (new - old) / vt;
            if arg > 0.0 { old + vt * arg.ln() } else { vcrit }
        } else {
            vt * (new / vt).ln()
        };
        *v != new
    } else {
        false
    }
}

/// The same idea for a gate voltage near the threshold.
fn limit_gate(v: &mut f64, old: f64, vto: f64) -> bool {
    let new = *v;
    let high = (2.0 * (old - vto)).abs() + 2.0;
    let low = high / 2.0 + 2.0;
    let over = vto + 3.5;
    let change = new - old;
    *v = if old >= vto {
        if old >= over {
            if change <= 0.0 {
                if new >= over { new.max(old - low) } else { new.max(vto + 2.0) }
            } else {
                new.min(old + high)
            }
        } else if change <= 0.0 {
            new.max(vto - 0.5)
        } else {
            new.min(vto + 4.0)
        }
    } else if change <= 0.0 {
        new.max(old - high)
    } else if new <= vto + 0.5 {
        new.min(old + low)
    } else {
        vto + 0.5
    };
    *v != new
}

/// Both voltages of a channel, from its gate and its drain to its source. When the drain was the lower end, the two
/// ends change places: what is held back is then counted from the drain.
pub(crate) fn limit_channel(gs: &mut f64, ds: &mut f64, was: [f64; 2], vto: f64) -> bool {
    if was[1] >= 0.0 {
        return limit_gate(gs, was[0], vto) | limit_vds(ds, was[1]);
    }
    let (mut gd, mut sd) = (*gs - *ds, -*ds);
    let held = limit_gate(&mut gd, was[0] - was[1], vto) | limit_vds(&mut sd, -was[1]);
    if held {
        (*gs, *ds) = (gd - sd, -sd);
    }
    held
}

fn limit_vds(v: &mut f64, old: f64) -> bool {
    let new = *v;
    *v = if old >= 3.5 {
        if new > old { new.min(3.0 * old + 2.0) } else if new < 3.5 { new.max(2.0) } else { new }
    } else if new > old {
        new.min(4.0)
    } else {
        new.max(-0.5)
    };
    *v != new
}

// ---- Diode ----

/// A diode ready to use at one temperature and size.
#[derive(Clone, Debug)]
pub(crate) struct DiodeAt {
    pub vte: f64,
    pub vcrit: f64,
    /// Series conductance, 0 for none.
    pub gs: f64,
    pub kf: f64,
    pub af: f64,
    law: DiodeLaw,
    junction: Junction,
    tt: f64,
}

#[derive(Clone, Debug)]
enum DiodeLaw {
    Shockley { is: f64, isr: f64, vtr: f64, ikf: f64, breakdown: Option<Breakdown> },
    Straight { gon: f64, goff: f64, vfwd: f64, vrev: f64, grev: f64 },
}

#[derive(Clone, Debug)]
struct Breakdown {
    v: f64,
    i: f64,
    vt: f64,
    /// The second, softer one of PSpice: its current at `v`, 0 for none, and its voltage scale.
    low: (f64, f64),
}

/// How a value goes with the temperature: by degree, and by degree squared.
fn over_temperature(v: f64, by: f64, squared: f64, degrees: f64) -> f64 {
    v * (1.0 + by * degrees + squared * degrees * degrees)
}

impl Diode {
    pub fn at(&self, kelvin: f64, area: f64) -> DiodeAt {
        let vt = thermal_voltage(kelvin);
        let vte = vt * self.n;
        let tnom = self.tnom + ZERO_C;
        let ratio = kelvin / tnom;
        let junction = Junction::at(self.cjo * area, self.vj, self.m, self.fc, tnom, kelvin);
        let straight = [self.ron, self.roff, self.vfwd, self.vrev, self.rrev].iter().any(|v| given(*v).is_some());
        let is = self.is * area * ((ratio - 1.0) * self.eg / vte + self.xti / self.n * ratio.ln()).exp();
        let law = if straight {
            let ron = given(self.ron).unwrap_or(1.0).max(1e-9);
            let grev = given(self.vrev).map_or(0.0, |_| 1.0 / given(self.rrev).unwrap_or(ron).max(1e-9));
            DiodeLaw::Straight {
                gon: area / ron,
                goff: area / given(self.roff).unwrap_or(1e12).max(1e-9),
                vfwd: given(self.vfwd).unwrap_or(0.0),
                vrev: given(self.vrev).unwrap_or(f64::INFINITY),
                grev: area * grev,
            }
        } else {
            let vtr = vt * self.nr;
            let isr = self.isr * area * ((ratio - 1.0) * self.eg / vtr + self.xti / self.nr * ratio.ln()).exp();
            let degrees = kelvin - tnom;
            // A breakdown at 0 V is none: some makers write BV=0 for a diode that never breaks down.
            let breakdown = given(self.bv).filter(|bv| *bv != 0.0).map(|bv| {
                let v = over_temperature(bv.abs(), self.tbv1, self.tbv2, degrees).max(1e-3);
                // With IBV below the plain leakage at BV there is nothing to fit, and SPICE starts the breakdown
                // at BV from the saturation current.
                let ibv = self.ibv.abs() * area;
                Breakdown { v, i: if ibv < is * v / vt { is } else { ibv }, vt: vt * given(self.nbv).unwrap_or(self.n), low: (self.ibvl.abs() * area, vt * self.nbvl.max(1e-3)) }
            });
            DiodeLaw::Shockley { is, isr, vtr, ikf: (given(self.ikf).unwrap_or(0.0) * area * (1.0 + self.tikf * degrees)).max(0.0), breakdown }
        };
        let vcrit = if straight { f64::INFINITY } else { critical(is, vte) };
        let rs = over_temperature(self.rs, self.trs1, self.trs2, kelvin - tnom);
        let gs = if rs > 0.0 { area / rs } else { 0.0 };
        DiodeAt { vte, vcrit, gs, kf: self.kf, af: self.af, law, junction, tt: self.tt }
    }
}

impl DiodeAt {
    /// Keeps Newton in range, in the forward direction and in breakdown.
    pub fn limit(&self, v: &mut f64, old: f64) -> bool {
        if let DiodeLaw::Shockley { breakdown: Some(b), .. } = &self.law {
            if *v < (-b.v + 10.0 * b.vt).min(0.0) {
                let mut mirror = -(*v + b.v);
                let changed = limit_junction(&mut mirror, -(old + b.v), b.vt, critical(b.i, b.vt).max(0.0));
                *v = -(mirror + b.v);
                return changed;
            }
        }
        if self.vcrit.is_finite() { limit_junction(v, old, self.vte, self.vcrit) } else { false }
    }

    /// Current and conductance.
    pub fn current(&self, v: f64) -> (f64, f64) {
        match &self.law {
            DiodeLaw::Straight { gon, goff, vfwd, vrev, grev } => {
                let (mut i, mut g) = (v * goff, *goff);
                if v > *vfwd {
                    i += (v - vfwd) * (gon - goff);
                    g = *gon;
                } else if v < -vrev {
                    i += (v + vrev) * (grev - goff);
                    g = *grev;
                }
                (i, g)
            }
            DiodeLaw::Shockley { is, isr, vtr, ikf, breakdown } => {
                let x = Dual::<1>::var(v, 0);
                let mut i = ((x / self.vte).exp() - 1.0) * *is;
                if *isr > 0.0 {
                    let y = x / self.junction.vj;
                    let width = (Dual::con(1.0) - y) * (Dual::con(1.0) - y) + 0.005;
                    let w = width.v.powf(self.junction.m / 2.0);
                    let width = width.map(w, self.junction.m / 2.0 * w / width.v);
                    i = i + ((x / *vtr).exp() - 1.0) * *isr * width;
                }
                // ngspice bends the sum of both currents at the knee, not the first one alone.
                if *ikf > 0.0 && i.v > 1e-18 {
                    i = i / ((i / *ikf).sqrt() + 1.0);
                }
                if let Some(b) = breakdown {
                    i = i - ((-x - b.v) / b.vt).exp() * b.i;
                    if b.low.0 > 0.0 {
                        i = i - ((-x - b.v) / b.low.1).exp() * b.low.0;
                    }
                }
                (i.v, i.d[0])
            }
        }
    }

    /// Stored charge and capacitance.
    pub fn charge(&self, v: f64) -> (f64, f64) {
        let (q, c) = self.junction.charge(v);
        if self.tt == 0.0 {
            return (q, c);
        }
        let (i, g) = self.current(v);
        (q + self.tt * i, c + self.tt * g)
    }

    pub fn has_charge(&self) -> bool {
        self.tt != 0.0 || self.junction.c != 0.0
    }
}

// ---- Bipolar transistor, Gummel-Poon ----

#[derive(Clone, Debug)]
pub(crate) struct BjtAt {
    pub vt: f64,
    pub vcrit: f64,
    pub grc: f64,
    pub gre: f64,
    pub bf: f64,
    pub kf: f64,
    pub af: f64,
    is: f64,
    vtf: f64,
    vtr: f64,
    br: f64,
    ise: f64,
    vtne: f64,
    isc: f64,
    vtnc: f64,
    inv_vaf: f64,
    inv_var: f64,
    inv_ikf: f64,
    inv_ikr: f64,
    nk: f64,
    rb: f64,
    rbm: f64,
    irb: f64,
    je: Junction,
    jc: Junction,
    jx: Junction,
    pub js: Junction,
    tf: f64,
    xtf: f64,
    inv_vtf: f64,
    itf: f64,
    tr: f64,
}

/// Currents into the inner base and collector, and charges, with slopes along (vbe, vbc).
pub(crate) struct BjtPoint {
    pub ic: Dual<2>,
    pub ib: Dual<2>,
    pub qbe: Dual<2>,
    pub qbc: Dual<2>,
    /// Base resistance now, 0 for none.
    pub rb: f64,
    /// How much of the ideal forward current is left. Below one in saturation.
    pub forward: f64,
}

impl Bjt {
    pub fn at(&self, kelvin: f64, area: f64) -> BjtAt {
        let vt = thermal_voltage(kelvin);
        let tnom = self.tnom + ZERO_C;
        let ratio = kelvin / tnom;
        let grow = (ratio - 1.0) * self.eg / vt + self.xti * ratio.ln();
        let beta = ratio.powf(self.xtb);
        let inv = |v: f64| given(v).filter(|v| *v != 0.0).map_or(0.0, |v| 1.0 / v);
        let is = self.is * area * grow.exp();
        let jc = Junction::at(self.cjc * area, self.vjc, self.mjc, self.fc, tnom, kelvin);
        let degrees = kelvin - tnom;
        let rb = over_temperature(self.rb, self.trb1, self.trb2, degrees).max(0.0);
        let rbm = given(self.rbm).map_or(rb, |r| over_temperature(r, self.trm1, self.trm2, degrees).max(0.0));
        let rc = over_temperature(self.rc, self.trc1, self.trc2, degrees);
        let re = over_temperature(self.re, self.tre1, self.tre2, degrees);
        BjtAt {
            vt,
            vcrit: critical(is, vt),
            grc: if rc > 0.0 { area / rc } else { 0.0 },
            gre: if re > 0.0 { area / re } else { 0.0 },
            bf: self.bf * beta,
            kf: self.kf,
            af: self.af,
            is,
            vtf: vt * self.nf,
            vtr: vt * self.nr,
            br: self.br * beta,
            ise: self.ise * area * (grow / self.ne).exp() / beta,
            vtne: vt * self.ne,
            isc: self.isc * area * (grow / self.nc).exp() / beta,
            vtnc: vt * self.nc,
            inv_vaf: inv(self.vaf),
            inv_var: inv(self.var),
            inv_ikf: inv(self.ikf) / area,
            inv_ikr: inv(self.ikr) / area,
            nk: self.nk,
            rb: rb / area,
            rbm: rbm / area,
            irb: given(self.irb).unwrap_or(0.0) * area,
            je: Junction::at(self.cje * area, self.vje, self.mje, self.fc, tnom, kelvin),
            jc: Junction { c: jc.c * self.xcjc, ..jc },
            jx: Junction { c: jc.c * (1.0 - self.xcjc), ..jc },
            js: Junction { fc: 0.0, ..Junction::at(self.cjs * area, self.vjs, self.mjs, 0.0, tnom, kelvin) },
            tf: self.tf,
            xtf: self.xtf,
            inv_vtf: inv(self.vtf) / 1.44,
            itf: self.itf * area,
            tr: self.tr,
        }
    }
}

impl BjtAt {
    pub fn point(&self, vbe: f64, vbc: f64) -> BjtPoint {
        let (be, bc) = (Dual::<2>::var(vbe, 0), Dual::<2>::var(vbc, 1));
        let ifwd = ((be / self.vtf).exp() - 1.0) * self.is;
        let irev = ((bc / self.vtr).exp() - 1.0) * self.is;
        let leak = |v: Dual<2>, i: f64, vt: f64| if i == 0.0 { Dual::con(0.0) } else { ((v / vt).exp() - 1.0) * i };
        let ile = leak(be, self.ise, self.vtne);
        let ilc = leak(bc, self.isc, self.vtnc);
        // Base charge: Early effect in q1, high current in q2.
        let den = Dual::con(1.0) - bc * self.inv_vaf - be * self.inv_var;
        // Beyond the Early voltage the formula turns over. Hold it at a small positive value.
        let den = if den.v < 1e-4 { Dual::con(1e-4) } else { den };
        let q1 = Dual::con(1.0) / den;
        let q2 = ifwd * self.inv_ikf + irev * self.inv_ikr;
        let qb = if q2.v == 0.0 && self.inv_ikf == 0.0 && self.inv_ikr == 0.0 {
            q1
        } else {
            let under = q2 * 4.0 + 1.0;
            // NK is one half in every SPICE unless the maker says otherwise.
            let root = if self.nk == 0.5 || under.v <= 0.0 { under.sqrt() } else { under.map(under.v.powf(self.nk), self.nk * under.v.powf(self.nk - 1.0)) };
            q1 * (root + 1.0) * 0.5
        };
        let ic = (ifwd - irev) / qb - irev / self.br - ilc;
        let ib = ifwd / self.bf + ile + irev / self.br + ilc;
        let mut tf = Dual::con(self.tf);
        if self.xtf != 0.0 && ifwd.v > 0.0 {
            let frac = ifwd / (ifwd + self.itf);
            tf = tf * (frac * frac * (bc * self.inv_vtf).exp() * self.xtf + 1.0);
        }
        let qbe = self.je.charge_dual(be) + tf * ifwd / qb;
        let qbc = self.jc.charge_dual(bc) + irev * self.tr;
        let rb = if self.rb == 0.0 && self.rbm == 0.0 {
            0.0
        } else if self.irb > 0.0 {
            let x = (ib.v / self.irb).max(1e-9);
            let z = (-1.0 + (1.0 + 14.59025 * x).sqrt()) / 2.4317 / x.sqrt();
            let t = z.tan();
            self.rbm + 3.0 * (self.rb - self.rbm) * (t - z) / (z * t * t)
        } else {
            self.rbm + (self.rb - self.rbm) / qb.v
        };
        let forward = if ifwd.v > 0.0 { ic.v / (ifwd.v / qb.v) } else { 0.0 };
        BjtPoint { ic, ib, qbe, qbc, rb, forward }
    }

    /// The part of the base-collector charge that sits outside the base resistance.
    pub fn outer(&self, v: f64) -> (f64, f64) {
        self.jx.charge(v)
    }

    pub fn has_rb(&self) -> bool {
        self.rb > 0.0 || self.rbm > 0.0
    }
}

// ---- MOSFET, level 1 ----

/// The size of one MOSFET.
#[derive(Clone, Debug)]
pub(crate) struct MosSize {
    pub w: f64,
    pub l: f64,
    pub ad: f64,
    pub r#as: f64,
    pub pd: f64,
    pub ps: f64,
    pub nrd: f64,
    pub nrs: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct MosAt {
    pub vt: f64,
    pub grd: f64,
    pub grs: f64,
    pub kf: f64,
    pub af: f64,
    /// Oxide capacitance of the whole gate, 0 when TOX is not given.
    pub cox: f64,
    /// The flicker noise denominator without f: Cox per area times Leff^2, as ngspice's MOS1 with NLEV 0
    /// (mos1noi.c: KF * |Id|^AF / (f * Leff^2 * Cox'), Cox' taken for TOX 100 nm when TOX is not given). 0: no flicker.
    pub flicker: f64,
    pub phi: f64,
    /// Overlap capacitances: gate-source, gate-drain, gate-bulk.
    pub overlap: [f64; 3],
    pub body_d: Body,
    pub body_s: Body,
    beta: f64,
    vbi: f64,
    gamma: f64,
    lambda: f64,
    mtriode: f64,
    ksub: f64,
}

/// A body diode: saturation current, and bottom and side capacitance.
#[derive(Clone, Debug)]
pub(crate) struct Body {
    pub is: f64,
    pub vcrit: f64,
    bottom: Junction,
    side: Junction,
}

impl Body {
    pub fn charge(&self, v: f64) -> (f64, f64) {
        let (a, b) = (self.bottom.charge(v), self.side.charge(v));
        (a.0 + b.0, a.1 + b.1)
    }
}

/// The channel: drain current with slopes along (vgs, vds, vbs), threshold and overdrive.
pub(crate) struct Channel {
    pub id: Dual<3>,
    pub von: f64,
    pub vdsat: f64,
}

impl Mos {
    /// `sign` is 1 for N-channel and -1 for P-channel.
    pub fn at(&self, kelvin: f64, sign: f64, size: &MosSize) -> MosAt {
        let vt = thermal_voltage(kelvin);
        let tnom = self.tnom + ZERO_C;
        let vtnom = thermal_voltage(tnom);
        let ratio = kelvin / tnom;
        let band = |t: f64| 1.16 - 7.02e-4 * t * t / (t + 1108.0);
        let l = (size.l - 2.0 * self.ld).max(1e-9);
        let cox = given(self.tox).filter(|t| *t > 0.0).map_or(0.0, |t| 3.9 * 8.854_214_871e-12 / t);
        let kp = given(self.kp).unwrap_or(if cox > 0.0 { self.uo * cox * 1e-4 } else { 2e-5 });
        // NSUB, in 1/cm3, gives PHI, GAMMA and VTO when they are not given.
        let doping = given(self.nsub).filter(|n| *n * 1e6 > 1.45e16 && cox > 0.0);
        let phi = given(self.phi)
            .unwrap_or_else(|| doping.map_or(0.6, |n| (2.0 * vtnom * (n * 1e6 / 1.45e16).ln()).max(0.1)))
            .max(0.1);
        let gamma = given(self.gamma)
            .unwrap_or_else(|| doping.map_or(0.0, |n| (2.0 * 11.7 * 8.854_214_871e-12 * CHARGE * n * 1e6).sqrt() / cox));
        let vto = given(self.vto).unwrap_or_else(|| {
            doping.map_or(0.0, |_| {
                let fermi = sign * 0.5 * phi;
                let mut work = 3.2;
                if self.tpg != 0.0 {
                    work = 3.25 + 0.5 * band(tnom) - sign * self.tpg * 0.5 * band(tnom);
                }
                let wkfngs = work - (3.25 + 0.5 * band(tnom) + fermi);
                wkfngs - self.nss * 1e4 * CHARGE / cox + sign * (gamma * phi.sqrt() + phi)
            })
        });
        let phi_t = junction_at(phi, 1.0, 0.5, tnom, kelvin).0.max(0.05);
        let vbi = sign * vto - gamma * phi.sqrt() + sign * 0.5 * (band(tnom) - band(kelvin)) + 0.5 * (phi_t - phi);
        let grow = (band(tnom) / vtnom - band(kelvin) / vt).exp();
        let body = |area: f64, edge: f64, fixed: f64| {
            let is = if self.js > 0.0 && area > 0.0 { self.js * area } else { self.is } * grow;
            let bottom = given(fixed).unwrap_or_else(|| given(self.cj).unwrap_or(0.0) * area);
            let j = |c: f64, m: f64| Junction::at(c, self.pb, m, self.fc, tnom, kelvin);
            Body { is, vcrit: critical(is, vt), bottom: j(bottom, self.mj), side: j(self.cjsw * edge, self.mjsw) }
        };
        let series = |r: f64, squares: f64| {
            let r = if r > 0.0 { r } else { self.rsh * squares };
            if r > 0.0 { 1.0 / r } else { 0.0 }
        };
        MosAt {
            vt,
            grd: series(self.rd, size.nrd),
            grs: series(self.rs, size.nrs),
            kf: self.kf,
            af: self.af,
            cox: cox * size.w * l,
            flicker: if cox > 0.0 { cox } else { 3.9 * 8.854_214_871e-12 / 1e-7 } * l * l,
            phi: phi_t,
            overlap: [self.cgso * size.w, self.cgdo * size.w, self.cgbo * l],
            body_d: body(size.ad, size.pd, self.cbd),
            body_s: body(size.r#as, size.ps, self.cbs),
            beta: kp / ratio.powf(1.5) * size.w / l,
            vbi,
            gamma,
            lambda: self.lambda,
            mtriode: 1.0,
            ksub: 0.0,
        }
    }
}

impl MosAt {
    pub fn threshold(&self) -> f64 {
        self.vbi + self.gamma * self.phi.sqrt()
    }

    /// Drain current for `vds >= 0`. For a negative `vds` the caller swaps drain and source.
    pub fn channel(&self, vgs: f64, vds: f64, vbs: f64) -> Channel {
        let (gs, ds, bs) = (Dual::<3>::var(vgs, 0), Dual::<3>::var(vds, 1), Dual::<3>::var(vbs, 2));
        let root = if vbs <= 0.0 {
            (Dual::con(self.phi) - bs).sqrt()
        } else {
            let s = self.phi.sqrt();
            let r = Dual::con(s) - bs / (2.0 * s);
            if r.v < 0.0 { Dual::con(0.0) } else { r }
        };
        let von = root * self.gamma + self.vbi;
        let mut over = gs - von;
        if self.ksub > 0.0 {
            // A soft knee below threshold: the overdrive fades out instead of stopping at zero.
            let x = over / self.ksub;
            if x.v < 40.0 {
                let e = x.exp();
                over = (e + 1.0).map((e.v + 1.0).ln(), 1.0 / (e.v + 1.0)) * self.ksub;
            }
        }
        let id = if over.v <= 0.0 {
            Dual::con(0.0)
        } else {
            let beta = (ds * self.lambda + 1.0) * self.beta;
            let d = ds * self.mtriode;
            if over.v <= d.v { beta * over * over * 0.5 } else { beta * d * (over - d * 0.5) }
        };
        Channel { id, von: von.v, vdsat: over.v.max(0.0) / self.mtriode }
    }

    /// Meyer's gate capacitances (gate-source, gate-drain, gate-bulk) without overlap.
    pub fn meyer(&self, vgs: f64, vds: f64, von: f64) -> [f64; 3] {
        let (cox, phi) = (self.cox, self.phi);
        if cox == 0.0 {
            return [0.0; 3];
        }
        let over = vgs - von;
        if over <= -phi {
            [0.0, 0.0, cox]
        } else if over <= 0.0 {
            let gb = -over * cox / phi;
            let gs = if over > -phi / 2.0 { over * cox / (0.75 * phi) + cox * 2.0 / 3.0 } else { 0.0 };
            [gs, 0.0, gb]
        } else if over <= vds {
            [cox * 2.0 / 3.0, 0.0, 0.0]
        } else {
            let sum = 2.0 * over - vds;
            let (a, b) = ((over - vds) / sum, over / sum);
            [cox * 2.0 / 3.0 * (1.0 - a * a), cox * 2.0 / 3.0 * (1.0 - b * b), 0.0]
        }
    }
}

// ---- Power MOSFET (VDMOS) ----

#[derive(Clone, Debug)]
pub(crate) struct VdmosAt {
    pub mos: MosAt,
    pub body: DiodeAt,
    pub grg: f64,
    pub grds: f64,
    pub cgs: f64,
    cgdmax: f64,
    cgdmin: f64,
    a: f64,
}

impl Vdmos {
    /// `m` of them side by side: every current and charge `m` times, and every series resistance an `m`th.
    pub fn side_by_side(&mut self, m: f64) {
        for x in [&mut self.kp, &mut self.is, &mut self.cjo, &mut self.ibv, &mut self.cgs, &mut self.cgdmax, &mut self.cgdmin] {
            *x *= m;
        }
        for r in [&mut self.rd, &mut self.rs, &mut self.rg, &mut self.rb] {
            *r /= m;
        }
        if let Some(r) = given(self.rds) {
            self.rds = r / m;
        }
    }

    pub fn at(&self, kelvin: f64, sign: f64) -> VdmosAt {
        let vt = thermal_voltage(kelvin);
        let g = |r: f64| if r > 0.0 { 1.0 / r } else { 0.0 };
        let none = Junction { c: 0.0, vj: 1.0, m: 0.5, fc: 0.5 };
        let no_body = Body { is: 0.0, vcrit: 1.0, bottom: none, side: none };
        let diode = Diode {
            is: self.is, n: self.n, tt: self.tt, cjo: self.cjo, vj: self.vj, m: self.m, fc: self.fc, rs: self.rb,
            bv: self.bv, ibv: self.ibv, nbv: self.nbv, eg: self.eg, xti: self.xti, tnom: self.tnom,
            ..Diode::from_params(&Params::new())
        };
        VdmosAt {
            mos: MosAt {
                vt,
                grd: g(self.rd),
                grs: g(self.rs),
                kf: 0.0,
                af: 1.0,
                cox: 0.0,
                flicker: 0.0,
                phi: 0.6,
                overlap: [0.0; 3],
                body_d: no_body.clone(),
                body_s: no_body,
                beta: self.kp * (kelvin / (self.tnom + ZERO_C)).powf(self.bex),
                // The threshold as it is written, with its drift: `VTOTC` volts by degree.
                vbi: sign * (self.vto + self.vtotc * (kelvin - self.tnom - ZERO_C)),
                gamma: 0.0,
                lambda: self.lambda,
                mtriode: self.mtriode,
                ksub: self.ksubthres,
            },
            body: diode.at(kelvin, 1.0),
            grg: g(self.rg),
            grds: given(self.rds).map_or(0.0, g),
            cgs: self.cgs,
            cgdmax: self.cgdmax,
            cgdmin: self.cgdmin,
            a: self.a,
        }
    }
}

impl VdmosAt {
    /// Gate-drain charge and capacitance: large with the channel on, small with the drain high.
    pub fn gate_drain(&self, v: f64) -> (f64, f64) {
        let s = (self.cgdmax - self.cgdmin) / (1.0 + std::f64::consts::FRAC_PI_2);
        let y = self.cgdmax - s;
        let x = self.a * v;
        if self.a == 0.0 {
            (y * v, y)
        } else if v > 0.0 {
            // ln(cosh x), written so a large x does not overflow.
            let lncosh = x.abs() + (-2.0 * x.abs()).exp().ln_1p() - std::f64::consts::LN_2;
            (s * lncosh / self.a + y * v, s * x.tanh() + y)
        } else {
            (s * (x * x.atan() - 0.5 * (x * x).ln_1p()) / self.a + y * v, s * x.atan() + y)
        }
    }
}

// ---- JFET ----

#[derive(Clone, Debug)]
pub(crate) struct JfetAt {
    pub vt: f64,
    pub vcrit: f64,
    pub is: f64,
    pub vto: f64,
    pub grd: f64,
    pub grs: f64,
    pub kf: f64,
    pub af: f64,
    pub gs: Junction,
    pub gd: Junction,
    beta: f64,
    lambda: f64,
    b: f64,
    bfac: f64,
    isr: f64,
    vtr: f64,
}

impl Jfet {
    pub fn at(&self, kelvin: f64, area: f64) -> JfetAt {
        let vt = thermal_voltage(kelvin) * self.n;
        let tnom = self.tnom + ZERO_C;
        let ratio = kelvin / tnom;
        let is = self.is * area * ((ratio - 1.0) * 1.11 / vt + self.xti / self.n * ratio.ln()).exp();
        let vtr = thermal_voltage(kelvin) * self.nr;
        let vto = self.vto + self.vtotc * (kelvin - tnom);
        let junction = |c: f64| Junction::at(c * area, self.pb, self.m, self.fc, tnom, kelvin);
        JfetAt {
            vt,
            vcrit: critical(is, vt),
            is,
            vto,
            grd: if self.rd > 0.0 { area / self.rd } else { 0.0 },
            grs: if self.rs > 0.0 { area / self.rs } else { 0.0 },
            kf: self.kf,
            af: self.af,
            gs: junction(self.cgs),
            gd: junction(self.cgd),
            beta: self.beta * area * 1.01f64.powf(self.betatce * (kelvin - tnom)),
            lambda: self.lambda,
            b: self.b,
            bfac: (1.0 - self.b) / (self.pb - vto).max(1e-6),
            isr: self.isr * area * ((ratio - 1.0) * 1.11 / vtr + self.xti / self.nr * ratio.ln()).exp(),
            vtr,
        }
    }
}

impl JfetAt {
    /// Current and conductance of one gate junction: the ideal one, and PSpice's recombination when `ISR` is given.
    pub fn gate(&self, u: f64, junction: &Junction) -> (f64, f64) {
        let e = crate::expr::safe_exp(u / self.vt);
        let (mut i, mut g) = (self.is * (e.0 - 1.0), self.is / self.vt * e.1);
        if self.isr > 0.0 {
            let e = crate::expr::safe_exp(u / self.vtr);
            let y = 1.0 - u / junction.vj;
            let width = (y * y + 0.005).powf(junction.m / 2.0);
            let slope = junction.m / 2.0 * width / (y * y + 0.005) * -2.0 * y / junction.vj;
            i += self.isr * (e.0 - 1.0) * width;
            g += self.isr * (e.1 / self.vtr * width + (e.0 - 1.0) * slope);
        }
        (i, g)
    }

    /// Drain current for `vds >= 0`, slopes along (vgs, vds).
    pub fn channel(&self, vgs: f64, vds: f64) -> Dual<2> {
        let (gs, ds) = (Dual::<2>::var(vgs, 0), Dual::<2>::var(vds, 1));
        let over = gs - self.vto;
        if over.v <= 0.0 {
            return Dual::con(0.0);
        }
        let beta = (ds * self.lambda + 1.0) * self.beta;
        // The doping tail of the Sydney University model. With B at its default of 1 both lines are the textbook ones.
        if over.v <= vds {
            beta * over * over * (over * self.bfac + self.b)
        } else {
            beta * ds * (ds * (ds * self.bfac - self.b) + over * ((over - ds) * (3.0 * self.bfac) + 2.0 * self.b))
        }
    }
}

// ---- Switch ----

impl Switch {
    /// Resistance and its slope for a smooth switch (a negative hysteresis, the LTspice way).
    /// The logarithm of the resistance follows a cubic between the two ends.
    pub fn smooth(&self, control: f64, threshold: f64, half: f64) -> (f64, f64) {
        let x = ((control - threshold) / half).clamp(-1.0, 1.0);
        let (lon, loff) = (self.ron.ln(), self.roff.ln());
        let s = 0.5 + 0.25 * x * (3.0 - x * x);
        let g = (-(loff + (lon - loff) * s)).exp();
        let slope = if x.abs() < 1.0 { g * (loff - lon) * 0.75 * (1.0 - x * x) / half } else { 0.0 };
        (g, slope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(p: &[(&str, f64)]) -> Params {
        p.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
    }

    /// Checks that a capacitance is the slope of its charge, also over the corner points.
    #[track_caller]
    fn is_slope(f: impl Fn(f64) -> (f64, f64), at: &[f64]) {
        for &v in at {
            let h = 1e-5;
            let want = (f(v + h).0 - f(v - h).0) / (2.0 * h);
            let got = f(v).1;
            assert!((got - want).abs() <= 1e-4 * want.abs() + 1e-18, "at {v}: {got} against {want}");
        }
    }

    #[test]
    fn diode_law() {
        let d = Diode::from_params(&params(&[("is", 1e-14)])).at(TNOM, 1.0);
        // 60 mV per decade times ten decades, from I = IS exp(V/VT).
        let v = d.vte * (1e-3f64 / 1e-14 + 1.0).ln();
        assert!((d.current(v).0 - 1e-3).abs() < 1e-12);
        assert!((d.vte - 0.025_864_9).abs() < 1e-6);
        is_slope(|v| d.current(v), &[-1.0, 0.0, 0.3, 0.6]);
    }

    #[test]
    fn diode_breaks_down_at_bv() {
        let d = Diode::from_params(&params(&[("bv", 5.1), ("ibv", 5e-3)])).at(TNOM, 1.0);
        assert!((d.current(-5.1).0 + 5e-3).abs() < 1e-9);
        is_slope(|v| d.current(v), &[-5.2, -5.0]);
    }

    #[test]
    fn charges_match_capacitances() {
        let d = Diode::from_params(&params(&[("cjo", 4e-12), ("tt", 1e-8), ("vj", 0.7), ("m", 0.4)])).at(330.0, 2.0);
        is_slope(|v| d.charge(v), &[-5.0, -0.2, 0.2, 0.34, 0.5, 0.7]);
        let m = Vdmos::from_params(&params(&[("cgdmax", 1e-9), ("cgdmin", 5e-11), ("a", 0.4)])).at(TNOM, 1.0);
        is_slope(|v| m.gate_drain(v), &[-20.0, -1.0, 1.0, 12.0]);
        assert!((m.gate_drain(0.0).1 - (1e-9 - 9.5e-10 / (1.0 + std::f64::consts::FRAC_PI_2))).abs() < 1e-15);
    }

    #[test]
    fn bipolar_currents() {
        let q = Bjt::from_params(&params(&[("is", 1e-15), ("bf", 200.0), ("vaf", 80.0)])).at(TNOM, 1.0);
        let p = q.point(0.65, -5.0);
        let ideal = 1e-15 * ((0.65 / q.vt).exp() - 1.0);
        assert!((p.ic.v / (ideal * (1.0 + 5.0 / 80.0)) - 1.0).abs() < 1e-9);
        assert!((p.ib.v / (ideal / 200.0) - 1.0).abs() < 1e-6);
        assert!((p.ic.d[0] * q.vt / p.ic.v - 1.0).abs() < 1e-9);
    }

    #[test]
    fn mosfet_regions_join_up() {
        let size = MosSize { w: 10e-6, l: 1e-6, ad: 0.0, r#as: 0.0, pd: 0.0, ps: 0.0, nrd: 0.0, nrs: 0.0 };
        let m = Mos::from_params(&params(&[("vto", 0.7), ("kp", 1e-4), ("lambda", 0.02)])).at(TNOM, 1.0, &size);
        assert_eq!(m.channel(0.5, 5.0, 0.0).id.v, 0.0);
        let sat = m.channel(1.7, 5.0, 0.0).id.v;
        assert!((sat - 0.5 * 1e-3 * 1.0 * 1.1).abs() < 1e-12);
        let (a, b) = (m.channel(1.7, 1.0 - 1e-9, 0.0).id.v, m.channel(1.7, 1.0 + 1e-9, 0.0).id.v);
        assert!((a - b).abs() < 1e-12);
    }

    #[test]
    fn temperature_moves_a_diode_by_two_millivolts_per_degree() {
        let d = Diode::from_params(&params(&[("is", 1e-14)]));
        let vf = |t: f64| {
            let d = d.at(t, 1.0);
            let i0 = d.current(0.0).1 * d.vte;
            d.vte * (1e-3 / i0 + 1.0).ln()
        };
        let slope = vf(TNOM + 1.0) - vf(TNOM);
        assert!((-0.0021..-0.0015).contains(&slope), "{slope}");
    }

    #[test]
    fn smooth_switch_ends_at_ron_and_roff() {
        let s = Switch::from_params(&params(&[("ron", 1.0), ("roff", 1e6)]));
        assert!((s.smooth(2.0, 1.0, 0.5).0 - 1.0).abs() < 1e-12);
        assert!((s.smooth(0.0, 1.0, 0.5).0 - 1e-6).abs() < 1e-15);
        assert!((s.smooth(1.0, 1.0, 0.5).0 - 1e-3).abs() < 1e-12);
    }

    /// Measured with ngspice 45.2 on one-device circuits with ideal sources and gmin at 1e-20.
    /// Its constants are the 2014 ones, which moves a junction current by a few parts in 100,000.
    #[track_caller]
    fn as_ngspice(wrong: &mut Vec<String>, what: &str, got: f64, want: f64) {
        if (got - want).abs() > 2e-4 * want.abs() {
            wrong.push(format!("{what}: {got:e}, ngspice {want:e}"));
        }
    }

    #[test]
    fn the_same_numbers_as_ngspice() {
        let mut wrong = Vec::new();
        let w = &mut wrong;
        let (t27, t75, t85, t100) = (TNOM, 75.0 + ZERO_C, 85.0 + ZERO_C, 100.0 + ZERO_C);

        let d = Diode::from_params(&params(&[
            ("is", 2.52e-9), ("n", 1.752), ("ikf", 0.05), ("isr", 1e-9), ("nr", 2.0), ("m", 0.333), ("vj", 0.75), ("cjo", 4e-12),
            ("tt", 20e-9), ("bv", 75.0), ("ibv", 5e-6), ("xti", 2.0), ("eg", 1.11),
        ]));
        as_ngspice(w, "diode at 0.6 V", d.at(t27, 1.0).current(0.6).0, 1.26519e-3);
        as_ngspice(w, "diode at 0.35 V", d.at(t27, 1.0).current(0.35).0, 6.32922e-6);
        as_ngspice(w, "diode in breakdown, IBV under the leakage", d.at(t27, 1.0).current(-75.5).0, -1.560687e-4);
        let z = Diode::from_params(&params(&[("n", 1.1), ("bv", 5.1), ("ibv", 5e-3), ("nbv", 1.3)])).at(t27, 1.0);
        as_ngspice(w, "zener past its voltage", z.current(-5.15).0, -2.211937e-2);
        as_ngspice(w, "zener before its voltage", z.current(-5.0).0, -2.554845e-4);
        as_ngspice(w, "hot diode at 0.6 V", d.at(t85, 1.0).current(0.6).0, 7.50757e-3);
        as_ngspice(w, "hot diode at 0.35 V", d.at(t85, 1.0).current(0.35).0, 1.08687e-4);

        let q = Bjt::from_params(&params(&[
            ("is", 6.734e-15), ("xti", 3.0), ("eg", 1.11), ("vaf", 74.03), ("bf", 416.4), ("ne", 1.259), ("ise", 6.734e-15),
            ("ikf", 66.78e-3), ("xtb", 1.5), ("br", 0.7371), ("nc", 2.0), ("isc", 1e-14), ("ikr", 0.1), ("var", 20.0),
            ("cjc", 3.638e-12), ("mjc", 0.3085), ("vjc", 0.75), ("fc", 0.5), ("cje", 4.493e-12), ("mje", 0.2593), ("vje", 0.75),
            ("tr", 239.5e-9), ("tf", 301.2e-12), ("itf", 0.4), ("vtf", 4.0), ("xtf", 2.0),
        ]));
        let a = q.at(t27, 1.0).point(0.68, 0.68 - 5.0);
        as_ngspice(w, "npn active ic", a.ic.v, 1.75988e-3);
        as_ngspice(w, "npn active ib", a.ib.v, 1.21245e-5);
        as_ngspice(w, "npn active cpi", a.qbe.d[0], 2.647963e-11);
        as_ngspice(w, "npn active cmu", a.qbc.d[1], 2.017549e-12);
        let s = q.at(t27, 1.0).point(0.75, 0.65);
        as_ngspice(w, "npn saturated ic", s.ic.v, 1.81085e-2);
        as_ngspice(w, "npn saturated ib", s.ib.v, 8.80678e-4);
        as_ngspice(w, "npn saturated cpi", s.qbe.d[0], 1.938912e-10);
        as_ngspice(w, "npn saturated cmu", s.qbc.d[1], 5.121561e-9);
        let r = q.at(t27, 1.0).point(0.2, 0.7);
        as_ngspice(w, "npn reversed ic", r.ic.v, -8.791456e-3);
        as_ngspice(w, "npn reversed ib", r.ib.v, 5.18032e-3);
        let h = q.at(t100, 1.0).point(0.68, 0.68 - 5.0);
        as_ngspice(w, "hot npn ic", h.ic.v, 5.12578e-2);
        as_ngspice(w, "hot npn ib", h.ib.v, 2.78295e-4);
        as_ngspice(w, "hot npn cpi", h.qbe.d[0], 3.770163e-10);

        let size = MosSize { w: 20e-6, l: 2e-6, ad: 0.0, r#as: 0.0, pd: 0.0, ps: 0.0, nrd: 0.0, nrs: 0.0 };
        let nm = Mos::from_params(&params(&[
            ("vto", 0.7), ("kp", 110e-6), ("gamma", 0.4), ("phi", 0.7), ("lambda", 0.04), ("ld", 0.1e-6),
        ]));
        let nn = Mos::from_params(&params(&[("tox", 40e-9), ("nsub", 1e15), ("uo", 650.0), ("lambda", 0.02), ("nss", 1e10)]));
        let pp = Mos::from_params(&params(&[
            ("tox", 40e-9), ("nsub", 5e15), ("uo", 250.0), ("lambda", 0.03), ("tpg", 1.0),
        ]));
        for (t, want) in [
            (t27, [7.42244e-4, 4.17917e-4, 1.34638e-3, 6.465195e-4]),
            (t75, [6.55673e-4, 3.55445e-4, 1.14601e-3, 5.565549e-4]),
        ] {
            as_ngspice(w, "nmos saturated", nm.at(t, 1.0, &size).channel(2.0, 3.0, -1.5).id.v, want[0]);
            as_ngspice(w, "nmos triode", nm.at(t, 1.0, &size).channel(2.0, 0.4, -1.5).id.v, want[1]);
            as_ngspice(w, "nmos from its doping", nn.at(t, 1.0, &size).channel(2.0, 3.0, 0.0).id.v, want[2]);
            as_ngspice(w, "pmos from its doping", pp.at(t, -1.0, &size).channel(2.5, 3.0, 0.0).id.v, want[3]);
        }
        as_ngspice(w, "nmos with a raised body", nm.at(t27, 1.0, &size).channel(2.0, 3.0, 0.3).id.v, 1.28785e-3);

        let base = [("vto", -2.5), ("beta", 1.1e-3), ("lambda", 0.01)];
        let j = Jfet::from_params(&params(&base)).at(t27, 1.0);
        as_ngspice(w, "jfet saturated", j.channel(-0.8, 8.0).v, 3.43332e-3);
        as_ngspice(w, "jfet triode", j.channel(-0.8, 0.5).v, 1.60297e-3);
        let j = Jfet::from_params(&params(&[&base[..], &[("b", 0.6), ("pb", 1.0)]].concat())).at(t27, 1.0);
        as_ngspice(w, "jfet with B, saturated", j.channel(-0.8, 8.0).v, 2.72704e-3);
        as_ngspice(w, "jfet with B, triode", j.channel(-0.8, 0.5).v, 1.36419e-3);

        let v = Vdmos::from_params(&params(&[
            ("vto", 3.0), ("kp", 4.0), ("lambda", 0.01), ("mtriode", 0.8), ("ksubthres", 0.1),
        ]));
        as_ngspice(w, "vdmos on", v.at(t27, 1.0).mos.channel(4.0, 10.0, 0.0).id.v, 2.20002);
        as_ngspice(w, "vdmos triode", v.at(t27, 1.0).mos.channel(4.0, 0.3, 0.0).id.v, 0.847339);
        as_ngspice(w, "vdmos under threshold", v.at(t27, 1.0).mos.channel(2.9, 10.0, 0.0).id.v, 2.15892e-3);
        as_ngspice(w, "hot vdmos", v.at(t100, 1.0).mos.channel(4.0, 10.0, 0.0).id.v, 1.58712);
        let v = Vdmos::from_params(&params(&[("vto", 3.0), ("kp", 4.0)])).at(t27, 1.0);
        as_ngspice(w, "plain vdmos on", v.mos.channel(4.0, 10.0, 0.0).id.v, 2.00002);
        as_ngspice(w, "plain vdmos under threshold", v.mos.channel(2.9, 10.0, 0.0).id.v, 1.96266e-3);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn jfet_slopes_and_its_corner() {
        let j = Jfet::from_params(&params(&[("vto", -2.5), ("beta", 1e-3), ("lambda", 0.02), ("b", 0.6)])).at(TNOM, 1.0);
        for (gs, ds) in [(-0.8, 8.0), (-0.8, 0.5), (0.0, 1.0)] {
            let h = 1e-6;
            let got = j.channel(gs, ds).d;
            let want = [
                (j.channel(gs + h, ds).v - j.channel(gs - h, ds).v) / (2.0 * h),
                (j.channel(gs, ds + h).v - j.channel(gs, ds - h).v) / (2.0 * h),
            ];
            assert!((got[0] - want[0]).abs() < 1e-8 && (got[1] - want[1]).abs() < 1e-8, "{got:?} {want:?}");
        }
        let (a, b) = (j.channel(-0.5, 2.0 - 1e-9).v, j.channel(-0.5, 2.0 + 1e-9).v);
        assert!((a - b).abs() < 1e-9, "{a} {b}");
    }
}
