//! The parts a person can place. The places of the pins are those of LTspice's symbols, or its files would come
//! apart; the drawings are our own.

use crate::Point;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Line(&'static [(f32, f32)]),
    /// Filled.
    Solid(&'static [(f32, f32)]),
    Circle((f32, f32), f32),
    /// A short word, such as + or -, centred there.
    Word((f32, f32), &'static str),
}
use Shape::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pin {
    pub at: Point,
    pub name: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Symbol {
    /// As the file names it. LTspice has some in folders: "OpAmps\\opamp".
    pub name: &'static str,
    pub title: &'static str,
    /// The letter its name begins with.
    pub prefix: &'static str,
    /// What a new one has.
    pub value: &'static str,
    /// The unit of its value, when that is a plain number.
    pub unit: &'static str,
    /// In the order of the netlist.
    pub pins: &'static [Pin],
    pub shapes: &'static [Shape],
    pub bounds: (i32, i32, i32, i32),
    /// Where its name and value are written, beside it.
    pub words: Point,
    pub group: &'static str,
}

const fn pin(x: i32, y: i32, name: &'static str) -> Pin {
    Pin { at: (x, y), name }
}

const PLUS_MINUS_16_96: &[Pin] = &[pin(16, 16, "1"), pin(16, 96, "2")];
const CAP: &[Pin] = &[pin(16, 0, "1"), pin(16, 64, "2")];
const SOURCE: &[Pin] = &[pin(0, 16, "+"), pin(0, 96, "-")];
const FLOW: &[Pin] = &[pin(0, 0, "+"), pin(0, 80, "-")];
const DIODE: &[Pin] = &[pin(16, 0, "anode"), pin(16, 64, "cathode")];
const BJT: &[Pin] = &[pin(64, 0, "collector"), pin(0, 48, "base"), pin(64, 96, "emitter")];
const FET: &[Pin] = &[pin(48, 0, "drain"), pin(0, 80, "gate"), pin(48, 96, "source")];
const JFET: &[Pin] = &[pin(48, 0, "drain"), pin(0, 64, "gate"), pin(48, 96, "source")];

const TRIANGLE: Shape = Solid(&[(4., 22.), (28., 22.), (16., 42.)]);
const BAR: Shape = Line(&[(4., 42.), (28., 42.)]);
const LEADS: Shape = Line(&[(16., 0.), (16., 22.)]);
const LEADS2: Shape = Line(&[(16., 42.), (16., 64.)]);

#[allow(clippy::too_many_arguments)]
const fn sym(name: &'static str, title: &'static str, prefix: &'static str, value: &'static str, unit: &'static str, pins: &'static [Pin], shapes: &'static [Shape], bounds: (i32, i32, i32, i32), words: Point, group: &'static str) -> Symbol {
    Symbol { name, title, prefix, value, unit, pins, shapes, bounds, words, group }
}

/// In the order in which the parts are shown.
pub const SYMBOLS: &[Symbol] = &[
    sym("res", "Resistor", "R", "1k", "Ω", PLUS_MINUS_16_96, &[Line(&[(16., 16.), (16., 28.), (26., 32.), (6., 40.), (26., 48.), (6., 56.), (26., 64.), (6., 72.), (26., 80.), (16., 84.), (16., 96.)])], (0, 16, 32, 96), (36, 44), "Basic"),
    sym("cap", "Capacitor", "C", "1u", "F", CAP, &[Line(&[(16., 0.), (16., 28.)]), Line(&[(16., 64.), (16., 36.)]), Line(&[(2., 28.), (30., 28.)]), Line(&[(2., 36.), (30., 36.)])], (0, 0, 32, 64), (36, 20), "Basic"),
    sym("ind", "Inductor", "L", "10m", "H", PLUS_MINUS_16_96, &[Line(&[(16., 16.), (16., 24.), (24., 26.), (28., 32.), (24., 38.), (16., 40.), (24., 42.), (28., 48.), (24., 54.), (16., 56.), (24., 58.), (28., 64.), (24., 70.), (16., 72.), (24., 74.), (28., 80.), (24., 86.), (16., 88.), (16., 96.)])], (4, 16, 32, 96), (36, 44), "Basic"),
    sym("voltage", "Voltage source", "V", "5", "V", SOURCE, &[Line(&[(0., 16.), (0., 32.)]), Line(&[(0., 80.), (0., 96.)]), Circle((0., 56.), 24.), Word((0., 44.), "+"), Word((0., 67.), "−")], (-24, 16, 24, 96), (30, 44), "Basic"),
    sym("current", "Current source", "I", "1m", "A", FLOW, &[Line(&[(0., 0.), (0., 16.)]), Line(&[(0., 64.), (0., 80.)]), Circle((0., 40.), 24.), Line(&[(0., 26.), (0., 48.)]), Solid(&[(-5., 46.), (5., 46.), (0., 56.)])], (-24, 0, 24, 80), (30, 28), "Basic"),
    sym("diode", "Diode", "D", "1N4148", "", DIODE, &[LEADS, TRIANGLE, BAR, LEADS2], (0, 0, 32, 64), (36, 20), "Diodes"),
    sym("LED", "LED", "D", "LED_red", "", DIODE, &[LEADS, TRIANGLE, BAR, LEADS2, Line(&[(32., 26.), (42., 18.)]), Solid(&[(42., 18.), (36., 19.), (40., 24.)]), Line(&[(32., 36.), (42., 28.)]), Solid(&[(42., 28.), (36., 29.), (40., 34.)])], (0, 0, 44, 64), (48, 20), "Diodes"),
    sym("zener", "Zener diode", "D", "Zener5V1", "", DIODE, &[LEADS, TRIANGLE, Line(&[(2., 47.), (6., 42.), (26., 42.), (30., 37.)]), LEADS2], (0, 0, 32, 64), (36, 20), "Diodes"),
    sym("schottky", "Schottky diode", "D", "BAT54", "", DIODE, &[LEADS, TRIANGLE, Line(&[(4., 47.), (4., 42.), (28., 42.), (28., 37.)]), LEADS2], (0, 0, 32, 64), (36, 20), "Diodes"),
    sym("npn", "NPN transistor", "Q", "2N3904", "", BJT, &[Line(&[(0., 48.), (24., 48.)]), Line(&[(24., 24.), (24., 72.)]), Line(&[(24., 38.), (64., 14.), (64., 0.)]), Line(&[(24., 58.), (64., 82.), (64., 96.)]), Solid(&[(58., 78.), (47., 78.), (52., 69.)])], (0, 0, 64, 96), (72, 36), "Transistors"),
    sym("pnp", "PNP transistor", "Q", "2N3906", "", BJT, &[Line(&[(0., 48.), (24., 48.)]), Line(&[(24., 24.), (24., 72.)]), Line(&[(24., 38.), (64., 14.), (64., 0.)]), Line(&[(24., 58.), (64., 82.), (64., 96.)]), Solid(&[(26., 59.), (37., 60.), (32., 68.)])], (0, 0, 64, 96), (72, 36), "Transistors"),
    sym("nmos", "N-channel MOSFET", "M", "2N7000", "", FET, &[Line(&[(0., 80.), (14., 80.), (14., 24.)]), Line(&[(20., 20.), (20., 34.)]), Line(&[(20., 41.), (20., 55.)]), Line(&[(20., 62.), (20., 76.)]), Line(&[(48., 0.), (48., 27.), (20., 27.)]), Line(&[(20., 69.), (48., 69.), (48., 96.)]), Line(&[(20., 48.), (48., 48.), (48., 69.)]), Solid(&[(22., 48.), (32., 43.), (32., 53.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("pmos", "P-channel MOSFET", "M", "BS250", "", FET, &[Line(&[(0., 80.), (14., 80.), (14., 24.)]), Line(&[(20., 20.), (20., 34.)]), Line(&[(20., 41.), (20., 55.)]), Line(&[(20., 62.), (20., 76.)]), Line(&[(48., 0.), (48., 27.), (20., 27.)]), Line(&[(20., 69.), (48., 69.), (48., 96.)]), Line(&[(20., 48.), (48., 48.), (48., 69.)]), Solid(&[(42., 48.), (32., 43.), (32., 53.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("nmos4", "N-channel MOSFET, body apart", "M", "NMOS", "", &[pin(48, 0, "drain"), pin(0, 80, "gate"), pin(48, 96, "source"), pin(48, 48, "body")], &[Line(&[(0., 80.), (14., 80.), (14., 24.)]), Line(&[(20., 20.), (20., 34.)]), Line(&[(20., 41.), (20., 55.)]), Line(&[(20., 62.), (20., 76.)]), Line(&[(48., 0.), (48., 27.), (20., 27.)]), Line(&[(20., 69.), (48., 69.), (48., 96.)]), Line(&[(20., 48.), (48., 48.)]), Solid(&[(22., 48.), (32., 43.), (32., 53.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("pmos4", "P-channel MOSFET, body apart", "M", "PMOS", "", &[pin(48, 0, "drain"), pin(0, 80, "gate"), pin(48, 96, "source"), pin(48, 48, "body")], &[Line(&[(0., 80.), (14., 80.), (14., 24.)]), Line(&[(20., 20.), (20., 34.)]), Line(&[(20., 41.), (20., 55.)]), Line(&[(20., 62.), (20., 76.)]), Line(&[(48., 0.), (48., 27.), (20., 27.)]), Line(&[(20., 69.), (48., 69.), (48., 96.)]), Line(&[(20., 48.), (48., 48.)]), Solid(&[(42., 48.), (32., 43.), (32., 53.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("njf", "N-channel JFET", "J", "2N5457", "", JFET, &[Line(&[(0., 64.), (24., 64.)]), Line(&[(24., 24.), (24., 72.)]), Line(&[(48., 0.), (48., 32.), (24., 32.)]), Line(&[(24., 64.), (48., 64.), (48., 96.)]), Solid(&[(22., 64.), (12., 59.), (12., 69.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("pjf", "P-channel JFET", "J", "2N5460", "", JFET, &[Line(&[(0., 64.), (24., 64.)]), Line(&[(24., 24.), (24., 72.)]), Line(&[(48., 0.), (48., 32.), (24., 32.)]), Line(&[(24., 64.), (48., 64.), (48., 96.)]), Solid(&[(10., 64.), (20., 59.), (20., 69.)])], (0, 0, 56, 96), (60, 36), "Transistors"),
    sym("OpAmps\\opamp", "Op amp, ideal", "X", "opamp", "", &[pin(-32, 48, "minus"), pin(-32, 80, "plus"), pin(32, 64, "out")], &[Line(&[(-32., 32.), (32., 64.), (-32., 96.), (-32., 32.)]), Word((-22., 49.), "−"), Word((-22., 79.), "+")], (-32, 32, 32, 96), (0, 88), "Amplifiers"),
    sym("OpAmps\\opamp2", "Op amp with supplies", "X", "opamp_rails", "", &[pin(-32, 80, "plus"), pin(-32, 48, "minus"), pin(0, 32, "supply +"), pin(0, 96, "supply −"), pin(32, 64, "out")], &[Line(&[(-32., 32.), (32., 64.), (-32., 96.), (-32., 32.)]), Word((-22., 49.), "−"), Word((-22., 79.), "+"), Line(&[(0., 32.), (0., 48.)]), Line(&[(0., 80.), (0., 96.)])], (-32, 32, 32, 96), (12, 88), "Amplifiers"),
    sym("sw", "Switch, by a voltage", "S", "SW", "", &[pin(0, 16, "1"), pin(0, 96, "2"), pin(-48, 80, "control +"), pin(-48, 32, "control −")], &[Line(&[(0., 16.), (0., 36.)]), Line(&[(0., 96.), (0., 76.), (16., 40.)]), Circle((0., 38.), 2.5), Circle((0., 76.), 2.5), Line(&[(-48., 32.), (-30., 32.)]), Line(&[(-48., 80.), (-30., 80.)]), Word((-24., 33.), "−"), Word((-24., 80.), "+")], (-48, 16, 20, 96), (24, 44), "Controlled"),
    sym("e", "Voltage by a voltage", "E", "10", "", &[pin(0, 16, "+"), pin(0, 96, "-"), pin(-48, 32, "in +"), pin(-48, 80, "in −")], &[Line(&[(0., 16.), (0., 30.), (24., 56.), (0., 82.), (-24., 56.), (0., 30.)]), Line(&[(0., 82.), (0., 96.)]), Word((0., 46.), "+"), Word((0., 66.), "−"), Line(&[(-48., 32.), (-38., 32.)]), Line(&[(-48., 80.), (-38., 80.)]), Word((-32., 33.), "+"), Word((-32., 80.), "−")], (-48, 16, 24, 96), (30, 44), "Controlled"),
    sym("e2", "Voltage by a voltage, input turned", "E", "10", "", &[pin(0, 16, "+"), pin(0, 96, "-"), pin(-48, 80, "in +"), pin(-48, 32, "in −")], &[Line(&[(0., 16.), (0., 30.), (24., 56.), (0., 82.), (-24., 56.), (0., 30.)]), Line(&[(0., 82.), (0., 96.)]), Word((0., 46.), "+"), Word((0., 66.), "−"), Line(&[(-48., 32.), (-38., 32.)]), Line(&[(-48., 80.), (-38., 80.)]), Word((-32., 33.), "−"), Word((-32., 80.), "+")], (-48, 16, 24, 96), (30, 44), "Controlled"),
    sym("g", "Current by a voltage", "G", "1m", "", &[pin(0, 96, "from"), pin(0, 16, "to"), pin(-48, 32, "in +"), pin(-48, 80, "in −")], &[Line(&[(0., 16.), (0., 30.), (24., 56.), (0., 82.), (-24., 56.), (0., 30.)]), Line(&[(0., 82.), (0., 96.)]), Line(&[(0., 70.), (0., 50.)]), Solid(&[(-5., 52.), (5., 52.), (0., 42.)]), Line(&[(-48., 32.), (-38., 32.)]), Line(&[(-48., 80.), (-38., 80.)]), Word((-32., 33.), "+"), Word((-32., 80.), "−")], (-48, 16, 24, 96), (30, 44), "Controlled"),
    sym("f", "Current by a current", "F", "V1 10", "", FLOW, &[Line(&[(0., 0.), (0., 14.), (24., 40.), (0., 66.), (-24., 40.), (0., 14.)]), Line(&[(0., 66.), (0., 80.)]), Line(&[(0., 26.), (0., 46.)]), Solid(&[(-5., 44.), (5., 44.), (0., 54.)])], (-24, 0, 24, 80), (30, 28), "Controlled"),
    sym("h", "Voltage by a current", "H", "V1 1k", "", SOURCE, &[Line(&[(0., 16.), (0., 30.), (24., 56.), (0., 82.), (-24., 56.), (0., 30.)]), Line(&[(0., 82.), (0., 96.)]), Word((0., 46.), "+"), Word((0., 66.), "−")], (-24, 16, 24, 96), (30, 44), "Controlled"),
    sym("bv", "Voltage by a formula", "B", "V=V(a)*2", "", SOURCE, &[Line(&[(0., 16.), (0., 30.), (24., 56.), (0., 82.), (-24., 56.), (0., 30.)]), Line(&[(0., 82.), (0., 96.)]), Word((0., 46.), "+"), Word((0., 66.), "−")], (-24, 16, 24, 96), (30, 44), "Controlled"),
    sym("bi", "Current by a formula", "B", "I=V(a)/1k", "", FLOW, &[Line(&[(0., 0.), (0., 14.), (24., 40.), (0., 66.), (-24., 40.), (0., 14.)]), Line(&[(0., 66.), (0., 80.)]), Line(&[(0., 26.), (0., 46.)]), Solid(&[(-5., 44.), (5., 44.), (0., 54.)])], (-24, 0, 24, 80), (30, 28), "Controlled"),
];

/// Other names for the same picture.
const SAME: &[(&str, &str)] = &[("res2", "res"), ("polcap", "cap"), ("ind2", "ind"), ("varactor", "diode"), ("tvsdiode", "zener"), ("npn2", "npn"), ("npn3", "npn"), ("npn4", "npn"), ("pnp2", "pnp"), ("pnp4", "pnp"), ("europeanresistor", "res"), ("europeancap", "cap"), ("cell", "voltage"), ("battery", "voltage"), ("signal", "voltage"), ("opamp", "OpAmps\\opamp"), ("opamp2", "OpAmps\\opamp2"), ("universalopamp", "OpAmps\\opamp2"), ("universalopamps", "OpAmps\\opamp2"), ("universalopamp2", "OpAmps\\opamp2"), ("universalopamps2", "OpAmps\\opamp2")];

/// The part that a file means. Folders and large letters do not count.
pub fn symbol(name: &str) -> Option<&'static Symbol> {
    let last = name.rsplit(['\\', '/']).next()?.to_lowercase();
    let find = |n: &str| SYMBOLS.iter().find(|s| s.name.rsplit('\\').next().is_some_and(|x| x.eq_ignore_ascii_case(n)));
    find(&last).or_else(|| SAME.iter().find(|s| s.0 == last).and_then(|s| SYMBOLS.iter().find(|x| x.name == s.1)))
}

/// Models and subcircuits that are here without a file: typical values, as data sheets and textbooks give them.
pub const LIBRARY: &str = "\
.model 1N4148 D(Is=2.52n Rs=0.568 N=1.752 Cjo=4p M=0.4 tt=20n Bv=110 Ibv=100n)
.model 1N4007 D(Is=7.03n Rs=0.0342 N=1.80 Cjo=10p M=0.4 tt=4.32u Bv=1000 Ibv=5u)
.model 1N5819 D(Is=31.7u Rs=0.051 N=1.373 Cjo=110p M=0.35 Eg=0.69 Xti=2 Bv=40 Ibv=1m)
.model BAT54 D(Is=0.1u Rs=0.25 N=1.02 Cjo=12p M=0.33 Eg=0.69 Xti=2 Bv=30)
.model LED_red D(Is=1e-20 N=1.8 Rs=3 Eg=1.9)
.model LED_green D(Is=1e-22 N=1.9 Rs=4 Eg=2.2)
.model LED_blue D(Is=1e-26 N=2.0 Rs=5 Eg=2.7)
.model Zener5V1 D(Is=1e-14 Rs=2 Bv=5.1 Ibv=5m Cjo=100p)
.model Zener3V3 D(Is=1e-14 Rs=3 Bv=3.3 Ibv=5m Cjo=150p)
.model Zener12V D(Is=1e-14 Rs=5 Bv=12 Ibv=5m Cjo=60p)
.model 2N3904 NPN(Is=10f Vaf=100 Bf=300 Ikf=0.4 Xtb=1.5 Br=4 Cjc=4p Cje=8p Rb=20 Rc=0.1 Re=0.1 Tr=250n Tf=350p Itf=1 Vtf=2 Xtf=3)
.model 2N3906 PNP(Is=10f Vaf=100 Bf=200 Ikf=0.4 Xtb=1.5 Br=4 Cjc=4.5p Cje=10p Rb=20 Rc=0.1 Re=0.1 Tr=250n Tf=350p Itf=1 Vtf=2 Xtf=3)
.model 2N2222 NPN(Is=10f Vaf=100 Bf=200 Ikf=0.3 Xtb=1.5 Br=3 Cjc=8p Cje=25p Tr=100n Tf=400p Itf=1 Vtf=2 Xtf=3 Rb=10 Rc=0.3 Re=0.2)
.model BC547B NPN(Is=2.39e-14 Vaf=85 Bf=294 Ikf=0.136 Br=8 Cjc=5.4p Cje=13.5p Rb=10 Rc=0.6 Re=0.3 Tf=430p Tr=10n)
.model BC557B PNP(Is=3.83e-14 Vaf=50 Bf=344 Ikf=0.08 Br=14 Cjc=10.7p Cje=12.2p Rb=10 Rc=0.6 Re=0.3 Tf=560p Tr=10n)
* Cgso and Cgdo are farads for each metre of width, and W is 1. From the typical Ciss and Crss of the data sheets:
* 2N7000 20 pF and 4 pF, BS250 15 pF and 3 pF.
.model 2N7000 NMOS(Level=1 Vto=1.6 Kp=0.18 Lambda=0.01 Rd=0.5 Rs=0.2 Cgso=16p Cgdo=4p W=1 L=1)
.model BS250 PMOS(Level=1 Vto=-2 Kp=0.1 Lambda=0.01 Rd=2 Rs=1 Cgso=12p Cgdo=3p W=1 L=1)
.model NMOS NMOS(Level=1 Vto=0.7 Kp=110u Gamma=0.4 Lambda=0.04 Phi=0.7 Tox=10n Cgso=0.3n Cgdo=0.3n)
.model PMOS PMOS(Level=1 Vto=-0.7 Kp=50u Gamma=0.57 Lambda=0.05 Phi=0.8 Tox=10n Cgso=0.3n Cgdo=0.3n)
.model 2N5457 NJF(Vto=-1.8 Beta=1.125m Lambda=2.3m Rd=1 Rs=1 Cgs=2.25p Cgd=6p Is=33.6f)
.model 2N5460 PJF(Vto=-2.3 Beta=0.6m Lambda=3m Rd=1 Rs=1 Cgs=4p Cgd=3p Is=100f)
.model SW SW(Ron=1 Roff=10Meg Vt=0.5 Vh=-0.1)
* The plain parts of SPICE, for a symbol that names no model.
.model D D(Is=1e-14)
.model NPN NPN(Is=1e-16 Bf=100)
.model PNP PNP(Is=1e-16 Bf=100)
.model NJF NJF(Vto=-2 Beta=0.1m)
.model PJF PJF(Vto=-2 Beta=0.1m)
* An op amp with a gain of 100 thousand and a bandwidth of 1 MHz. Its output has no limit.
.subckt opamp minus plus out params: aol=100k gbw=1Meg
Rin plus minus 10Meg
G1 0 x plus minus {aol/1Meg}
R1 x 0 1Meg
C1 x 0 {aol/(6.2831853*gbw*1Meg)}
E1 out 0 x 0 1
.ends
* The same between two supplies: the output stops 50 mV before each.
.subckt opamp_rails plus minus vp vn out params: avol=1Meg gbw=10Meg
Rin plus minus 500Meg
Rs vp vn 100k
G1 0 x plus minus {avol/1Meg}
R1 x 0 1Meg
C1 x 0 {avol/(6.2831853*gbw*1Meg)}
B1 y 0 V=V(vp,vn)/2*tanh((V(x)-(V(vp)+V(vn))/2)/(V(vp,vn)/2+1u))*(1-0.1/(abs(V(vp,vn))+0.2))+(V(vp)+V(vn))/2
R2 y out 10
.ends
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_stands_on_the_grid_and_is_found_by_its_name() {
        for s in SYMBOLS {
            assert!(s.pins.iter().all(|p| p.at.0 % 16 == 0 && p.at.1 % 16 == 0), "{}", s.name);
            assert_eq!(symbol(s.name).map(|f| f.name), Some(s.name));
            assert!(s.pins.iter().all(|p| p.at.0 >= s.bounds.0 && p.at.0 <= s.bounds.2 && p.at.1 >= s.bounds.1 && p.at.1 <= s.bounds.3), "{}", s.name);
        }
        assert_eq!(symbol("Opamps\\UniversalOpAmp2").unwrap().prefix, "X");
        assert_eq!(symbol("RES").unwrap().name, "res");
        assert!(symbol("LT1001").is_none());
    }
}
