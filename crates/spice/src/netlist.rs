//! Reads a netlist as LTspice and ngspice write them, and takes subcircuits and parameters apart until only plain
//! parts between nodes are left. What cannot be read is said with its line, in words for a person.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::device::{Bjt, Diode, Jfet, Mos, MosSize, Params, Switch, Vdmos, plain_key, says_no_more};
use crate::expr::{Expr, Inputs, Op, eval};
use crate::units::{is_unit, parse_number};

/// Something wrong in the circuit, or worth saying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    /// From 1, in the text that was read. 0 when it is about the whole circuit.
    pub line: usize,
    /// The part or node it is about, as it is named in the drawing.
    pub about: String,
    pub message: String,
}

thread_local! {
    /// While a line that came from a file is being read: "models.lib line 12: ". Everything said about that line begins with it.
    static HERE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Set when the value of a part, a model or a parameter was a formula of the temperature.
    static OF_TEMP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Fault {
    pub(crate) fn new(line: usize, about: impl Into<String>, message: impl Into<String>) -> Fault {
        let message = message.into();
        let message = HERE.with(|h| h.borrow().as_ref().map_or_else(|| message.clone(), |at| format!("{at}{message}")));
        Fault { line, about: about.into(), message }
    }
}

/// Puts the place of a line back when a subcircuit has been read and the line that used it goes on.
struct Here(Option<String>);

impl Drop for Here {
    fn drop(&mut self) {
        HERE.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// A model, a subcircuit, a function or a file that the circuit used, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    /// "file", "model", "subcircuit" or "function".
    pub what: &'static str,
    pub name: String,
    /// The type of a model, such as "NPN"; empty for the others.
    pub kind: String,
    /// The file it was read from. None: it stands in the drawing itself.
    pub file: Option<String>,
    /// Its line in that file, or in the drawing's text.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wave {
    None,
    /// v1 v2 delay rise fall width period cycles
    Pulse([f64; 8]),
    /// offset amplitude frequency delay damping phase cycles
    Sin([f64; 7]),
    /// v1 v2 td1 tau1 td2 tau2
    Exp([f64; 6]),
    /// offset amplitude carrier index signal
    Sffm([f64; 5]),
    Pwl(Vec<(f64, f64)>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Source {
    pub dc: f64,
    pub ac: (f64, f64),
    pub wave: Wave,
    /// The resistance inside it, as LTspice's Rser. Only for a voltage.
    pub rser: f64,
}

#[derive(Debug, Clone)]
pub(crate) enum Input {
    Volt(usize, usize),
    /// The current of this part, which has a branch of its own.
    Cur(usize),
}

#[derive(Debug, Clone)]
pub(crate) struct Formula {
    pub expr: Expr,
    pub inputs: Vec<Input>,
}

/// A resistance, and how it goes with the temperature: by degree, and by degree squared, from `tnom` on (27 °C, unless
/// `.options tnom=` says otherwise).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ohms {
    pub r: f64,
    pub tc: [f64; 2],
    pub tnom: f64,
}

impl Ohms {
    pub fn fixed(r: f64) -> Ohms {
        Ohms { r, tc: [0.; 2], tnom: 27. }
    }

    pub fn at(&self, temp_c: f64) -> f64 {
        let d = temp_c - self.tnom;
        self.r * (1. + self.tc[0] * d + self.tc[1] * d * d)
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Kind {
    R(Ohms),
    C { c: f64, ic: Option<f64> },
    L { l: f64, rser: f64, ic: Option<f64> },
    /// Two inductors, and how tightly they are coupled.
    K(usize, usize, f64),
    V(Source),
    I(Source),
    /// Voltage by voltage, current by voltage.
    E(usize, usize, f64),
    G(usize, usize, f64),
    /// Current by current, voltage by current.
    F(usize, f64),
    H(usize, f64),
    Bv(Formula),
    Bi(Formula),
    D { model: Diode, area: f64 },
    Q { model: Box<Bjt>, sign: f64, area: f64 },
    M { model: Box<Mos>, sign: f64, size: MosSize },
    Vd { model: Box<Vdmos>, sign: f64 },
    J { model: Box<Jfet>, sign: f64, area: f64 },
    /// Opened by a voltage between two nodes.
    S { model: Switch, p: usize, n: usize },
    /// Opened by the current of a source.
    W { model: Switch, by: usize },
}

#[derive(Debug, Clone)]
pub(crate) struct Part {
    pub name: String,
    pub line: usize,
    /// In SPICE's order: C B E for a transistor, D G S B for a MOSFET.
    pub nodes: Vec<usize>,
    pub kind: Kind,
    /// Written out from inside a subcircuit, or beside a part for what is inside it: its curve is not shown.
    pub inner: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scale {
    Decade,
    Octave,
    Linear,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    /// The source it turns, or "temp".
    pub what: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Analysis {
    Op,
    Dc(Vec<Sweep>),
    Ac { scale: Scale, points: usize, from: f64, to: f64 },
    /// `step` is the longest step that is allowed, `shown` the step of the printout. 0 for one that is not given.
    Tran { stop: f64, start: f64, step: f64, shown: f64, from_rest: bool },
    /// `.noise V(out) V1 dec 10 1 1Meg`: the noise at the output, and what it would be at the input source.
    Noise { out: (usize, usize), src: String, scale: Scale, points: usize, from: f64, to: f64 },
    /// `.four 1k V(out)`: the harmonics of the last periods of a run in time.
    Four { freq: f64, harmonics: usize, periods: usize, outs: Vec<(usize, usize)> },
    /// `.tf V(out) V1`: gain, input resistance and output resistance at rest.
    Tf { out: (usize, usize), src: String },
}

#[derive(Debug, Clone, Default)]
pub struct Circuit {
    pub title: String,
    pub(crate) parts: Vec<Part>,
    /// Ground is 0.
    pub nodes: Vec<String>,
    /// The nodes inside a subcircuit or a part, by their number. A name with a point, such as 3.3V, says nothing of that.
    pub(crate) inner: BTreeSet<usize>,
    pub analyses: Vec<Analysis>,
    pub(crate) start_at: Vec<(usize, f64)>,
    pub temp_c: f64,
    /// A value is a formula of `temp`. Values are worked out once, at 27 °C, so the circuit is right at 27 only.
    pub(crate) of_temp: bool,
    /// Read, and not done. A person should know.
    pub notes: Vec<Fault>,
    /// The first of the notes that is of a value the person gave, that was not used and could change the result. No limit is
    /// held against such a run. A footprint or a material is a note only.
    pub unused: Option<Fault>,
    /// The files, models, subcircuits and functions that the parts of this circuit use.
    pub used: Vec<Used>,
    /// The parameters of the top level with their values, for the `.meas` lines that name them.
    pub params: Vec<(String, f64)>,
    /// `.tran ... startup`: the sources are turned on over the first 20 us, from a circuit in which every one of them is off.
    pub(crate) startup: bool,
}

/// Reads a file that a `.include` or `.lib` line names. `None` when it is not there or not allowed.
pub type Files<'a> = &'a dyn Fn(&str) -> Option<String>;

type Origin = Option<std::rc::Rc<str>>;

#[derive(Clone)]
struct Line {
    /// The line of the drawing's text, or of the `.include` line that brought this one in.
    n: usize,
    text: String,
    /// The file it was read from, and its own line there.
    from: Origin,
    at: usize,
}

#[derive(Clone)]
struct Sub {
    file: Origin,
    at: usize,
    ports: Vec<String>,
    defaults: Vec<(String, String)>,
    lines: Vec<Line>,
    models: HashMap<String, Model>,
    subs: HashMap<String, Sub>,
    /// Another subcircuit of this name stands further on, and is not used.
    twice: Option<String>,
}

#[derive(Clone)]
struct Model {
    name: String,
    kind: String,
    pairs: Vec<(String, String)>,
    line: usize,
    file: Origin,
    at: usize,
    /// PSpice's `AKO:`: the model that this one is like, but for what it says itself.
    like: Option<String>,
    /// PSpice's `DEV` and `LOT` behind a parameter.
    off: Vec<(String, Off)>,
    /// Another model of this name with other values stands further on, and is not used.
    twice: Option<String>,
}

/// How far a parameter of a model may be off, as PSpice writes it: `R=1 DEV=5% LOT=2%`. `DEV` is drawn for each part by
/// itself, `LOT` once for all parts of the model.
#[derive(Clone, Debug, Default, PartialEq)]
struct Off {
    dev: Option<Tolerance>,
    lot: Option<Tolerance>,
}

#[derive(Clone, Debug, PartialEq)]
struct Tolerance {
    /// "5%" of the value, or a number in its own unit.
    size: String,
    /// `DEV/GAUSS`: the number is one sigma. Without it every value inside is as likely.
    gauss: bool,
    /// A distribution of the netlist's own, which is not read.
    other: Option<String>,
}

type Env = BTreeMap<String, f64>;

impl Circuit {
    /// Reads a netlist. The first line is its title, as in every SPICE.
    pub fn parse(text: &str, files: Files) -> Result<Circuit, Vec<Fault>> {
        Circuit::parse_with(text, files, &[])
    }

    /// Reads a netlist with some parameters set from outside, as one step of a `.step` does: each takes the place of a
    /// `.param` of the same name, or is added.
    pub fn parse_with(text: &str, files: Files, set: &[(String, f64)]) -> Result<Circuit, Vec<Fault>> {
        OF_TEMP.set(false);
        let text = text.trim_start_matches('\u{feff}');
        let title = text.lines().next().unwrap_or_default().trim().trim_start_matches('*').trim().to_string();
        let mut faults = vec![];
        let mut lines = join(text.lines().enumerate().skip(1).map(|(i, l)| Line { n: i + 1, text: l.to_string(), from: None, at: i + 1 }));
        let mut read = vec![];
        let mut notes = vec![];
        include(&mut lines, files, 0, &mut faults, &mut notes, &mut 0, &mut read);
        // Nobody can tell which of the two is meant, so it is said: a power here and in ngspice, exclusive or in the others.
        if let Some(l) = lines.iter().find(|l| l.text.contains('^') && !l.text.to_ascii_lowercase().starts_with(".meas")) {
            notes.push(Fault::new(l.n, "", format!("^ is read as a power{}, as in ngspice. In LTspice and PSpice it can be the exclusive or. Write ** for a power, and every program reads the same", l.from.as_ref().map_or(String::new(), |f| format!(" ({f} line {})", l.at)))));
        }
        let mut used: Vec<Used> = read.into_iter().map(|name| Used { what: "file", name, kind: String::new(), file: None, line: 0 }).collect();
        used.extend(funcs(&mut lines, &mut faults));
        let mut b = Build { c: Circuit { title, nodes: vec!["0".into()], temp_c: 27., used, notes, ..Circuit::default() }, at: HashMap::from([("0".to_string(), 0), ("gnd".to_string(), 0)]), faults, currents: vec![], couplings: vec![], uses: 0, full: false, tnom: None, tran: None, globals: HashSet::new(), said: HashSet::new(), lots: HashMap::new() };
        let mut top = gather(lines, &mut b.faults);
        for (name, v) in set {
            // `2N2222(VAF)`: a parameter of a model, as `.step NPN 2N2222(VAF) ...` turns it.
            if let Some((model, key)) = name.split_once('(').map(|(m, k)| (m.trim().to_ascii_lowercase(), k.trim_end_matches(')').trim().to_ascii_lowercase())) {
                match top.models.get_mut(&model) {
                    Some(m) => {
                        let part = match m.kind.as_str() { "npn" | "pnp" => 'q', "d" => 'd', "njf" | "pjf" => 'j', "nmos" | "pmos" | "vdmos" => 'm', _ => ' ' };
                        m.pairs.retain(|p| plain_key(part, &p.0) != plain_key(part, &key));
                        m.pairs.push((key, format!("{v:e}")));
                    }
                    None => b.fault(0, name, format!("the .step turns the model {model}, which does not stand at the top level of this circuit or its files")),
                }
                continue;
            }
            top.defaults.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
            // Names in expressions are read in small letters, as `.param` writes them down.
            top.defaults.push((name.to_ascii_lowercase(), format!("{v:e}")));
        }
        let env = b.params(&top.defaults, &Env::new());
        b.c.params = env.iter().map(|(n, v)| (n.clone(), *v)).collect();
        globals(&top, &mut b.globals);
        b.controls(&top, &env);
        let scope = [&top];
        b.parts(&top, &scope, &env, "", &HashMap::new(), 0);
        b.analyses(&top, &env);
        b.join_currents();
        b.c.of_temp = OF_TEMP.get();
        let swept = b.c.analyses.iter().filter_map(|a| if let Analysis::Dc(s) = a { Some(s) } else { None }).flatten().filter(|s| s.what.eq_ignore_ascii_case("temp")).flat_map(|s| s.values.iter().copied());
        if let Some(f) = std::iter::once(b.c.temp_c).chain(swept).find_map(|t| b.c.not_at(t)) {
            b.faults.push(f);
        }
        if b.faults.is_empty() { Ok(b.c) } else { Err(b.faults) }
    }

    /// Why this circuit cannot be worked out at `t` degrees, when it cannot.
    pub(crate) fn not_at(&self, t: f64) -> Option<Fault> {
        (self.of_temp && t != 27.).then(|| Fault::new(0, "temp", format!("Not checked: a value in this circuit is a formula of temp, and Voltage works values out at 27 degrees only, so at {t} the circuit was not run and nothing was guessed. For a resistor, tc1= and tc2= are worked out at every temperature")))
    }

    /// Sets the DC value of a voltage or current source, as a step of `.step V1 ...` does. False when there is none.
    pub fn set_source(&mut self, name: &str, v: f64) -> bool {
        match self.parts.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
            Some(Part { kind: Kind::V(s) | Kind::I(s), .. }) => {
                s.dc = v;
                true
            }
            _ => false,
        }
    }

    /// The names of the parts that a sweep can turn.
    pub fn sources(&self) -> Vec<&str> {
        self.parts.iter().filter(|p| matches!(p.kind, Kind::V(_) | Kind::I(_))).map(|p| p.name.as_str()).collect()
    }

    pub fn part_names(&self) -> Vec<&str> {
        self.parts.iter().map(|p| p.name.as_str()).collect()
    }
}

/// Drops comments and joins the lines that begin with `+`.
fn join(lines: impl Iterator<Item = Line>) -> Vec<Line> {
    let mut out: Vec<Line> = vec![];
    for l in lines {
        let t = l.text.split(';').next().unwrap_or_default();
        let t = t.find(" $ ").map_or(t, |i| &t[..i]).trim();
        if t.is_empty() || t.starts_with('*') {
            continue;
        }
        match (t.strip_prefix('+'), out.last_mut()) {
            (Some(rest), Some(last)) => {
                last.text.push(' ');
                last.text.push_str(rest.trim());
            }
            (Some(_), None) => {}
            _ => out.push(Line { n: l.n, text: t.to_string(), from: l.from.clone(), at: l.at }),
        }
    }
    out
}

/// The text with the `+` lines of the commands in `heads` joined to their first line. Each that was joined leaves an empty
/// line, so the numbers of the lines stay. `.step` and `.meas` are taken out of the text before [`join`] sees it: without
/// this only their first line was read, and the rest went to the part above.
pub(crate) fn unfold(text: &str, heads: &[&str]) -> String {
    if !text.lines().any(|l| l.trim_start().starts_with('+')) {
        return text.to_string();
    }
    let (mut out, mut open): (Vec<String>, Option<usize>) = (vec![], None);
    for l in text.lines() {
        let t = l.trim();
        if let (Some(at), Some(rest)) = (open, t.strip_prefix('+')) {
            let head = &mut out[at];
            let end = head.split(';').next().unwrap_or_default().trim_end().len();
            head.truncate(end);
            head.push(' ');
            head.push_str(rest.split(';').next().unwrap_or_default().trim());
            out.push(String::new());
            continue;
        }
        if !t.is_empty() && !t.starts_with(['*', ';']) {
            let key = t.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
            // The first line is the title.
            open = (!out.is_empty() && heads.contains(&key.as_str())).then_some(out.len());
        }
        out.push(l.to_string());
    }
    out.join("\n") + "\n"
}

/// What people write beside a value that no simulator reads: `footprint=R_0603`, `X7R`.
fn says_nothing(word: &str) -> bool {
    ["footprint", "package", "case", "comment", "note", "description", "desc", "datasheet", "manufacturer", "vendor", "supplier", "mpn", "partnumber", "x7r", "x5r", "x7s", "x6s", "y5v", "z5u", "c0g", "cog", "np0", "npo", "smd", "tht"].contains(&word.to_ascii_lowercase().as_str())
}

/// The most files one netlist may read. Depth alone is no limit: a file that names itself thirty times is 30^9.
const MOST_INCLUDES: usize = 2000;

/// The name of a file without the folders before it, when it has some: `C:\\lib\\opa.lib` is `opa.lib`.
fn bare(name: &str) -> Option<&str> {
    let last = name.rsplit(['\\', '/']).next()?.trim();
    (last.len() < name.len() && !last.is_empty()).then_some(last)
}

/// Why a model file cannot be used although it was read: its maker encrypted it for one program.
fn encrypted(text: &str) -> bool {
    text.lines().take(400).any(|l| {
        let l = l.trim_start().to_ascii_lowercase();
        l.starts_with("$cdnencstart") || l.starts_with("* ltspice encrypted file") || l.starts_with(".protect") || l.starts_with("**$encrypted")
    })
}

fn include(lines: &mut Vec<Line>, files: Files, depth: usize, faults: &mut Vec<Fault>, notes: &mut Vec<Fault>, read: &mut usize, seen: &mut Vec<String>) {
    let mut out = vec![];
    // Inside a section of a library that nobody asked for.
    let mut skip = false;
    for l in std::mem::take(lines) {
        let key = l.text.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        if skip {
            skip = key != ".endl";
            continue;
        }
        if key == ".endl" {
            continue;
        }
        if !matches!(key.as_str(), ".include" | ".inc" | ".lib") {
            out.push(l);
            continue;
        }
        let rest = l.text[key.len()..].trim();
        let args = words(rest);
        let whole = rest.trim_matches(['"', '\'']).to_string();
        // A name with spaces in it, as LTspice writes a path, is one name.
        let (name, section) = if args.len() > 1 && files(&whole).is_some() { (whole, None) } else { (args.first().cloned().unwrap_or_default(), if key == ".lib" { args.get(1).cloned() } else { None }) };
        // PSpice's list of its own libraries, which every netlist of it names. A model that is missing then is said by its name.
        let own = |n: &str| n.eq_ignore_ascii_case("nom.lib") || bare(n).is_some_and(|b| b.eq_ignore_ascii_case("nom.lib"));
        if own(&name) && files(&name).is_none() && files("nom.lib").is_none() || key == ".lib" && name.is_empty() {
            notes.push(Fault::new(l.n, "", "nom.lib is the list of PSpice's own libraries, and is not here. Models that the circuit takes from it need a file beside the circuit"));
            continue;
        }
        if name.is_empty() {
            faults.push(Fault::new(l.n, "", format!("{key} needs the name of a file")));
            continue;
        }
        // In a library file, `.lib NAME` with no such file is the head of a section, as `.lib FILE NAME` asks for one.
        // A name with a point or a folder in it is a file that is missing, and that is said.
        if key == ".lib" && section.is_none() && depth > 0 && !name.contains(['.', '/', '\\']) && files(&name).is_none() {
            skip = true;
            continue;
        }
        if *read > MOST_INCLUDES {
            continue;
        }
        *read += 1;
        if depth > 8 || *read > MOST_INCLUDES {
            // Said once: nothing more is read after it.
            *read = MOST_INCLUDES + 1;
            faults.push(Fault::new(l.n, &name, "files include each other without end"));
            continue;
        }
        // A netlist from another computer names its files with their folders there. The copy beside the circuit is meant.
        let (mut name, mut found) = (name.clone(), files(&name));
        if found.is_none()
            && let Some(short) = bare(&name).map(String::from)
            && let Some(text) = files(&short)
        {
            notes.push(Fault::new(l.n, "", format!("{name} was not read: {short} beside the circuit was read in its place")));
            (name, found) = (short, Some(text));
        }
        match found {
            Some(text) if encrypted(&text) => faults.push(Fault::new(l.n, &name, format!("Not checked: {name} is encrypted by its maker for one program, so nobody else can read its models. Ask the maker for the plain SPICE model"))),
            Some(text) => {
                if !seen.contains(&name) {
                    seen.push(name.clone());
                }
                let from: Origin = Some(std::rc::Rc::from(name.as_str()));
                let mut more = join(text.lines().enumerate().map(|(i, t)| Line { n: l.n, text: t.to_string(), from: from.clone(), at: i + 1 }));
                // A model file may close with `.end`. That is the end of the file and not of the circuit that reads it.
                more.retain(|x| !x.text.split_whitespace().next().is_some_and(|k| k.eq_ignore_ascii_case(".end")));
                if let Some(wanted) = &section {
                    match pick(more, wanted) {
                        Some(m) => more = m,
                        None => {
                            faults.push(Fault::new(l.n, &name, format!("the file {name} has no section {wanted}, which `.lib {name} {wanted}` asks for")));
                            continue;
                        }
                    }
                }
                include(&mut more, files, depth + 1, faults, notes, read, seen);
                out.extend(more);
            }
            None => faults.push(Fault::new(l.n, &name, format!("the file {name} was not found beside the circuit. Put a copy of it in the folder of the circuit"))),
        }
    }
    *lines = out;
}

/// The words of a line, where a word in quotes is one word.
fn words(t: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote) = (vec![], String::new(), None::<char>);
    for c in t.chars() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            (c, None) if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            (c, _) => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The lines between `.lib NAME` and `.endl` of a library file. None when there is no such section.
fn pick(lines: Vec<Line>, name: &str) -> Option<Vec<Line>> {
    let (mut found, mut out) = (false, vec![]);
    for l in lines {
        let low = l.text.to_ascii_lowercase();
        let w = words(&low);
        if !found {
            found = w.len() == 2 && w[0] == ".lib" && w[1] == name.to_ascii_lowercase();
            continue;
        }
        if w.first().is_some_and(|k| k == ".endl") {
            return Some(out);
        }
        out.push(l);
    }
    found.then_some(out)
}

/// A function of `.func`: its arguments, and what it is.
struct Func {
    args: Vec<String>,
    body: String,
    from: Origin,
    at: usize,
}

/// The pieces of an expression: names, and everything else (numbers, signs, brackets) as they stand.
fn pieces(text: &str) -> Vec<(bool, String)> {
    let cs: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < cs.len() {
        let c = cs[i];
        let start = i;
        let name = c.is_alphabetic() || c == '_';
        if name {
            while i < cs.len() && (cs[i].is_alphanumeric() || matches!(cs[i], '_' | '$')) {
                i += 1;
            }
        } else if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit)) {
            // A number with its suffix, such as 1e3 or 4.7k, is not a name.
            i += 1;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '.' || (matches!(cs[i], '+' | '-') && matches!(cs[i - 1], 'e' | 'E') && cs[start..i].iter().all(|x| x.is_ascii_digit() || *x == '.' || matches!(x, 'e' | 'E')))) {
                i += 1;
            }
        } else {
            i += 1;
        }
        out.push((name, cs[start..i].iter().collect()));
    }
    out
}

/// Writes each call of a `.func` out where it stands, until none is left.
fn expand(text: &str, defs: &HashMap<String, &Func>, called: &mut Vec<String>) -> Result<String, String> {
    let mut text = text.to_string();
    for _ in 0..4000 {
        match call_once(&text, defs, called)? {
            Some(t) if t.len() < 200_000 => text = t,
            Some(_) => break,
            None => return Ok(text),
        }
    }
    Err("a .func calls itself without end".into())
}

/// Writes the first call of a `.func` in the text out. None when there is none.
fn call_once(text: &str, defs: &HashMap<String, &Func>, called: &mut Vec<String>) -> Result<Option<String>, String> {
    let parts = pieces(text);
    let mut before = String::new();
    for (i, (is_name, word)) in parts.iter().enumerate() {
        let def = if *is_name { defs.get(&word.to_ascii_lowercase()).copied() } else { None };
        // The bracket may stand after spaces.
        let open = (i + 1..parts.len()).find(|j| !parts[*j].1.trim().is_empty()).filter(|j| parts[*j].1 == "(");
        let (Some(def), Some(open)) = (def, open) else {
            before += word;
            continue;
        };
        let rest: String = parts[open..].iter().map(|p| p.1.as_str()).collect();
        let (mut level, mut end, mut args, mut cur) = (0usize, None, vec![], String::new());
        for (k, c) in rest.char_indices() {
            match c {
                '(' => {
                    level += 1;
                    if level > 1 {
                        cur.push(c);
                    }
                }
                ')' => {
                    level -= 1;
                    if level == 0 {
                        end = Some(k + 1);
                        break;
                    }
                    cur.push(c);
                }
                ',' if level == 1 => args.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            }
        }
        let Some(end) = end else { return Err(format!("the call of {word} has no closing bracket")) };
        if !(args.is_empty() && cur.trim().is_empty()) {
            args.push(cur);
        }
        if args.len() != def.args.len() {
            return Err(format!("{word} takes {} values and is given {}", def.args.len(), args.len()));
        }
        let body: String = pieces(&def.body).into_iter().map(|(n, t)| match def.args.iter().position(|a| n && a.eq_ignore_ascii_case(&t)) {
            Some(k) => format!("({})", args[k].trim()),
            None => t,
        }).collect();
        let key = word.to_ascii_lowercase();
        if !called.contains(&key) {
            called.push(key);
        }
        return Ok(Some(format!("{before}({body}){}", &rest[end..])));
    }
    Ok(None)
}

/// Takes the `.func` lines out of the circuit and writes every call of them out in the lines that are left.
/// Gives the functions that were called.
fn funcs(lines: &mut Vec<Line>, faults: &mut Vec<Fault>) -> Vec<Used> {
    // A function that a subcircuit defines is its own: two makers may both write a `.func f(x)`, and each means the one beside it.
    // So each is kept with the subcircuits around it, by their numbers.
    let mut defs: Vec<(Vec<usize>, String, Func)> = vec![];
    let (mut inside, mut subs): (Vec<usize>, usize) = (vec![], 0);
    let mut rest: Vec<(Vec<usize>, Line)> = vec![];
    for l in std::mem::take(lines) {
        let key = l.text.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        if !matches!(key.as_str(), ".func" | ".function") {
            if key == ".ends" {
                inside.pop();
            }
            rest.push((inside.clone(), l));
            if key == ".subckt" {
                subs += 1;
                inside.push(subs);
            }
            continue;
        }
        let text = l.text[key.len()..].trim();
        let (Some(open), Some(close)) = (text.find('('), text.find(')')) else {
            faults.push(Fault::new(l.n, ".func", ".func needs a name, its values in brackets and what it is, such as: .func twice(x) {2*x}"));
            continue;
        };
        let name = text[..open].trim().to_ascii_lowercase();
        let args: Vec<String> = text[open + 1..close].split(',').map(|a| a.trim().to_ascii_lowercase()).filter(|a| !a.is_empty()).collect();
        let body = text[close + 1..].trim().trim_start_matches('=').trim();
        let body = body.strip_prefix('{').and_then(|b| b.strip_suffix('}')).or_else(|| body.strip_prefix('\'').and_then(|b| b.strip_suffix('\''))).unwrap_or(body).trim().to_string();
        if name.is_empty() || body.is_empty() {
            faults.push(Fault::new(l.n, ".func", ".func needs a name and what it is, such as: .func twice(x) {2*x}"));
            continue;
        }
        defs.push((inside.clone(), name, Func { args, body, from: l.from.clone(), at: l.at }));
    }
    let mut used: Vec<Used> = vec![];
    if !defs.is_empty() {
        // Those that are seen from one place: the inner ones last, so that they count before one of the same name outside.
        defs.sort_by_key(|d| d.0.len());
        let mut seen: HashMap<Vec<usize>, HashMap<String, &Func>> = HashMap::new();
        for (at, l) in &mut rest {
            let here = seen.entry(at.clone()).or_insert_with(|| defs.iter().filter(|d| at.starts_with(&d.0)).map(|d| (d.1.clone(), &d.2)).collect());
            if here.is_empty() {
                continue;
            }
            let mut called = vec![];
            match expand(&l.text, here, &mut called) {
                Ok(t) => l.text = t,
                Err(e) => faults.push(Fault::new(l.n, "", e)),
            }
            for d in called.iter().filter_map(|k| Some((k, here.get(k)?))) {
                let u = Used { what: "function", name: format!("{}({})", d.0, d.1.args.join(",")), kind: String::new(), file: d.1.from.as_ref().map(|f| f.to_string()), line: d.1.at };
                if !used.contains(&u) {
                    used.push(u);
                }
            }
        }
    }
    *lines = rest.into_iter().map(|r| r.1).collect();
    used.sort_by(|a, b| a.name.cmp(&b.name));
    used
}

/// Sorts the lines of one level into parts, models and subcircuits.
fn gather(lines: Vec<Line>, faults: &mut Vec<Fault>) -> Sub {
    let mut s = Sub { file: None, at: 0, ports: vec![], defaults: vec![], lines: vec![], models: HashMap::new(), subs: HashMap::new(), twice: None };
    let mut it = lines.into_iter();
    while let Some(l) = it.next() {
        let low = l.text.to_ascii_lowercase();
        let key = low.split_whitespace().next().unwrap_or_default();
        match key {
            ".subckt" => {
                let (mut depth, mut inner) = (1, vec![]);
                for x in it.by_ref() {
                    let k = x.text.to_ascii_lowercase();
                    if k.starts_with(".subckt") {
                        depth += 1;
                    } else if k.starts_with(".ends") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    inner.push(x);
                }
                if depth != 0 {
                    faults.push(Fault::new(l.n, "", "this .subckt has no .ends"));
                }
                let mut sub = gather(inner, faults);
                (sub.file, sub.at) = (l.from.clone(), l.at);
                let (words, pairs) = split(&l.text);
                let Some(name) = words.get(1) else {
                    faults.push(Fault::new(l.n, "", "this .subckt has no name"));
                    continue;
                };
                sub.ports = words[2..].iter().filter(|w| !w.eq_ignore_ascii_case("params:")).map(|w| w.to_ascii_lowercase()).collect();
                let own = std::mem::replace(&mut sub.defaults, pairs);
                sub.defaults.extend(own);
                // The first of a name counts, as in ngspice. A file that is read twice is no second one.
                match s.subs.get_mut(&name.to_ascii_lowercase()) {
                    Some(first) if first.file == sub.file && first.at == sub.at => {}
                    Some(first) => _ = first.twice.get_or_insert_with(|| place_of(&sub.file, sub.at)),
                    None => _ = s.subs.insert(name.to_ascii_lowercase(), sub),
                }
            }
            ".model" => {
                match model_line(&l) {
                    Some(m) => match s.models.get_mut(&m.name.to_ascii_lowercase()) {
                        Some(first) if first.kind == m.kind && first.pairs == m.pairs && first.like == m.like && first.off == m.off => {}
                        Some(first) => _ = first.twice.get_or_insert_with(|| place_of(&m.file, m.at)),
                        None => _ = s.models.insert(m.name.to_ascii_lowercase(), m),
                    },
                    _ => faults.push(Fault::new(l.n, "", "a .model needs a name and a type, such as: .model 1N4148 D(Is=2.5n)")),
                }
            }
            ".param" | ".params" => match param_line(&l.text) {
                Ok(pairs) => s.defaults.extend(pairs),
                Err(e) => faults.push(Fault::new(l.n, "", e)),
            },
            ".end" => break,
            _ => s.lines.push(l),
        }
    }
    s
}

/// One `.model` line. None when it has no name or no type.
fn model_line(l: &Line) -> Option<Model> {
    let w = pieces_of(&model_list(&l.text));
    let word = |i: usize| w.get(i).filter(|x| *x != "=" && w.get(i + 1).is_none_or(|n| n != "="));
    let name = word(1)?.clone();
    let (mut i, mut like) = (2, None);
    // `.model Q2 AKO:Q1 NPN(BF=50)` and `.model Q2 AKO: Q1 NPN(BF=50)`
    if word(2)?.get(..4).is_some_and(|a| a.eq_ignore_ascii_case("ako:")) {
        i = 3;
        let mut of = w[2][4..].to_string();
        if of.is_empty() {
            of = word(3)?.clone();
            i = 4;
        }
        like = Some(of);
    }
    let kind = match (word(i), &like) {
        (Some(k), _) => {
            i += 1;
            k.to_ascii_lowercase()
        }
        (None, Some(_)) => String::new(),
        (None, None) => return None,
    };
    let (mut pairs, mut off): (Vec<(String, String)>, Vec<(String, Off)>) = (vec![], vec![]);
    while i < w.len() {
        let key = w[i].to_ascii_lowercase();
        let set = w.get(i + 1).is_some_and(|n| n == "=");
        let mut parts = key.split('/');
        let base = parts.next().unwrap_or_default();
        if let (true, Some(of)) = (matches!(base, "dev" | "lot"), pairs.last().map(|p| p.0.clone())) {
            let size = w.get(if set { i + 2 } else { i + 1 }).cloned().unwrap_or_default();
            i += if set { 3 } else { 2 };
            let mut t = Tolerance { size, gauss: false, other: None };
            for p in parts {
                match p {
                    "gauss" => t.gauss = true,
                    "uniform" => {}
                    // `LOT/1`: a group that several models share.
                    p => t.other = Some(p.to_string()),
                }
            }
            if off.last().is_none_or(|o| o.0 != of) {
                off.push((of, Off::default()));
            }
            if let Some((_, o)) = off.last_mut() {
                *(if base == "dev" { &mut o.dev } else { &mut o.lot }) = Some(t);
            }
        } else if set {
            pairs.push((key, w.get(i + 2).cloned().unwrap_or_default()));
            i += 3;
        } else {
            // A word that stands alone, such as LTspice's `pchan`, is a switch that is on.
            if key != "=" {
                pairs.push((key, "1".into()));
            }
            i += 1;
        }
    }
    Some(Model { name, kind, pairs, line: l.n, file: l.from.clone(), at: l.at, like, off, twice: None })
}

/// A `.model` line with the brackets of its parameter list made spaces: `D(Is=2n)` and `D (Is=2n)` are `D Is=2n`.
/// Brackets inside `{...}` or quotes belong to a formula and stay, so `Is={1n*(1+1)}` keeps its value.
fn model_list(text: &str) -> String {
    let (mut out, mut braces, mut quote) = (String::with_capacity(text.len()), 0usize, None::<char>);
    for c in text.chars() {
        match (c, quote) {
            ('\'' | '"', None) => {
                quote = Some(c);
                out.push(c);
            }
            (c, Some(q)) => {
                if c == q {
                    quote = None;
                }
                out.push(c);
            }
            ('{', None) => {
                braces += 1;
                out.push(c);
            }
            ('}', None) => {
                braces = braces.saturating_sub(1);
                out.push(c);
            }
            ('(' | ')', None) if braces == 0 => out.push(' '),
            (c, None) => out.push(c),
        }
    }
    out
}

/// The parameters of a `.param` line. A value goes on to the next `name =`, so `x = 1 + 2 y = 3` is 3 and 3. What
/// belongs to no parameter is an error: it was dropped before, and `x = 1 + 2` was 1.
fn param_line(text: &str) -> Result<Vec<(String, String)>, String> {
    let words = pieces_of(text);
    let words = words.get(1..).unwrap_or_default();
    let signs: Vec<usize> = (0..words.len()).filter(|i| words[*i] == "=").collect();
    let hint = "Write it as .param x=5 or .param x={1 + 2}";
    if signs.first().map_or(!words.is_empty(), |i| *i != 1) {
        return Err(format!("\"{}\" on this .param line was not understood. {hint}", words[..signs.first().copied().unwrap_or(words.len())].join(" ")));
    }
    let mut out = vec![];
    for (k, i) in signs.iter().enumerate() {
        let name = &words[i - 1];
        let end = signs.get(k + 1).map_or(words.len(), |n| n - 1);
        // `a >= 1` and `a == 1` have a sign that sets nothing.
        if end <= *i || !name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            return Err(format!("the = after \"{name}\" on this .param line was not understood. {hint}"));
        }
        let value = &words[i + 1..end];
        if value.is_empty() {
            return Err(format!("the parameter {name} has no value. {hint}"));
        }
        let value = match with_unit(value, 0) {
            Some((v, n)) if n == value.len() => v,
            _ => value.join(" "),
        };
        out.push((name.to_ascii_lowercase(), value));
    }
    Ok(out)
}

/// The words of a line, with `{...}`, `(...)` after a name and quotes kept whole, and its `name=value` pairs.
fn split(text: &str) -> (Vec<String>, Vec<(String, String)>) {
    let words = pieces_of(text);
    let (mut plain, mut pairs) = (vec![], vec![]);
    let mut i = 0;
    while i < words.len() {
        if words.get(i + 1).is_some_and(|w| w == "=") {
            pairs.push((words[i].to_ascii_lowercase(), words.get(i + 2).cloned().unwrap_or_default()));
            i += 3;
        } else {
            if words[i] != "=" {
                plain.push(words[i].clone());
            }
            i += 1;
        }
    }
    (plain, pairs)
}

/// The words of a line, and each `=` outside brackets as a word of its own.
fn pieces_of(text: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![];
    let (mut cur, mut depth, mut quote) = (String::new(), 0usize, false);
    for c in text.chars() {
        match c {
            '\'' | '"' => {
                quote = !quote;
                // SPICE writes an expression in braces or in quotes.
                cur.push(if quote { '{' } else { '}' });
            }
            '{' | '(' => {
                depth += 1;
                cur.push(c);
            }
            '}' | ')' => {
                depth = depth.saturating_sub(1);
                cur.push(c);
            }
            c if (c.is_whitespace() || c == ',') && depth == 0 && !quote => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            '=' if depth == 0 && !quote => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
                words.push("=".into());
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    // LTspice writes "" where nothing is set.
    words.retain(|w| w != "{}");
    words
}

struct Build {
    c: Circuit,
    at: HashMap<String, usize>,
    faults: Vec<Fault>,
    /// A part that needs the current of another: its place, the other's name, its line.
    currents: Vec<(usize, usize, String, usize)>,
    couplings: Vec<(String, usize, String, String, f64)>,
    /// How many times a subcircuit was written out.
    uses: usize,
    /// Set when the circuit is larger than is read. Nothing more is written out after it.
    full: bool,
    /// `.options tnom=`: the temperature at which models and resistors that do not say it were measured.
    tnom: Option<f64>,
    /// The step (0 when it is not given) and the end of the `.tran` line. A wave takes them for what it leaves out.
    tran: Option<(f64, f64)>,
    /// The nodes of `.global`, in small letters: one node each, also inside a subcircuit.
    globals: HashSet<String>,
    /// The models of which it was said what is not used, or that they stand twice.
    said: HashSet<String>,
    /// What was drawn for the `LOT` of a parameter of a model: the same for all its parts.
    lots: HashMap<String, Option<f64>>,
}

/// The most parts and uses of subcircuits a circuit may have once every subcircuit is written out, and the most
/// that is said against one. A subcircuit that uses the next one twice doubles at each level, so 30 levels would be
/// 2^30 parts (audit: netlist.rs, "expands about 2^31 times").
const MOST_PARTS: usize = 20_000;
const MOST_FAULTS: usize = 500;

impl Build {
    fn fault(&mut self, line: usize, about: &str, message: impl Into<String>) {
        self.faults.push(Fault::new(line, about, message));
    }

    /// Notes a value that was given and not used, and that could change the result.
    fn unused(&mut self, line: usize, about: &str, message: String) {
        let f = Fault::new(line, about, message);
        self.c.unused.get_or_insert_with(|| f.clone());
        self.c.notes.push(f);
    }

    /// Writes down that a model or a subcircuit was used, and where it stands.
    fn mark(&mut self, what: &'static str, name: &str, kind: &str, file: &Origin, line: usize) {
        if !self.c.used.iter().any(|u| u.what == what && u.name.eq_ignore_ascii_case(name)) {
            self.c.used.push(Used { what, name: name.to_string(), kind: kind.to_string(), file: file.as_ref().map(|f| f.to_string()), line });
        }
    }

    /// Says once that a second model or subcircuit of this name is not used.
    fn say_twice(&mut self, what: &str, name: &str, line: usize, first: &str, second: &Option<String>) {
        if let Some(second) = second
            && self.said.insert(format!("twice {what} {}", name.to_ascii_lowercase()))
        {
            self.c.notes.push(Fault::new(line, name, format!("the {what} {name} stands twice: {first} is used, and {second} is not")));
        }
    }

    /// A value of a model with what PSpice's `DEV` and `LOT` add to it in this run.
    fn drawn(&mut self, model: &Model, key: &str, x: f64, env: &Env, about: &str) -> f64 {
        let Some(off) = model.off.iter().find(|o| o.0 == key).map(|o| o.1.clone()) else { return x };
        let mut sum = 0.;
        for (t, lot) in [(off.dev, false), (off.lot, true)] {
            let Some(t) = t else { continue };
            if let Some(other) = &t.other
                && self.said.insert(format!("spread {} {key} {other}", model.name))
            {
                self.unused(model.line, about, format!("the tolerance of {key} in the model {} is of the kind {other}, which is not read: it is drawn evenly inside its range, and by itself", model.name));
            }
            let part = t.size.strip_suffix('%');
            let size = match value(part.unwrap_or(&t.size), env) {
                Ok(v) if v.is_finite() => if part.is_some() { x * v / 100. } else { v },
                _ => {
                    self.fault(model.line, about, format!("Not checked: the tolerance \"{}\" of {key} in the model {} was not read, so the circuit was not run and nothing was guessed", t.size, model.name));
                    continue;
                }
            };
            let by = if lot {
                let at = format!("{} {key}", model.name.to_ascii_lowercase());
                *self.lots.entry(at).or_insert_with(|| crate::expr::draw(t.gauss, if t.gauss { 3. } else { 1. }))
            } else {
                crate::expr::draw(t.gauss, if t.gauss { 3. } else { 1. })
            };
            sum += size * by.unwrap_or(0.);
        }
        x + sum
    }

    fn params(&mut self, pairs: &[(String, String)], outer: &Env) -> Env {
        let mut env = outer.clone();
        let mut left: Vec<&(String, String)> = pairs.iter().collect();
        // A parameter may use one that is written below it.
        while !left.is_empty() {
            let before = left.len();
            let mut why = vec![];
            left.retain(|(n, v)| match value(v, &env) {
                Ok(x) => {
                    env.insert(n.clone(), x);
                    false
                }
                Err(e) => {
                    why.push(format!("{n}: {e}"));
                    true
                }
            });
            if left.len() == before {
                for w in why {
                    self.fault(0, "", format!("parameter {w}"));
                }
                break;
            }
        }
        env
    }

    /// Notes the `name=value` pairs of a part that are read and not worked out, such as LTspice's `Rser` or a
    /// temperature coefficient. The answer is the one without them, and a person should know.
    fn left_out(&mut self, pairs: &[(String, String)], used: &[&str], line: usize, name: &str) {
        // LTspice writes what a part is rated for, and who makes it, beside its value. That changes no answer.
        let rating = |k: &str| ["v", "irms", "ipk", "pwr", "tol", "mfg", "pn", "type"].contains(&k);
        let nothing = |v: &str| parse_number(v) == Some(0.);
        let left: Vec<&str> = pairs.iter().filter(|p| !used.contains(&p.0.as_str()) && !rating(&p.0) && !nothing(&p.1)).map(|p| p.0.as_str()).collect();
        let (plain, left): (Vec<&str>, Vec<&str>) = left.into_iter().partition(|k| says_nothing(k));
        if !plain.is_empty() {
            self.c.notes.push(Fault::new(line, name, format!("{name} has {}, which says nothing to the simulator", plain.join(" and "))));
        }
        if !left.is_empty() {
            self.unused(line, name, format!("{name} has {}, which is not worked out yet, so the answer is the one without it", left.join(" and ")));
        }
    }

    fn node(&mut self, name: &str, prefix: &str, ports: &HashMap<String, usize>) -> usize {
        let low = name.to_ascii_lowercase();
        if let Some(&n) = ports.get(&low).or_else(|| self.at.get(&low).filter(|n| **n == 0)) {
            return n;
        }
        // A name that begins with $G_, or that a .global line names, is the same everywhere.
        let one = low.starts_with("$g_") || self.globals.contains(&low);
        let full = if one { low } else { format!("{prefix}{low}") };
        let shown = if one || prefix.is_empty() { name.to_string() } else { format!("{prefix}{name}") };
        let (nodes, inner) = (&mut self.c.nodes, &mut self.c.inner);
        *self.at.entry(full).or_insert_with(|| {
            nodes.push(shown);
            if !one && !prefix.is_empty() {
                inner.insert(nodes.len() - 1);
            }
            nodes.len() - 1
        })
    }

    fn num(&mut self, text: &str, env: &Env, line: usize, about: &str) -> f64 {
        match value(text, env) {
            Ok(v) if v.is_finite() => v,
            Ok(_) => {
                self.fault(line, about, format!("\"{text}\" is not a number a circuit can have"));
                0.
            }
            Err(e) => {
                self.fault(line, about, e);
                0.
            }
        }
    }

    /// The numbers of a model. Words such as the maker's name are not numbers and tell the solver nothing, so they are
    /// left out. A parameter the device reads, or any formula in braces or quotes, that gives no number is a fault on the
    /// line of the model: the model's default is never used in its place.
    fn model_params(&mut self, part: char, model: &Model, env: &Env, known: &[&str], about: &str) -> Params {
        let mut p = Params::new();
        for (k, v) in &model.pairs {
            let key = plain_key(part, k);
            match value(v, env) {
                Ok(x) if x.is_finite() => {
                    let x = self.drawn(model, k, x, env, about);
                    p.insert(key.to_string(), x);
                }
                Ok(_) => self.fault(model.line, about, format!("Not checked: the model on line {} gives {k} as \"{v}\", which is not a number a circuit can have, so the circuit was not run and nothing was guessed", model.line)),
                Err(e) => {
                    let formula = v.trim_start().starts_with(['{', '\'', '"']);
                    if formula || known.contains(&key) {
                        self.fault(model.line, about, format!("Not checked: the model on line {} gives {k} as \"{v}\", which was not read, so the circuit was not run and nothing was guessed: {e}", model.line));
                    }
                }
            }
        }
        if let Some(t) = self.tnom.filter(|_| known.contains(&"tnom")) {
            p.entry("tnom".into()).or_insert(t);
        }
        p
    }

    #[allow(clippy::too_many_lines)]
    fn parts(&mut self, sub: &Sub, scope: &[&Sub], env: &Env, prefix: &str, ports: &HashMap<String, usize>, depth: usize) {
        // What is said about a line of a file begins with the file and the line; this puts the last one back at the end.
        let _back = Here(HERE.with(|h| h.borrow().clone()));
        for l in &sub.lines {
            if self.full {
                return;
            }
            HERE.with(|h| *h.borrow_mut() = l.from.as_ref().map(|f| format!("{f} line {}: ", l.at)));
            let first = l.text.chars().next().unwrap_or(' ').to_ascii_lowercase();
            if first == '.' {
                // The cards of the top level are read by `analyses`. Inside a subcircuit nothing reads them, so a card that
                // is not known there must not be dropped without a word.
                let key = l.text.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
                if depth > 0 {
                    match key.as_str() {
                        ".global" | ".title" | ".backanno" | ".save" | ".probe" | ".probe64" | ".watch" | ".plot" | ".print" | ".width" | ".model" | ".param" | ".params" => {}
                        // A hint for the first guess only.
                        ".nodeset" => self.c.notes.push(Fault::new(l.n, &key, format!("{key} inside a subcircuit is not used, so this line did nothing"))),
                        ".options" | ".option" | ".opt" | ".temp" | ".ic" => self.unused(l.n, &key, format!("{key} inside a subcircuit is not used, so this line did nothing")),
                        _ => self.fault(l.n, &key, format!("Not checked: {key} inside a subcircuit is not worked out, so the circuit was not run and nothing was guessed")),
                    }
                }
                continue;
            }
            if self.c.parts.len() > MOST_PARTS || self.uses > MOST_PARTS || self.faults.len() > MOST_FAULTS {
                self.full = true;
                let why = if self.faults.len() > MOST_FAULTS { format!("more than {MOST_FAULTS} things are wrong with this circuit, so the rest was not read") } else { format!("this circuit has more than {MOST_PARTS} parts once every subcircuit is written out, which is more than is worked out") };
                self.fault(l.n, "", why);
                return;
            }
            // `VALUE{...}` and `TABLE{...}` without a space are two words all the same.
            let text = if matches!(first, 'e' | 'g') { loosen(&l.text) } else { l.text.clone() };
            let (w, pairs) = split(&text);
            let Some(raw) = w.first() else { continue };
            let name = if prefix.is_empty() { raw.clone() } else { format!("{prefix}{raw}") };
            if self.c.parts.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
                self.fault(l.n, &name, format!("two parts are called {name}"));
                continue;
            }
            let pair = |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.clone());
            let need = |n: usize| w.len() > n;
            let pins = |b: &mut Build, n: usize| -> Vec<usize> { w[1..=n].iter().map(|x| b.node(x, prefix, ports)).collect() };
            let short = |b: &mut Build, what: &str| b.fault(l.n, &name, format!("{name} needs {what}"));
            let place = self.c.parts.len();
            let put = |b: &mut Build, nodes: Vec<usize>, kind: Kind| b.c.parts.push(Part { name: name.clone(), line: l.n, nodes, kind, inner: !prefix.is_empty() });
            if matches!(first, 'e' | 'g') {
                match shaped(&text) {
                    None => {}
                    Some(Err(why)) => {
                        self.fault(l.n, &name, format!("{name}: {why}"));
                        continue;
                    }
                    Some(Ok(Shaped { out, input, how })) => {
                        let n: Vec<usize> = out.iter().map(|x| self.node(x, prefix, ports)).collect();
                        match how {
                            How::Table(points) => {
                                if let Some(f) = self.formula(&format!("table({input},{points})"), env, l.n, &name, prefix, ports, place) {
                                    put(self, n, if first == 'e' { Kind::Bv(f) } else { Kind::Bi(f) });
                                }
                            }
                            How::Laplace(h) => self.laplace(&input, &h, n, first == 'e', env, l.n, &name, prefix, ports),
                        }
                        continue;
                    }
                }
            }
            if matches!(first, 'e' | 'f' | 'g' | 'h') {
                for (k, v) in pairs.iter().filter(|p| matches!(p.0.as_str(), "laplace" | "table" | "freq" | "delay") || p.0 == "m" && parse_number(&p.1) != Some(1.)) {
                    self.fault(l.n, &name, format!("Not checked: {name} has {k}={v}, which is not worked out here, so the circuit was not run and nothing was guessed"));
                }
                self.left_out(&pairs, &["value", "vol", "cur", "m", "laplace", "table", "freq", "delay"], l.n, &name);
            }
            match first {
                'r' | 'c' | 'l' => {
                    // "R1 a b NOISELESS 1k": a model of a resistor before or after the value, as makers' op amps have it.
                    let own = (3..w.len().min(5)).find_map(|i| find_model(scope, &w[i]).filter(|m| matches!((first, m.kind.as_str()), ('r', "res" | "r") | ('c', "cap" | "c") | ('l', "ind" | "l"))).map(|m| (i, m)));
                    let mut w = w.clone();
                    let from_model = |b: &mut Build, k: &str| own.as_ref().and_then(|(_, m)| {
                        let text = m.pairs.iter().find(|p| p.0 == k)?.1.clone();
                        let x = b.num(&text, env, m.line, &name);
                        Some(b.drawn(m, k, x, env, &name))
                    });
                    let times = from_model(self, match first { 'r' => "r", 'c' => "c", _ => "l" }).unwrap_or(1.);
                    let warm = [from_model(self, "tc1"), from_model(self, "tc2"), from_model(self, "tnom")];
                    if let Some((i, m)) = &own {
                        w.remove(*i);
                        self.say_twice("model", &m.name, l.n, &place_of(&m.file, m.at), &m.twice);
                        let read: &[&str] = match first { 'r' => &["r", "tc1", "tc2", "tnom"], 'c' => &["c"], _ => &["l"] };
                        let left: Vec<&str> = m.pairs.iter().filter(|p| !read.contains(&p.0.as_str()) && value(&p.1, env).is_ok_and(|v| v != 0.))
                            // A resistor that is held at another temperature, as makers write one without noise, keeps its value when it has no
                            // coefficient. In .noise it still counts as one at the temperature of the circuit.
                            .filter(|p| !(p.0.starts_with("t_") && warm[..2].iter().all(|w| w.is_none_or(|v| v == 0.)) && !m.pairs.iter().any(|q| q.0 == "tce" && value(&q.1, env) != Ok(0.))))
                            .map(|p| p.0.as_str()).collect();
                        if !left.is_empty() && self.said.insert(m.name.to_ascii_lowercase()) {
                            self.unused(l.n, &name, format!("the model {} ({}) has values that are not used: {}", m.name, place_of(&m.file, m.at), left.join(", ")));
                        }
                    }
                    let (given, used) = match with_unit(&w, 3) {
                        Some((v, n)) => (Some(v), 3 + n),
                        None => (pair(match first { 'r' => "r", 'c' => "c", _ => "l" }), 3),
                    };
                    let (true, Some(given)) = (need(2), given) else {
                        short(self, "two nodes and a value");
                        continue;
                    };
                    let v = self.num(&given, env, l.n, &name) * times;
                    let also = |b: &mut Build, k: &str| pair(k).map(|t| b.num(&t, env, l.n, &name));
                    let (ic, many) = (also(self, "ic"), also(self, "m").unwrap_or(1.));
                    let (rser, rpar) = (also(self, "rser").unwrap_or(0.) / many, also(self, "rpar").map(|r| r / many));
                    let mut tc = [also(self, "tc1").or_else(|| also(self, "tc")).or(warm[0]).unwrap_or(0.), also(self, "tc2").or(warm[1]).unwrap_or(0.)];
                    for word in &w[used.min(w.len())..] {
                        let begins = word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
                        if pair("tc").is_some() && begins {
                            // `tc=0.004,0.0001`
                            tc[1] = self.num(word, env, l.n, &name);
                        } else if begins && !word.ends_with('%') {
                            self.fault(l.n, &name, format!("{name} has the value {given}, and after it {word}, which was not understood. Write a value in one piece and with a point, such as 4.7k"));
                        } else if !word.ends_with('%') {
                            let say = format!("{word} after the value of {name} is not used");
                            if says_nothing(word) { self.c.notes.push(Fault::new(l.n, &name, say)) } else { self.unused(l.n, &name, say) }
                        }
                    }
                    if !(many > 0.) {
                        self.fault(l.n, &name, format!("{name} has m={many}, and there must be more than none of it"));
                        continue;
                    }
                    self.left_out(&pairs, if first == 'r' { &["r", "m", "tc", "tc1", "tc2"] } else { &["c", "l", "ic", "m", "rser", "rpar"] }, l.n, &name);
                    if let Some(say) = misread(first, &given, &name) {
                        self.c.notes.push(Fault::new(l.n, &name, say));
                    }
                    if v < 0. {
                        self.c.notes.push(Fault::new(l.n, &name, format!("{name} is negative")));
                    }
                    let mut n = pins(self, 2);
                    let beside = |b: &mut Build, what: &str, n: Vec<usize>, r: f64| b.c.parts.push(Part { name: format!("{name}.{what}"), line: l.n, nodes: n, kind: Kind::R(Ohms::fixed(r)), inner: true });
                    if let (Some(r), true) = (rpar.filter(|r| *r != 0.), first != 'r') {
                        beside(self, "Rpar", n.clone(), r);
                    }
                    let kind = match first {
                        'r' if v == 0. => {
                            self.c.notes.push(Fault::new(l.n, &name, format!("{name} is 0 ohm, so it counts as 1 micro-ohm")));
                            Kind::R(Ohms::fixed(1e-6))
                        }
                        'r' => Kind::R(Ohms { r: v / many, tc, tnom: warm[2].or(self.tnom).unwrap_or(27.) }),
                        'c' => {
                            if rser != 0. {
                                let inner = self.node("inside", &format!("{name}."), &HashMap::new());
                                beside(self, "Rser", vec![inner, n[1]], rser);
                                n[1] = inner;
                            }
                            Kind::C { c: v * many, ic }
                        }
                        _ if v == 0. => {
                            self.fault(l.n, &name, format!("{name} is 0 henry"));
                            continue;
                        }
                        _ => Kind::L { l: v / many, rser, ic },
                    };
                    put(self, n, kind);
                }
                'k' => {
                    if w.len() < 4 {
                        short(self, "two inductors and a number from 0 to 1");
                        continue;
                    }
                    let k = self.num(&w[w.len() - 1], env, l.n, &name);
                    if !(-1.0..=1.0).contains(&k) {
                        self.fault(l.n, &name, "a coupling is between -1 and 1");
                    }
                    // `K1 L1 L2 L3 1` couples each with each.
                    let of = &w[1..w.len() - 1];
                    for (i, a) in of.iter().enumerate() {
                        for b in &of[i + 1..] {
                            self.couplings.push((name.clone(), l.n, format!("{prefix}{a}"), format!("{prefix}{b}"), k));
                        }
                    }
                }
                'v' | 'i' => {
                    if !need(2) {
                        short(self, "two nodes and a value");
                        continue;
                    }
                    let n = pins(self, 2);
                    let mut s = self.source(&w[3..], env, l.n, &name);
                    if let (Some(r), 'v') = (pair("rser"), first) {
                        s.rser = self.num(&r, env, l.n, &name);
                    }
                    // `DC=5` is `DC 5`: SPICE reads an equals sign as a space.
                    if let Some(v) = pair("dc") {
                        s.dc = self.num(&v, env, l.n, &name);
                    }
                    if let Some(v) = pair("ac") {
                        s.ac.0 = self.num(&v, env, l.n, &name);
                    }
                    self.left_out(&pairs, if first == 'v' { &["dc", "ac", "rser"] } else { &["dc", "ac"] }, l.n, &name);
                    put(self, n, if first == 'v' { Kind::V(s) } else { Kind::I(s) });
                }
                'e' | 'g' | 'f' | 'h' if w.get(3).is_some_and(|x| x.to_ascii_lowercase().starts_with("poly")) => {
                    let n = pins(self, 2);
                    match self.poly(&w[3..], first, env, l.n, &name, prefix, ports, place) {
                        Some(f) => put(self, n, if matches!(first, 'e' | 'h') { Kind::Bv(f) } else { Kind::Bi(f) }),
                        None => short(self, "after POLY(1) the two nodes it watches, or a source for F and H, and then the numbers"),
                    }
                }
                'e' | 'g' => {
                    // `E1 out 0 (in,0) 5`: the nodes may stand in brackets.
                    let w: Vec<String> = if w.iter().any(|x| x.eq_ignore_ascii_case("value")) { w.clone() } else { w.iter().flat_map(|x| flat(x)).collect() };
                    let need = |n: usize| w.len() > n;
                    let pins = |b: &mut Build, n: usize| -> Vec<usize> { w[1..=n].iter().map(|x| b.node(x, prefix, ports)).collect() };
                    let formula = pair("value").or_else(|| pair("vol")).or_else(|| pair("cur")).or_else(|| w.iter().position(|x| x.eq_ignore_ascii_case("value")).and_then(|i| w.get(i + 1).cloned()));
                    if let (true, Some(f)) = (need(2), formula) {
                        let n = pins(self, 2);
                        if let Some(f) = self.formula(&f, env, l.n, &name, prefix, ports, place) {
                            put(self, n, if first == 'e' { Kind::Bv(f) } else { Kind::Bi(f) });
                        }
                        continue;
                    }
                    if !need(5) {
                        short(self, "two nodes, the two nodes it watches, and a gain");
                        continue;
                    }
                    let n = pins(self, 4);
                    let g = self.num(&w[5], env, l.n, &name);
                    put(self, n[..2].to_vec(), if first == 'e' { Kind::E(n[2], n[3], g) } else { Kind::G(n[2], n[3], g) });
                }
                'f' | 'h' => {
                    if !need(4) {
                        short(self, "two nodes, the source whose current it watches, and a gain");
                        continue;
                    }
                    let n = pins(self, 2);
                    let g = self.num(&w[4], env, l.n, &name);
                    self.currents.push((place, usize::MAX, format!("{prefix}{}", w[3]), l.n));
                    put(self, n, if first == 'f' { Kind::F(0, g) } else { Kind::H(0, g) });
                }
                'b' => {
                    let (volts, f) = match (pair("v"), pair("i")) {
                        (Some(f), _) => (true, f),
                        (_, Some(f)) => (false, f),
                        _ => {
                            short(self, "V= or I= and a formula");
                            continue;
                        }
                    };
                    // The formula may hold spaces and signs, so it is taken from the line as written.
                    let f = l.text.split_once('=').map_or(f, |(_, r)| r.trim().to_string());
                    // LTspice writes `tripdv=`, `Rpar=` and others behind the formula.
                    let (f, more) = tail(&f);
                    let n = pins(self, 2);
                    let more_of = |k: &str| more.iter().find(|p| p.0 == k).map(|p| p.1.clone());
                    if let Some(m) = more_of("m").filter(|m| parse_number(m) != Some(1.)) {
                        self.fault(l.n, &name, format!("Not checked: {name} has m={m}, which is not worked out here, so the circuit was not run and nothing was guessed"));
                        continue;
                    }
                    // How finely the steps are taken there, which the solver decides here by itself.
                    self.left_out(&more, &["tripdv", "tripdt", "m", "rpar", "laplace", "nfft", "window", "mtol"], l.n, &name);
                    if let (Some(r), false) = (more_of("rpar"), volts) {
                        let r = self.num(&r, env, l.n, &name);
                        if r > 0. {
                            self.c.parts.push(Part { name: format!("{name}.Rpar"), line: l.n, nodes: n.clone(), kind: Kind::R(Ohms::fixed(r)), inner: true });
                        }
                    }
                    if let Some(h) = more_of("laplace") {
                        self.laplace(&f, &h, n, volts, env, l.n, &name, prefix, ports);
                        continue;
                    }
                    let place = self.c.parts.len();
                    if let Some(f) = self.formula(&f, env, l.n, &name, prefix, ports, place) {
                        put(self, n, if volts { Kind::Bv(f) } else { Kind::Bi(f) });
                    }
                }
                'd' | 'q' | 'm' | 'j' => {
                    let at_least = match first { 'd' => 2, 'q' | 'j' => 3, _ => 3 };
                    // The model is the last word that is a model's name; a transistor may have one node more.
                    let model = (at_least + 1..w.len()).rev().find_map(|i| Some((i, find_model(scope, &w[i])?)));
                    let Some((i, model)) = model else {
                        match w.last().filter(|_| w.len() > at_least + 1) {
                            Some(m) => self.fault(l.n, &name, format!("{name} uses the model {m}, which this circuit does not have. Add a .model line or a .lib file")),
                            None => short(self, "its nodes and the name of a model"),
                        }
                        continue;
                    };
                    if let Some(like) = &model.like {
                        self.fault(l.n, &name, format!("{name} uses the model {}, which is like {like} (AKO), and {like} is not in this circuit or its files", model.name));
                        continue;
                    }
                    self.say_twice("model", &model.name, l.n, &place_of(&model.file, model.at), &model.twice);
                    // `Q1 c b e [s] MODEL`: the brackets say that it is the substrate, and are no part of its name.
                    let n: Vec<usize> = w[1..i].iter().map(|x| self.node(if first == 'q' { x.trim_matches(['[', ']']) } else { x }, prefix, ports)).collect();
                    // OFF is a hint for the first guess, and says nothing about the answer.
                    let area = match w.get(i + 1).filter(|x| !x.eq_ignore_ascii_case("off")).cloned().or_else(|| pair("area")) {
                        Some(a) if first != 'm' => self.num(&a, env, l.n, &name),
                        _ => 1.,
                    } * pair("m").map_or(1., |m| self.num(&m, env, l.n, &name));
                    // So many in line, or a temperature of its own: another answer, and not a detail that is left out.
                    for (k, v) in pairs.iter().filter(|p| matches!(p.0.as_str(), "temp" | "dtemp" | "trise") || first == 'd' && p.0 == "n") {
                        let plain = if k == "n" { 1. } else { 0. };
                        if k == "temp" || parse_number(v) != Some(plain) {
                            self.fault(l.n, &name, format!("Not checked: {name} has {k}={v}, which is not worked out here, so the circuit was not run and nothing was guessed"));
                        }
                    }
                    let used: &[&str] = if first == 'm' { &["m", "w", "l", "ad", "as", "pd", "ps", "nrd", "nrs", "off", "temp", "dtemp", "trise"] } else { &["m", "area", "off", "n", "temp", "dtemp", "trise"] };
                    self.left_out(&pairs, used, l.n, &name);
                    self.mark("model", &model.name, &model.kind.to_ascii_uppercase(), &model.file, model.at);
                    let known = match (first, model.kind.as_str()) {
                        ('d', _) => Diode::NAMES,
                        ('q', _) => Bjt::NAMES,
                        ('j', _) => Jfet::NAMES,
                        (_, "vdmos") => Vdmos::NAMES,
                        _ => Mos::NAMES,
                    };
                    let p = self.model_params(first, &model, env, known, &name);
                    // Only level 1 is worked out. Another level has other equations, and its numbers would be wrong without a word.
                    if let Some(level) = p.get("level").copied().filter(|lv| *lv != 1. && !(first == 'm' && model.kind == "vdmos")) {
                        let what = match first { 'd' => "diode", 'q' => "bipolar transistor", 'j' => "JFET", _ => "MOSFET" };
                        self.fault(l.n, &name, format!("Not checked: {name} uses the model {} ({}) that is level {level} of a {what}. Voltage works out level 1 only, so the circuit was not run and nothing was guessed", model.name, place_of(&model.file, model.at)));
                        continue;
                    }
                    let mut left: Vec<&str> = p.keys().map(String::as_str).filter(|k| !known.contains(k) && !["level", "iave", "vpk", "vds", "ron", "qg", "type", "vceo", "icrating", "pchan", "nchan"].contains(k) && !says_no_more(first, k, &p)).collect();
                    left.sort_unstable();
                    if !left.is_empty() && self.said.insert(model.name.to_ascii_lowercase()) {
                        let say = format!("the model {} ({}) has values that are not used: {}", model.name, place_of(&model.file, model.at), left.join(", "));
                        self.unused(model.line, &name, say);
                    }
                    let size = |b: &mut Build, k: &str, or: f64| pair(k).map_or(or, |t| b.num(&t, env, l.n, &name));
                    let sign = if model.kind.starts_with('p') { -1. } else { 1. };
                    let kind = match (first, model.kind.as_str()) {
                        ('d', "d") => Kind::D { model: Diode::from_params(&p), area },
                        ('q', "npn" | "pnp") => Kind::Q { model: Box::new(Bjt::from_params(&p)), sign, area },
                        ('j', "njf" | "pjf") => Kind::J { model: Box::new(Jfet::from_params(&p)), sign, area },
                        ('m', "nmos" | "pmos") => {
                            let mut m = Mos::from_params(&p);
                            let mult = size(self, "m", 1.);
                            if !(mult > 0.) {
                                self.fault(l.n, &name, format!("{name} has m={mult}, and there must be more than none of it"));
                                continue;
                            }
                            // So many side by side have the series resistance of one, divided by their number.
                            for r in [&mut m.rd, &mut m.rs, &mut m.rsh] {
                                *r /= mult;
                            }
                            let s = MosSize { w: size(self, "w", m.w) * mult, l: size(self, "l", m.l), ad: size(self, "ad", 0.) * mult, r#as: size(self, "as", 0.) * mult, pd: size(self, "pd", 0.) * mult, ps: size(self, "ps", 0.) * mult, nrd: size(self, "nrd", 0.), nrs: size(self, "nrs", 0.) };
                            Kind::M { model: Box::new(m), sign, size: s }
                        }
                        ('m', "vdmos") => {
                            if !(area > 0.) {
                                self.fault(l.n, &name, format!("{name} has m={area}, and there must be more than none of it"));
                                continue;
                            }
                            let sign = if model.pairs.iter().any(|p| p.0 == "pchan") || w_has(&model, "pchan") { -1. } else { 1. };
                            let mut v = Vdmos::from_params(&p);
                            v.side_by_side(area);
                            Kind::Vd { model: Box::new(v), sign }
                        }
                        (_, k) => {
                            self.fault(l.n, &name, format!("{name} uses a model of the type {k}, which is not for this part"));
                            continue;
                        }
                    };
                    let mut n = n;
                    if matches!(kind, Kind::M { .. }) && n.len() == 3 {
                        // A body that is not drawn is tied to the source.
                        n.push(n[2]);
                    }
                    put(self, n, kind);
                }
                's' | 'w' => {
                    let m = if first == 's' { 5 } else { 4 };
                    let Some(model) = w.get(m).and_then(|x| find_model(scope, x)) else {
                        self.fault(l.n, &name, format!("{name} needs a switch model. Add: .model MYSW SW(Ron=1 Roff=1Meg Vt=0.5)"));
                        continue;
                    };
                    self.mark("model", &model.name, &model.kind.to_ascii_uppercase(), &model.file, model.at);
                    if !matches!((first, model.kind.as_str()), ('s', "sw" | "vswitch") | ('w', "csw" | "iswitch")) {
                        self.fault(l.n, &name, format!("{name} uses a model of the type {}, which is not for this part. A switch by a voltage has SW(Vt= Vh=), one by a current has CSW(It= Ih=)", model.kind));
                        continue;
                    }
                    self.say_twice("model", &model.name, l.n, &place_of(&model.file, model.at), &model.twice);
                    let mut p = self.model_params(first, &model, env, Switch::NAMES, &name);
                    let mut left: Vec<&str> = p.keys().map(String::as_str).filter(|k| !Switch::NAMES.contains(k)).collect();
                    left.sort_unstable();
                    if !left.is_empty() && self.said.insert(model.name.to_ascii_lowercase()) {
                        self.unused(model.line, &name, format!("the model {} ({}) has values that are not used: {}", model.name, place_of(&model.file, model.at), left.join(", ")));
                    }
                    // PSpice says at what it is on and at what it is off, and its resistance slides between the two. What a
                    // VSWITCH leaves out is PSpice's: on at 1 V, off at 0 V, 1 ohm and 1 megohm.
                    let (on, off, at, wide) = if first == 's' { ("von", "voff", "vt", "vh") } else { ("ion", "ioff", "it", "ih") };
                    let has = |p: &Params, k: &str| p.contains_key(k);
                    if has(&p, on) || has(&p, off) || matches!(model.kind.as_str(), "vswitch" | "iswitch") && !has(&p, at) && !has(&p, wide) {
                        if has(&p, at) || has(&p, wide) {
                            self.fault(l.n, &name, format!("Not checked: the switch model {} has both {on} or {off} and {at} or {wide}. They say the same in two ways, so nothing was guessed. Keep one of them", model.name));
                            continue;
                        }
                        for (k, v) in [(on, if first == 's' { 1. } else { 1e-3 }), (off, 0.), ("ron", 1.), ("roff", 1e6)] {
                            p.entry(k.into()).or_insert(v);
                        }
                        if p[on] == p[off] {
                            self.fault(l.n, &name, format!("the switch model {} is on and off at the same {}, so it is never one of them", model.name, p[on]));
                            continue;
                        }
                    }
                    let mut model = Switch::from_params(&p);
                    (model.ron, model.roff) = (model.ron.max(1e-6), model.roff.max(1e-6));
                    if first == 's' {
                        let n = pins(self, 4);
                        put(self, n[..2].to_vec(), Kind::S { model, p: n[2], n: n[3] });
                    } else {
                        let n = pins(self, 2);
                        self.currents.push((place, usize::MAX, format!("{prefix}{}", w[3]), l.n));
                        put(self, n, Kind::W { model, by: 0 });
                    }
                }
                'x' => {
                    let w: Vec<String> = w.iter().filter(|x| !x.eq_ignore_ascii_case("params:")).cloned().collect();
                    let Some(which) = w.last().filter(|_| w.len() > 1) else { continue };
                    let Some(inner) = scope.iter().rev().find_map(|s| s.subs.get(&which.to_ascii_lowercase())) else {
                        self.fault(l.n, &name, format!("{name} uses the subcircuit {which}, which this circuit does not have. Add its .subckt or a .lib file"));
                        continue;
                    };
                    let outside = &w[1..w.len() - 1];
                    if outside.len() != inner.ports.len() {
                        self.fault(l.n, &name, format!("{which} has {} pins and {name} connects {}", inner.ports.len(), outside.len()));
                        continue;
                    }
                    // A subcircuit that is being written out cannot be used inside itself, at any depth.
                    if depth > 30 || scope.iter().any(|s| std::ptr::eq(*s, inner)) {
                        self.fault(l.n, &name, format!("{which} holds itself without end"));
                        continue;
                    }
                    self.uses += 1;
                    self.mark("subcircuit", which, "", &inner.file, inner.at);
                    self.say_twice("subcircuit", which, l.n, &place_of(&inner.file, inner.at), &inner.twice);
                    let map: HashMap<String, usize> = inner.ports.iter().zip(outside).map(|(p, o)| (p.clone(), self.node(o, prefix, ports))).collect();
                    // A setting of the call that nothing inside declares or reads changes nothing, and that is said.
                    if !pairs.is_empty() {
                        let mut read = HashSet::new();
                        names_read(inner, scope, &mut vec![], &mut read);
                        let unread: Vec<(String, String)> = pairs.iter().filter(|p| !inner.defaults.iter().any(|d| d.0.eq_ignore_ascii_case(&p.0)) && !read.contains(&p.0)).cloned().collect();
                        self.left_out(&unread, &[], l.n, &name);
                    }
                    let mut given = env.clone();
                    for (k, v) in &pairs {
                        let v = self.num(v, env, l.n, &name);
                        given.insert(k.clone(), v);
                    }
                    let defaults: Vec<_> = inner.defaults.iter().filter(|(k, _)| !pairs.iter().any(|p| p.0 == *k)).cloned().collect();
                    let env = self.params(&defaults, &given);
                    let mut scope = scope.to_vec();
                    scope.push(inner);
                    self.parts(inner, &scope, &env, &format!("{name}."), &map, depth + 1);
                }
                't' | 'o' | 'u' => self.fault(l.n, &name, "transmission lines are not worked out yet"),
                'a' => self.fault(l.n, &name, "LTspice's own logic parts are not worked out yet"),
                c => self.fault(l.n, &name, format!("no part begins with the letter {}", c.to_uppercase())),
            }
        }
    }

    fn source(&mut self, w: &[String], env: &Env, line: usize, name: &str) -> Source {
        let mut s = Source { dc: 0., ac: (0., 0.), wave: Wave::None, rser: 0. };
        let mut i = 0;
        let mut has_dc = false;
        while i < w.len() {
            let low = w[i].to_ascii_lowercase();
            let (head, inside) = match low.find('(') {
                Some(p) if !low.starts_with('{') && low.ends_with(')') => (low[..p].to_string(), Some(w[i][p + 1..w[i].len() - 1].to_string())),
                _ => (low.clone(), None),
            };
            match head.as_str() {
                "dc" => {
                    if let Some((v, n)) = with_unit(w, i + 1) {
                        s.dc = self.num(&v, env, line, name);
                        has_dc = true;
                        i += n;
                    }
                }
                "ac" => {
                    let next = |k: usize| w.get(k).and_then(|t| value(t, env).ok());
                    s.ac.0 = 1.;
                    if let Some(m) = next(i + 1) {
                        s.ac.0 = m;
                        i += 1;
                        if let Some(p) = next(i + 1) {
                            s.ac.1 = p;
                            i += 1;
                        }
                    }
                }
                "pulse" | "sin" | "sine" | "exp" | "sffm" | "pwl" => {
                    let args = match inside {
                        Some(a) => split(&a).0,
                        // `PULSE (0 5 ...)` and `PULSE 0 5 ...`
                        None => {
                            let rest = w[i + 1..].join(" ");
                            i = w.len();
                            split(rest.trim().trim_start_matches('(').trim_end_matches(')')).0
                        }
                    };
                    let mut v: Vec<f64> = args.iter().map(|a| self.num(a, env, line, name)).collect();
                    if let Some(f) = args.get(2).filter(|f| matches!(head.as_str(), "sin" | "sine") && milli_hertz(f)) {
                        self.c.notes.push(Fault::new(line, name, format!("the frequency of {name} is {f}, and M is milli in a circuit file, so that is thousandths of a hertz. Write Meg for millions")));
                    }
                    if head == "pwl" {
                        self.counted_on(&args, &mut v, line, name);
                    }
                    s.wave = self.wave(&head, &v, line, name);
                }
                "rser" | "cpar" | "tc" => {}
                _ if !has_dc => {
                    let (v, n) = with_unit(w, i).unwrap_or_default();
                    s.dc = self.num(&v, env, line, name);
                    has_dc = true;
                    i += n - 1;
                }
                _ => self.fault(line, name, format!("\"{}\" was not understood", w[i])),
            }
            i += 1;
        }
        if !has_dc {
            s.dc = s.wave.at(0.).unwrap_or(0.);
        }
        s
    }

    /// LTspice counts a time of PWL that is written with a plus sign from the point before it: `PWL(0 0 +1m 5 +1m 0)` ends at 2 ms.
    fn counted_on(&mut self, args: &[String], v: &mut [f64], line: usize, name: &str) {
        let mut any = false;
        for i in (2..v.len()).step_by(2) {
            if args.get(i).is_some_and(|a| a.starts_with('+')) {
                v[i] += v[i - 2];
                any = true;
            }
        }
        if any {
            self.c.notes.push(Fault::new(line, name, format!("the times of {name} that begin with + are counted from the point before them, as in LTspice")));
        }
    }

    fn wave(&mut self, kind: &str, v: &[f64], line: usize, name: &str) -> Wave {
        let g = |i: usize, or: f64| v.get(i).copied().unwrap_or(or);
        match kind {
            "pulse" => {
                let rise = self.edge(v, 3, "rise", line, name);
                // Without a width it never falls.
                let fall = if v.len() > 5 { self.edge(v, 4, "fall", line, name) } else { g(4, 0.) };
                Wave::Pulse([g(0, 0.), g(1, 0.), g(2, 0.), rise, fall, g(5, f64::INFINITY), g(6, f64::INFINITY), g(7, 0.)])
            }
            "sin" | "sine" => {
                let f = self.left_to_run(v, 2, "frequency", false, line, name);
                Wave::Sin([g(0, 0.), g(1, 0.), f, g(3, 0.), g(4, 0.), g(5, 0.), g(6, 0.)])
            }
            "exp" => {
                let td1 = g(2, 0.);
                // The manual of ngspice gives 0.0 s for a TD1 that is left out (section 4.1.3); the program does otherwise.
                if td1 == 0. && self.tran.is_some() {
                    self.c.notes.push(Fault::new(line, name, format!("the TD1 of {name} is 0, so it rises from 0 s on, as the manual of ngspice has it. The program ngspice 45.2 begins one step of .tran later")));
                }
                let tau1 = self.left_to_run(v, 3, "TAU1", true, line, name);
                let td2 = if v.get(4).is_some_and(|t| *t != 0.) { v[4] } else { td1 + self.left_to_run(v, 4, "TD2 - TD1", true, line, name) };
                let tau2 = self.left_to_run(v, 5, "TAU2", true, line, name);
                Wave::Exp([g(0, 0.), g(1, 0.), td1, tau1.max(1e-15), td2, tau2.max(1e-15)])
            }
            "sffm" => {
                if v.len() < 5 && self.tran.is_some() {
                    self.fault(line, name, format!("Not checked: SFFM of {name} gives {} of its five numbers, and programs differ in what they take for the others, so nothing was guessed. Write all five: SFFM(offset amplitude carrier index signal)", v.len()));
                }
                Wave::Sffm([g(0, 0.), g(1, 0.), g(2, 0.), g(3, 0.), g(4, 0.)])
            }
            _ => {
                let p: Vec<(f64, f64)> = v.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
                if p.is_empty() || v.len() % 2 != 0 {
                    self.fault(line, name, "PWL needs pairs: a time, then a value");
                } else if p.windows(2).any(|w| w[1].0 < w[0].0) {
                    self.fault(line, name, "the times in PWL must grow");
                }
                Wave::Pwl(if p.is_empty() { vec![(0., 0.)] } else { p })
            }
        }
    }

    /// The rise or fall time of a pulse. One that is left out is the step of `.tran`, as in SPICE. A 0 that is written
    /// stays 0, and that ngspice does otherwise is said.
    fn edge(&mut self, v: &[f64], i: usize, what: &str, line: usize, name: &str) -> f64 {
        let step = self.tran.map_or(0., |t| t.0);
        let (time, say) = match v.get(i) {
            Some(x) if *x != 0. || step <= 0. => return *x,
            None if step <= 0. => return 0.,
            Some(_) => (0., format!("the {what} time of {name} is 0 and is kept so. ngspice takes the step of .tran for a 0")),
            None => (step, format!("{name} does not give its {what} time, so it is {}, the step of .tran, as in ngspice", crate::units::eng(step, "s"))),
        };
        self.c.notes.push(Fault::new(line, name, say));
        time
    }

    /// A number of a wave that SPICE takes from the `.tran` line when it is left out or 0: the step, or one over the end.
    /// What was taken is said, and a step that `.tran` does not give is never guessed.
    fn left_to_run(&mut self, v: &[f64], i: usize, what: &str, step: bool, line: usize, name: &str) -> f64 {
        if let Some(x) = v.get(i).filter(|x| **x != 0.) {
            return *x;
        }
        let taken = match self.tran {
            // Without a run in time only the value at 0 counts, and none of these numbers changes that.
            None => return 1e-9,
            Some((0., _)) if step => {
                self.fault(line, name, format!("{name} does not give {what}. SPICE takes the step of .tran for it, and this .tran gives none. Write {what} in the source, or the step, such as .tran 1u 5m"));
                return 1e-9;
            }
            Some((dt, _)) if step => dt,
            Some((_, end)) => 1. / end,
        };
        let (from, unit) = if step { ("the step of .tran", "s") } else { ("one period in the whole run", "Hz") };
        self.c.notes.push(Fault::new(line, name, format!("{name} does not give {what}, so it is {}, {from}, as in ngspice", crate::units::eng(taken, unit))));
        taken
    }

    /// SPICE's old way to write a formula: `POLY(2) a 0 b 0 1 2 3` is 1 + 2·V(a) + 3·V(b), and after those come the
    /// squares and products, then the cubes.
    #[allow(clippy::too_many_arguments)]
    fn poly(&mut self, w: &[String], first: char, env: &Env, line: usize, name: &str, prefix: &str, ports: &HashMap<String, usize>, place: usize) -> Option<Formula> {
        let flat: Vec<String> = w.join(" ").replace(['(', ')', ','], " ").split_whitespace().skip(1).map(String::from).collect();
        let many = flat.first()?.parse::<usize>().ok().filter(|n| (1..=50).contains(n))?;
        let each = if matches!(first, 'e' | 'g') { 2 } else { 1 };
        let numbers = flat.get(1 + many * each..).filter(|n| !n.is_empty())?;
        let mut inputs = vec![];
        for i in 0..many {
            if each == 2 {
                let (a, b) = (self.node(&flat[1 + 2 * i], prefix, ports), self.node(&flat[2 + 2 * i], prefix, ports));
                inputs.push(Input::Volt(a, b));
            } else {
                self.currents.push((place, i, format!("{prefix}{}", flat[1 + i]), line));
                inputs.push(Input::Cur(0));
            }
        }
        let mut p: Vec<f64> = numbers.iter().map(|t| self.num(t, env, line, name)).collect();
        if many == 1 && p.len() == 1 {
            // One number alone is a gain and not a fixed value.
            p.insert(0, 0.);
        }
        let mut expr = Expr::Num(p[0]);
        let mut of: Vec<usize> = vec![];
        for c in &p[1..] {
            // The next product: the last factor that can still grow does, and those after it begin there.
            match of.iter().rposition(|i| i + 1 < many) {
                Some(k) => {
                    let to = of[k] + 1;
                    of[k..].fill(to);
                }
                None => of = vec![0; of.len() + 1],
            }
            if *c != 0. {
                let term = of.iter().fold(Expr::Num(*c), |e, i| Expr::Bin(Op::Mul, Box::new(e), Box::new(Expr::Var(*i))));
                expr = Expr::Bin(Op::Add, Box::new(expr), Box::new(term));
            }
        }
        Some(Formula { expr, inputs })
    }

    #[allow(clippy::too_many_arguments)]
    fn formula(&mut self, text: &str, env: &Env, line: usize, name: &str, prefix: &str, ports: &HashMap<String, usize>, place: usize) -> Option<Formula> {
        // Braces are read as brackets by the parser. Taking them off the ends broke "V(a)*{g}".
        let text = text.trim();
        let e = match Expr::parse(text) {
            Ok(e) => e,
            Err(e) => {
                self.fault(line, name, e);
                return None;
            }
        };
        let mut inputs: Vec<Input> = vec![];
        let bound = e.rewrite(&mut |x| -> Result<Option<Expr>, String> {
            Ok(Some(match x {
                Expr::Name(n) => match env.get(n) {
                    Some(v) => Expr::Num(*v),
                    None => return Ok(None),
                },
                Expr::Volt(a, b) => {
                    let a = self.node(a, prefix, ports);
                    let b = b.as_ref().map_or(0, |b| self.node(b, prefix, ports));
                    inputs.push(Input::Volt(a, b));
                    Expr::Var(inputs.len() - 1)
                }
                Expr::Cur(p) => {
                    inputs.push(Input::Cur(0));
                    self.currents.push((place, inputs.len() - 1, format!("{prefix}{p}"), line));
                    Expr::Var(inputs.len() - 1)
                }
                _ => return Ok(None),
            }))
        });
        let expr = match bound {
            Ok(e) => e,
            Err(e) => {
                self.fault(line, name, e);
                return None;
            }
        };
        // Tried once now, so a wrong name is said with its line and not in the middle of a run.
        let zeros = vec![0.1; inputs.len()];
        if let Err(e) = eval(&expr, &Inputs { vars: &zeros, seed: None, time: 0., temp_c: 27. }) {
            self.fault(line, name, e);
            return None;
        }
        Some(Formula { expr, inputs })
    }

    /// A source that follows a formula through a transfer function, `LAPLACE {V(in)} = {1/(1+s*1m)}`: written out as a chain
    /// of integrators, so that it holds at rest, over frequency and in time alike. With H = B(s)/A(s) and X = U/A, the
    /// voltages of the chain are X, s'X, s'^2 X ..., where s' is s over one frequency between the poles, so that no number in
    /// it is far larger than the others.
    #[allow(clippy::too_many_arguments)]
    fn laplace(&mut self, input: &str, transfer: &str, out: Vec<usize>, volts: bool, env: &Env, line: usize, name: &str, prefix: &str, ports: &HashMap<String, usize>) {
        let read = Expr::parse(transfer).and_then(|e| ratio(&e, env));
        let (top, under) = match read {
            Ok(r) => r,
            Err(why) => return self.fault(line, name, format!("Not checked: the transfer function of {name} was not worked out: {why}. The circuit was not run and nothing was guessed")),
        };
        let n = under.len() - 1;
        if under.iter().all(|v| *v == 0.) || top.len() > under.len() {
            return self.fault(line, name, format!("Not checked: the transfer function of {name} has more powers of s above the line than below, so its gain grows without end. Add a pole far above the frequencies that you look at"));
        }
        if under[0] == 0. {
            return self.fault(line, name, format!("Not checked: the transfer function of {name} has no end to its gain at rest, as 1/s has none. Write a very slow pole in its place, such as 1/(s+1m)"));
        }
        // The input, as a node of its own.
        let place = self.c.parts.len();
        let Some(f) = self.formula(input, env, line, name, prefix, ports, place) else { return };
        let inside = |b: &mut Build, what: &str| b.node(what, &format!("{name}."), &HashMap::new());
        let u = inside(self, "#in");
        let add = |b: &mut Build, what: String, nodes: Vec<usize>, kind: Kind| b.c.parts.push(Part { name: format!("{name}.{what}"), line, nodes, kind, inner: true });
        add(self, "in".into(), vec![u, 0], Kind::Bv(f));
        let w = if n == 0 { 1. } else { (under[0] / under[n]).abs().powf(1. / n as f64) };
        let scaled = |p: &[f64], k: usize| p.get(k).copied().unwrap_or(0.) * w.powi(k as i32);
        let last = scaled(&under, n);
        let x: Vec<usize> = (0..n).map(|k| inside(self, &format!("#x{k}"))).collect();
        for k in 0..n {
            add(self, format!("C{k}"), vec![x[k], 0], Kind::C { c: 1. / w, ic: None });
            // It only gives the node a way to ground: a million million times smaller than what flows there.
            add(self, format!("R{k}"), vec![x[k], 0], Kind::R(Ohms::fixed(1e12)));
            if k + 1 < n {
                add(self, format!("G{k}"), vec![0, x[k]], Kind::G(x[k + 1], 0, 1.));
            }
        }
        if n > 0 {
            add(self, "Gin".into(), vec![0, x[n - 1]], Kind::G(u, 0, 1. / last));
            for k in 0..n {
                add(self, format!("Gb{k}"), vec![0, x[n - 1]], Kind::G(x[k], 0, -scaled(&under, k) / last));
            }
        }
        // B(s) X, with s'^n X from the equation of the last integrator.
        let through = scaled(&top, n) / last;
        let mut inputs = vec![Input::Volt(u, 0)];
        let mut expr = Expr::Bin(Op::Mul, Box::new(Expr::Num(through)), Box::new(Expr::Var(0)));
        for (k, node) in x.iter().enumerate() {
            inputs.push(Input::Volt(*node, 0));
            let part = Expr::Bin(Op::Mul, Box::new(Expr::Num(scaled(&top, k) - through * scaled(&under, k))), Box::new(Expr::Var(k + 1)));
            expr = Expr::Bin(Op::Add, Box::new(expr), Box::new(part));
        }
        let f = Formula { expr, inputs };
        self.c.parts.push(Part { name: name.to_string(), line, nodes: out, kind: if volts { Kind::Bv(f) } else { Kind::Bi(f) }, inner: !prefix.is_empty() });
    }

    /// Finds the parts whose current another part watches, once all of them are known.
    fn join_currents(&mut self) {
        for (place, input, name, line) in std::mem::take(&mut self.currents) {
            let found = self.c.parts.iter().position(|p| p.name.eq_ignore_ascii_case(&name));
            let ok = found.filter(|i| matches!(self.c.parts[*i].kind, Kind::V(_) | Kind::L { .. } | Kind::E(..) | Kind::H(..) | Kind::Bv(_)));
            let me = self.c.parts.get(place).map(|p| p.name.clone()).unwrap_or_default();
            let Some(i) = ok else {
                let why = if found.is_some() { format!("{me} watches the current of {name}. That works for a voltage source. Put a source of 0 V in line with {name} and watch that") } else { format!("{me} watches the current of {name}, which is not in the circuit") };
                self.fault(line, &me, why);
                continue;
            };
            match self.c.parts.get_mut(place).map(|p| &mut p.kind) {
                Some(Kind::F(at, _) | Kind::H(at, _) | Kind::W { by: at, .. }) => *at = i,
                Some(Kind::Bv(f) | Kind::Bi(f)) => {
                    if let Some(x) = f.inputs.get_mut(input) {
                        *x = Input::Cur(i);
                    }
                }
                _ => {}
            }
        }
        for (name, line, a, b, k) in std::mem::take(&mut self.couplings) {
            let find = |n: &str| self.c.parts.iter().position(|p| p.name.eq_ignore_ascii_case(n) && matches!(p.kind, Kind::L { .. }));
            match (find(&a), find(&b)) {
                (Some(i), Some(j)) => self.c.parts.push(Part { name: format!("{name}:{a}:{b}"), line, nodes: vec![], kind: Kind::K(i, j, k), inner: false }),
                _ => self.fault(line, &name, format!("{name} couples {a} and {b}, and one of them is not an inductor here")),
            }
        }
    }

    /// `.temp`, `.options temp=` and `tnom=`, and the times of `.tran` hold for every part, so they are read first.
    /// A `.temp` line goes before `.options temp=`, whatever their order, as in ngspice.
    fn controls(&mut self, top: &Sub, env: &Env) {
        let (mut by_line, mut by_option) = (None, None);
        for l in &top.lines {
            let (w, pairs) = split(&l.text);
            let key = w.first().map(|k| k.to_ascii_lowercase()).unwrap_or_default();
            match key.as_str() {
                // `step::read` turns a list in the drawing into steps. One that comes from a file or over two lines ends here.
                ".temp" if w.len() > 2 => self.fault(l.n, ".temp", format!("Not checked: .temp names more than one temperature ({}), and here only one is worked out. Write the list on one line of the drawing, or .step temp list {}", w[1..].join(", "), w[1..].join(" "))),
                ".temp" => match w.get(1) {
                    Some(t) => by_line = Some(self.num(t, env, l.n, ".temp")),
                    None => self.fault(l.n, ".temp", ".temp needs a temperature in degrees Celsius, such as: .temp 85"),
                },
                ".options" | ".option" | ".opt" => {
                    for (k, v) in &pairs {
                        match k.as_str() {
                            "temp" => by_option = Some((self.num(v, env, l.n, ".options"), l.n)),
                            "tnom" => self.tnom = Some(self.num(v, env, l.n, ".options")),
                            // They set the size of every MOSFET: 10 under scale=1u is 10 um and not 10 m.
                            "scale" if parse_number(v) == Some(1.) => {}
                            "scale" | "defl" | "defw" | "defad" | "defas" => self.fault(l.n, ".options", format!("Not checked: .options {k}={v} sets the size of the transistors and is not worked out here, so the circuit was not run and nothing was guessed. Write W and L in metres at each part")),
                            _ => {}
                        }
                    }
                }
                ".tran" => {
                    self.tran = match tran_numbers(&w[1..], env)[..] {
                        [] => None,
                        [end] => Some((0., end)),
                        [step, end, ..] => Some((step, end)),
                    }
                }
                _ => {}
            }
        }
        if let (Some(t), Some((o, n))) = (by_line, by_option)
            && t != o
        {
            self.unused(n, ".options", format!("the circuit is at {t} degrees, as its .temp line says, and the temp={o} of .options is not used"));
        }
        self.c.temp_c = by_line.or(by_option.map(|o| o.0)).unwrap_or(self.c.temp_c);
    }

    /// `V(out)` or `V(out,ref)` as the two nodes, when they are in the circuit.
    fn volts(&self, text: &str) -> Option<(usize, usize)> {
        let low = text.to_ascii_lowercase();
        let inner = low.strip_prefix("v(")?.strip_suffix(')')?;
        let mut it = inner.split(',').map(str::trim);
        let a = *self.at.get(it.next().filter(|n| !n.is_empty())?)?;
        let b = match it.next() {
            Some(n) => *self.at.get(n)?,
            None => 0,
        };
        it.next().is_none().then_some((a, b))
    }

    fn source_named(&self, name: &str) -> Option<String> {
        self.c.parts.iter().find(|p| p.name.eq_ignore_ascii_case(name) && matches!(p.kind, Kind::V(_) | Kind::I(_))).map(|p| p.name.clone())
    }

    fn noise_line(&mut self, n: usize, rest: &[String], env: &Env) {
        let say = ".noise needs an output, an input source and a sweep, such as: .noise V(out) V1 dec 10 1 1Meg";
        let (Some(out), Some(src)) = (rest.first().and_then(|o| self.volts(o)), rest.get(1)) else {
            return self.fault(n, "", format!("{say}. The output is V(node) or V(node,reference), with a node that is in the circuit"));
        };
        let Some(src) = self.source_named(src) else {
            return self.fault(n, "", format!("{} is not a voltage or current source of this circuit, so .noise has no input to refer the noise to", rest[1]));
        };
        let scale = match rest.get(2).map(|t| t.to_ascii_lowercase()).as_deref() {
            Some("dec") => Scale::Decade,
            Some("oct") => Scale::Octave,
            Some("lin") => Scale::Linear,
            _ => return self.fault(n, "", say),
        };
        // A fifth number, the points between printed summaries, is read by SPICE and means nothing here.
        let nums: Vec<f64> = rest[3..].iter().filter_map(|t| value(t, env).ok()).collect();
        match nums[..] {
            [points, from, to, ..] if points >= 1. && from > 0. && to >= from => {
                for p in &self.c.parts {
                    let what = match p.kind {
                        Kind::J { .. } => "JFET",
                        Kind::Vd { .. } => "VDMOS",
                        _ => continue,
                    };
                    self.c.notes.push(Fault::new(n, &p.name, format!("{} is a {what}, and its noise is not worked out yet, so it counts as quiet in .noise", p.name)));
                }
                self.c.analyses.push(Analysis::Noise { out, src, scale, points: points.min(1e6) as usize, from, to });
            }
            _ => self.fault(n, "", say),
        }
    }

    fn four_line(&mut self, n: usize, rest: &[String], env: &Env) {
        let say = ".four needs the frequency and the outputs, such as: .four 1k V(out)";
        let Some(freq) = rest.first().and_then(|f| value(f, env).ok()).filter(|f| *f > 0. && f.is_finite()) else {
            return self.fault(n, "", say);
        };
        // LTspice also takes the number of harmonics and of periods before the outputs.
        let counts: Vec<f64> = rest[1..].iter().map_while(|t| value(t, env).ok()).collect();
        let outs: Vec<(usize, usize)> = rest[1 + counts.len()..].iter().filter_map(|o| self.volts(o)).collect();
        if outs.is_empty() || outs.len() != rest.len() - 1 - counts.len() {
            return self.fault(n, "", format!("{say}. Each output is V(node) or V(node,reference), with a node that is in the circuit"));
        }
        let harmonics = counts.first().map_or(9, |h| h.clamp(1., 100.) as usize);
        let periods = counts.get(1).map_or(1, |p| p.clamp(1., 100.) as usize);
        self.c.analyses.push(Analysis::Four { freq, harmonics, periods, outs });
    }

    fn tf_line(&mut self, n: usize, rest: &[String]) {
        let say = ".tf needs an output and an input source, such as: .tf V(out) V1";
        let (Some(out), Some(src)) = (rest.first().and_then(|o| self.volts(o)), rest.get(1)) else {
            return self.fault(n, "", format!("{say}. The output is V(node) or V(node,reference), with a node that is in the circuit"));
        };
        match self.source_named(src) {
            Some(src) => self.c.analyses.push(Analysis::Tf { out, src }),
            None => self.fault(n, "", format!("{src} is not a voltage or current source of this circuit, so .tf has no input")),
        }
    }

    fn analyses(&mut self, top: &Sub, env: &Env) {
        for l in &top.lines {
            let (w, pairs) = split(&l.text);
            let Some(key) = w.first().map(|k| k.to_ascii_lowercase()).filter(|k| k.starts_with('.')) else { continue };
            let rest = &w[1..];
            match key.as_str() {
                ".op" => self.c.analyses.push(Analysis::Op),
                ".tran" => {
                    let (nums, odd) = tran_words(rest, env);
                    if let Some(odd) = odd {
                        self.fault(l.n, "", format!("Not checked: \"{odd}\" on the .tran line was not understood, so the circuit was not run and nothing was guessed. Write the times as in .tran 1u 5m, and define a name with .param"));
                        continue;
                    }
                    let word = |x: &str| rest.iter().any(|t| t.eq_ignore_ascii_case(x));
                    // LTspice also takes one number: the end. Two or more begin with the step of the printout.
                    let (stop, start, step, shown) = match nums[..] {
                        [] => {
                            self.fault(l.n, "", ".tran needs the time at which to stop, such as: .tran 5m");
                            continue;
                        }
                        [stop] => (stop, 0., 0., 0.),
                        [shown, stop] => (stop, 0., 0., shown),
                        [shown, stop, start] => (stop, start, 0., shown),
                        [shown, stop, start, step, ..] => (stop, start, step, shown),
                    };
                    if !(stop > start && start >= 0.) {
                        self.fault(l.n, "", ".tran must stop after it starts");
                        continue;
                    }
                    let from_rest = word("uic");
                    self.c.startup = word("startup") && !from_rest;
                    if !from_rest {
                        let waits: Vec<&str> = self.c.parts.iter().filter(|p| matches!(p.kind, Kind::C { ic: Some(_), .. } | Kind::L { ic: Some(_), .. })).map(|p| p.name.as_str()).collect();
                        if !waits.is_empty() {
                            let say = format!("the IC of {} is not used: the run begins at the point of rest. Write uic at the end of .tran to begin with it", waits.join(", "));
                            let about = waits[0].to_string();
                            self.unused(l.n, &about, say);
                        }
                    }
                    self.c.analyses.push(Analysis::Tran { stop, start, step, shown, from_rest });
                }
                ".ac" => {
                    let scale = match rest.first().map(|t| t.to_ascii_lowercase()).as_deref() {
                        Some("oct") => Scale::Octave,
                        Some("lin") => Scale::Linear,
                        _ => Scale::Decade,
                    };
                    let nums: Vec<f64> = rest.iter().skip(1).filter_map(|t| value(t, env).ok()).collect();
                    match nums[..] {
                        [points, from, to] if points >= 1. && from > 0. && to >= from => self.c.analyses.push(Analysis::Ac { scale, points: points.min(1e6) as usize, from, to }),
                        _ => self.fault(l.n, "", ".ac needs how many points and two frequencies, such as: .ac dec 20 10 1Meg"),
                    }
                }
                ".dc" => {
                    let mut sweeps = vec![];
                    let mut i = 0;
                    while i < rest.len() {
                        let (what, next) = match rest[i].to_ascii_lowercase().as_str() {
                            "param" | "lin" => (rest.get(i + 1), i + 2),
                            _ => (rest.get(i), i + 1),
                        };
                        let nums: Vec<f64> = rest[next.min(rest.len())..].iter().map_while(|t| value(t, env).ok()).take(3).collect();
                        let (Some(what), &[from, to, step]) = (what, &nums[..]) else {
                            self.fault(l.n, "", ".dc needs a source, a start, an end and a step, such as: .dc V1 0 5 0.1");
                            break;
                        };
                        match steps(from, to, step) {
                            Some(values) => sweeps.push(Sweep { what: what.clone(), values }),
                            None => self.fault(l.n, what, "this sweep would never end, or has more than a million points"),
                        }
                        i = next + 3;
                    }
                    if !sweeps.is_empty() {
                        self.c.analyses.push(Analysis::Dc(sweeps));
                    }
                }
                ".ic" | ".nodeset" => {
                    if key == ".ic" && pairs.is_empty() {
                        self.fault(l.n, ".ic", ".ic needs a node and its voltage, such as: .ic V(out)=1");
                    }
                    // `V(out)=1` is a name with an equals sign.
                    for (k, v) in &pairs {
                        let node = k.strip_prefix("v(").and_then(|k| k.strip_suffix(')'));
                        match (node.and_then(|n| self.at.get(n).copied()), value(v, env)) {
                            (Some(n), Ok(v)) if n > 0 && key == ".ic" => self.c.start_at.push((n, v)),
                            (None, _) if key == ".ic" => self.unused(l.n, k, format!("{k} is not a node here, so its start value was left out")),
                            (None, _) => self.c.notes.push(Fault::new(l.n, k, format!("{k} is not a node here, so its start value was left out"))),
                            (Some(_), Err(e)) if key == ".ic" => self.fault(l.n, k, format!("the start value of {k} was not read: {e}")),
                            _ => {}
                        }
                    }
                }
                // `.mc` and `.wcase` are made into runs before this, from the text.
                ".mc" | ".wcase" | ".wcas" | ".probe64" | ".watch" | ".autoconverge" | ".savebias" | ".temp" | ".options" | ".option" | ".opt" | ".save" | ".probe" | ".plot" | ".print" | ".backanno" | ".global" | ".title" | ".width" => {}
                ".noise" => self.noise_line(l.n, rest, env),
                ".four" => self.four_line(l.n, rest, env),
                ".tf" => self.tf_line(l.n, rest),
                ".step" => self.unused(l.n, &key, format!("{key} is not worked out yet, so this line did nothing")),
                ".loadbias" | ".distribution" => self.unused(l.n, &key, format!("{key} is not worked out, so this line did nothing")),
                ".net" | ".sens" | ".meas" | ".measure" | ".func" | ".wave" => self.c.notes.push(Fault::new(l.n, &key, format!("{key} is not worked out yet, so this line did nothing"))),
                _ => self.fault(l.n, &key, format!("Not checked: {key} is not known to Voltage, so the circuit was not run and nothing was guessed")),
            }
        }
    }
}

/// The numbers of a `.tran` line, without words such as `uic`.
fn tran_numbers(rest: &[String], env: &Env) -> Vec<f64> {
    tran_words(rest, env).0
}

/// The numbers of a `.tran` line, and the first word that is neither a number nor known there. Left out, a name that is not
/// defined moves the numbers after it one place: `.tran 1u {stop}` ran for 1 us.
fn tran_words<'a>(rest: &'a [String], env: &Env) -> (Vec<f64>, Option<&'a String>) {
    let (mut numbers, mut odd, mut i) = (vec![], None, 0);
    while let Some((v, n)) = with_unit(rest, i) {
        match value(&v, env) {
            Ok(x) => numbers.push(x),
            Err(_) if ["uic", "startup", "steady", "nodiscard", "step"].contains(&v.to_ascii_lowercase().as_str()) => {}
            Err(_) => odd = odd.or(rest.get(i)),
        }
        i += n;
    }
    (numbers, odd)
}

/// "models.lib line 12", or "line 12 of the drawing".
fn place_of(file: &Origin, at: usize) -> String {
    file.as_ref().map_or_else(|| format!("line {at} of the drawing"), |f| format!("{f} line {at}"))
}

fn w_has(m: &Model, word: &str) -> bool {
    m.kind == word
}

fn steps(from: f64, to: f64, step: f64) -> Option<Vec<f64>> {
    if from == to {
        return Some(vec![from]);
    }
    let n = ((to - from) / step.abs().copysign(to - from) + 1e-9).floor();
    (step != 0. && n.is_finite() && (0. ..1e6).contains(&n)).then(|| (0..=n as usize).map(|i| from + i as f64 * step.abs().copysign(to - from)).collect())
}

fn find_model(scope: &[&Sub], name: &str) -> Option<Model> {
    let find = |name: &str| scope.iter().rev().find_map(|s| s.models.get(&name.to_ascii_lowercase())).cloned();
    let mut m = find(name)?;
    // `AKO`: what the other model says, under what this one says. Ten of them in a row is a circle.
    for _ in 0..10 {
        let Some(base) = m.like.as_deref().and_then(find) else { break };
        let mut pairs: Vec<(String, String)> = base.pairs.into_iter().filter(|p| !m.pairs.iter().any(|q| q.0 == p.0)).collect();
        pairs.append(&mut m.pairs);
        let mut off: Vec<(String, Off)> = base.off.into_iter().filter(|o| !m.off.iter().any(|q| q.0 == o.0)).collect();
        off.append(&mut m.off);
        if m.kind.is_empty() {
            m.kind = base.kind;
        }
        (m.pairs, m.off, m.like) = (pairs, off, base.like);
    }
    Some(m)
}

/// How a controlled source follows its input when that is no plain gain.
enum How {
    /// The numbers x, y, x, y as they stand, with commas.
    Table(String),
    /// The transfer function over s.
    Laplace(String),
}

struct Shaped {
    out: [String; 2],
    /// A formula: PSpice's own, or the voltage between the two nodes that LTspice watches.
    input: String,
    how: How,
}

/// A space between `VALUE`, `TABLE` or `LAPLACE` and the brace behind it.
fn loosen(text: &str) -> String {
    let low = text.to_ascii_lowercase();
    let at = ["value", "table", "laplace"].iter().flat_map(|k| low.match_indices(&format!("{k}{{")).map(|(i, _)| i + k.len()).collect::<Vec<_>>()).filter(|i| text[..*i].matches('{').count() == text[..*i].matches('}').count()).min();
    at.map_or_else(|| text.to_string(), |i| format!("{} {}", &text[..i], &text[i..]))
}

/// The words in brackets, however deep: `((0,0),(1,5))` is 0 0 1 5. What stands in braces is one word, as any other is.
fn flat(word: &str) -> Vec<String> {
    let mut braces = 0usize;
    let plain: String = word.chars().map(|c| {
        match c {
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            '(' | ')' | ',' if braces == 0 => return ' ',
            _ => {}
        }
        c
    }).collect();
    pieces_of(&plain)
}

/// `E1 out 0 TABLE {V(a,b)} = (-1,-5) (1,5)` and `E1 out 0 LAPLACE {V(in)} = {1/(1+s)}` of PSpice, and LTspice's
/// `E1 out 0 a b table=(-1 -5 1 5)` and `Laplace=1/(1+s)`. None when the line has neither word.
fn shaped(text: &str) -> Option<Result<Shaped, String>> {
    let w = pieces_of(text);
    let i = (3..w.len()).find(|i| ["table", "laplace", "freq"].contains(&w[*i].to_ascii_lowercase().as_str()))?;
    let word = w[i].to_ascii_lowercase();
    if word == "freq" {
        return Some(Err("Not checked: a table over frequency (FREQ) is not worked out, so the circuit was not run and nothing was guessed. Write its transfer function with LAPLACE".into()));
    }
    let nodes: Vec<String> = w[1..i].iter().flat_map(|x| flat(x)).collect();
    let equals = |k: usize| w.get(k).is_some_and(|x| x == "=");
    let (input, from) = match nodes.len() {
        2 => {
            let at = i + 1 + usize::from(equals(i + 1));
            let Some(input) = w.get(at) else { return Some(Err(format!("{word} needs what it follows, such as {} {{V(in)}} = ...", word.to_uppercase()))) };
            (format!("({input})"), at + 1 + usize::from(equals(at + 1)))
        }
        4 if equals(i + 1) => (format!("V({},{})", nodes[2], nodes[3]), i + 2),
        // A gain and a transfer function: which of them is meant, nobody can tell.
        n => return Some(Err(format!("Not checked: {word}= stands behind {n} words where two or four nodes belong, so the circuit was not run and nothing was guessed"))),
    };
    let rest = w.get(from..).unwrap_or_default();
    if rest.is_empty() {
        return Some(Err(format!("{word} has nothing behind it")));
    }
    // `m=1` and the like would be read as a part of the function.
    if rest.iter().any(|x| x == "=") {
        return Some(Err(format!("Not checked: {} behind {word} was not understood, so the circuit was not run and nothing was guessed", rest.join(" "))));
    }
    let how = if word == "table" {
        let points: Vec<String> = rest.iter().flat_map(|x| flat(x)).collect();
        if points.len() < 2 || points.len() % 2 != 0 {
            return Some(Err(format!("TABLE needs pairs, an input and its output, such as (-1,-5) (1,5). It has {}", points.join(" "))));
        }
        // One pair is a fixed value. The function takes two or more.
        let points = if points.len() == 2 { [points.clone(), points].concat() } else { points };
        How::Table(points.join(","))
    } else {
        How::Laplace(rest.join(" "))
    };
    Some(Ok(Shaped { out: [nodes[0].clone(), nodes[1].clone()], input, how }))
}

/// The formula of a B source, and the `name=value` pairs that LTspice writes behind it.
fn tail(f: &str) -> (String, Vec<(String, String)>) {
    const KNOWN: [&str; 11] = ["tripdv", "tripdt", "laplace", "nfft", "window", "mtol", "rpar", "cpar", "temp", "ic", "m"];
    let low = f.to_ascii_lowercase();
    let mut depth = 0i32;
    let mut before = ' ';
    for (i, c) in low.char_indices() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && before.is_whitespace() && c.is_ascii_alphabetic() {
            let word = KNOWN.iter().find(|k| low[i..].starts_with(**k) && {
                let rest = low[i + k.len()..].trim_start();
                rest.starts_with('=') && !rest.starts_with("==")
            });
            if word.is_some() {
                return (f[..i].trim().to_string(), split(&f[i..]).1);
            }
        }
        before = c;
    }
    (f.to_string(), vec![])
}

/// The highest power of s that a transfer function may have.
const MOST_ORDER: usize = 12;

/// A transfer function as two polynomials of s, the lowest power first.
type Ratio = (Vec<f64>, Vec<f64>);

fn times(a: &[f64], b: &[f64]) -> Vec<f64> {
    let mut out = vec![0.; a.len() + b.len() - 1];
    for (i, x) in a.iter().enumerate() {
        for (k, y) in b.iter().enumerate() {
            out[i + k] += x * y;
        }
    }
    trimmed(out)
}

fn trimmed(mut p: Vec<f64>) -> Vec<f64> {
    while p.len() > 1 && p.last() == Some(&0.) {
        p.pop();
    }
    p
}

/// Reads `1/(1+s*{tau})^2` as its polynomials. What is no quotient of polynomials, such as `exp(-s*1u)`, is an error.
fn ratio(e: &Expr, env: &Env) -> Result<Ratio, String> {
    let of_s = |e: &Expr| {
        let mut any = false;
        let _ = e.rewrite::<()>(&mut |x| {
            any |= matches!(x, Expr::Name(n) if n == "s");
            Ok(None)
        });
        any
    };
    let number = |e: &Expr| -> Result<f64, String> {
        let e = e.rewrite(&mut |x| -> Result<Option<Expr>, String> { Ok(if let Expr::Name(n) = x { env.get(n).map(|v| Expr::Num(*v)) } else { None }) })?;
        eval(&e, &Inputs { vars: &[], seed: None, time: 0., temp_c: 27. }).map(|s| s.v)
    };
    if !of_s(e) {
        let v = number(e)?;
        return if v.is_finite() { Ok((vec![v], vec![1.])) } else { Err("a part of the transfer function is no number".into()) };
    }
    let out = match e {
        Expr::Name(_) => (vec![0., 1.], vec![1.]),
        Expr::Neg(a) => {
            let (n, d) = ratio(a, env)?;
            (n.into_iter().map(|v| -v).collect(), d)
        }
        Expr::Bin(op @ (Op::Add | Op::Sub), a, b) => {
            let ((an, ad), (bn, bd)) = (ratio(a, env)?, ratio(b, env)?);
            let sign = if *op == Op::Add { 1. } else { -1. };
            let (left, right, under) = if ad == bd { (an, bn, ad) } else { (times(&an, &bd), times(&bn, &ad), times(&ad, &bd)) };
            let sum = (0..left.len().max(right.len())).map(|i| left.get(i).unwrap_or(&0.) + sign * right.get(i).unwrap_or(&0.)).collect();
            (trimmed(sum), under)
        }
        Expr::Bin(Op::Mul, a, b) => {
            let ((an, ad), (bn, bd)) = (ratio(a, env)?, ratio(b, env)?);
            (times(&an, &bn), times(&ad, &bd))
        }
        Expr::Bin(Op::Div, a, b) => {
            let ((an, ad), (bn, bd)) = (ratio(a, env)?, ratio(b, env)?);
            (times(&an, &bd), times(&ad, &bn))
        }
        Expr::Bin(Op::Pow, a, b) if !of_s(b) => {
            let k = number(b)?;
            if k != k.trunc() || k.abs() > MOST_ORDER as f64 {
                return Err(format!("s to the power of {k} is no polynomial of up to order {MOST_ORDER}"));
            }
            let (n, d) = ratio(a, env)?;
            let (mut top, mut under) = (vec![1.], vec![1.]);
            for _ in 0..k.abs() as usize {
                (top, under) = (times(&top, &n), times(&under, &d));
                if top.len().max(under.len()) > MOST_ORDER + 1 {
                    break;
                }
            }
            if k < 0. { (under, top) } else { (top, under) }
        }
        _ => return Err("only sums, products, quotients and whole powers of s are worked out in a transfer function, and no delay such as exp(-s*1u)".into()),
    };
    if out.0.len().max(out.1.len()) > MOST_ORDER + 1 {
        return Err(format!("the transfer function has a higher order than {MOST_ORDER}"));
    }
    Ok(out)
}

/// The nodes that the `.global` lines name, also those inside a subcircuit.
fn globals(sub: &Sub, out: &mut HashSet<String>) {
    for l in &sub.lines {
        let mut w = l.text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty());
        if w.next().is_some_and(|k| k.eq_ignore_ascii_case(".global")) {
            out.extend(w.map(str::to_ascii_lowercase));
        }
    }
    for s in sub.subs.values() {
        globals(s, out);
    }
}

/// Every name that the lines, the values, the models and the inner subcircuits of `sub` could read as a parameter.
/// The first word of a line is the part's own name and reads nothing.
fn names_read<'a>(sub: &'a Sub, scope: &[&'a Sub], seen: &mut Vec<*const Sub>, out: &mut HashSet<String>) {
    if seen.contains(&std::ptr::from_ref(sub)) {
        return;
    }
    seen.push(sub);
    let mut scope = scope.to_vec();
    scope.push(sub);
    let mut texts: Vec<String> = sub.defaults.iter().map(|d| d.1.clone()).collect();
    texts.extend(sub.models.values().flat_map(|m| m.pairs.iter().map(|p| p.1.clone())));
    for line in &sub.lines {
        for word in line.text.split_whitespace().skip(1) {
            // A model or a subcircuit that a line names reads parameters too, also one that stands outside.
            if let Some(m) = find_model(&scope, word) {
                texts.extend(m.pairs.iter().map(|p| p.1.clone()));
            }
            if let Some(s) = scope.iter().rev().find_map(|s| s.subs.get(&word.to_ascii_lowercase())) {
                names_read(s, &scope, seen, out);
            }
            texts.push(word.to_string());
        }
    }
    for text in &texts {
        out.extend(text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_ascii_lowercase));
    }
    for s in sub.subs.values() {
        names_read(s, &scope, seen, out);
    }
}

/// The value at `w[i]`, and how many words it is: a person writes "10 k" and "100 nF" too.
fn with_unit(w: &[String], i: usize) -> Option<(String, usize)> {
    let v = w.get(i)?;
    let bare = v.ends_with(|c: char| c.is_ascii_digit() || c == '.') && parse_number(v).is_some();
    Some(match w.get(i + 1).filter(|u| bare && is_unit(u)) {
        Some(u) => (format!("{v}{u}"), 2),
        None => (v.clone(), 1),
    })
}

/// "1M" and "1MHz" as a frequency: a thousandth of a hertz in SPICE, and hardly ever meant.
fn milli_hertz(value: &str) -> bool {
    let unit = value.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    unit.len() < value.len() && unit.starts_with('M') && !unit.get(..3).is_some_and(|u| u.eq_ignore_ascii_case("meg") || u.eq_ignore_ascii_case("mil"))
}

/// A letter that means something else in SPICE than on paper.
fn misread(part: char, value: &str, name: &str) -> Option<String> {
    let unit = value.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'));
    let number = &value[..value.len() - unit.len()];
    let big = unit.get(..3).is_some_and(|u| u.eq_ignore_ascii_case("meg") || u.eq_ignore_ascii_case("mil"));
    match part {
        _ if number.is_empty() => None,
        'r' if unit.starts_with('M') && !big => Some(format!("{name} is {value}, and M is milli in a circuit file, so that is {number} thousandths of an ohm. Write {number}Meg for millions")),
        'c' if unit == "F" => Some(format!("{name} is {value}, and F alone is femto in a circuit file, so that is nearly nothing. Write {number} for farads, or {number}u for microfarads")),
        _ => None,
    }
}

/// A number, or an expression in braces, or the name of a parameter.
pub(crate) fn value(text: &str, env: &Env) -> Result<f64, String> {
    let t = text.trim();
    if let Some(v) = parse_number(t) {
        return Ok(v);
    }
    let inside = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(t);
    let e = Expr::parse(inside).map_err(|_| format!("\"{text}\" is not a number"))?;
    let e = e.rewrite(&mut |x| -> Result<Option<Expr>, String> {
        let Expr::Name(n) = x else { return Ok(None) };
        let known = env.get(n).map(|v| Expr::Num(*v));
        if known.is_none() && matches!(n.as_str(), "temp" | "temper") {
            OF_TEMP.set(true);
        }
        Ok(known)
    })?;
    eval(&e, &Inputs { vars: &[], seed: None, time: 0., temp_c: 27. }).map(|s| s.v)
}

/// The most corners the sources of one run may have together. A pulse has four in each period.
pub(crate) const MOST_CORNERS: usize = 400_000;

impl Wave {
    /// `None` when the source has no waveform.
    pub fn at(&self, t: f64) -> Option<f64> {
        Some(match self {
            Wave::None => return None,
            Wave::Pulse([v1, v2, td, tr, tf, pw, per, cycles]) => {
                let x = t - td;
                // An edge without a rise time has not come yet at its own moment, so a run begins before it and not after.
                // The moment of a later one is off by the last digits, and that must not count.
                let near = t.abs() * 1e-12;
                if x <= near || *cycles > 0. && x > cycles * per + near {
                    return Some(*v1);
                }
                // The same at the end of a period: there the old one still holds, or a sawtooth would fall one step early.
                let x = match x % per {
                    _ if !(per.is_finite() && *per > 0.) => x,
                    begun if begun <= near => *per,
                    inside => inside,
                };
                if x < *tr {
                    v1 + (v2 - v1) * x / tr
                } else if x <= tr + pw + near {
                    *v2
                } else if x < tr + pw + tf {
                    v2 + (v1 - v2) * (x - tr - pw) / tf
                } else {
                    *v1
                }
            }
            Wave::Sin([vo, va, f, td, theta, phi, cycles]) => {
                let x = (t - td).max(0.);
                let x = if *cycles > 0. { x.min(cycles / f) } else { x };
                vo + va * (-x * theta).exp() * (std::f64::consts::TAU * f * x + phi.to_radians()).sin()
            }
            Wave::Exp([v1, v2, td1, tau1, td2, tau2]) => {
                let up = if t > *td1 { (v2 - v1) * (1. - (-(t - td1) / tau1).exp()) } else { 0. };
                let down = if t > *td2 { (v1 - v2) * (1. - (-(t - td2) / tau2).exp()) } else { 0. };
                v1 + up + down
            }
            Wave::Sffm([vo, va, fc, mdi, fs]) => vo + va * (std::f64::consts::TAU * fc * t + mdi * (std::f64::consts::TAU * fs * t).sin()).sin(),
            Wave::Pwl(p) => {
                // Two points at one time are a step, and at its own moment it has not happened yet.
                let i = p.partition_point(|x| x.0 < t);
                match (i.checked_sub(1).map(|i| p[i]), p.get(i)) {
                    (None, Some(b)) => b.1,
                    (Some(a), None) => a.1,
                    (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0),
                    (None, None) => 0.,
                }
            }
        })
    }

    /// The moments at which it bends, up to `stop`. The solver must not step over one. False when there are more than
    /// are worked out: the run would go on without the pulses that are left.
    #[must_use]
    pub fn corners(&self, stop: f64, out: &mut Vec<f64>) -> bool {
        match self {
            Wave::Pulse([_, _, td, tr, tf, pw, per, cycles]) => {
                let mut start = *td;
                let mut n = 0.;
                while start <= stop {
                    if out.len() >= MOST_CORNERS {
                        return false;
                    }
                    out.extend([start, start + tr, start + tr + pw, start + tr + pw + tf]);
                    n += 1.;
                    if !per.is_finite() || *per <= 0. || *cycles > 0. && n >= *cycles {
                        break;
                    }
                    // Not added up, or thousands of periods add up their last digits too.
                    start = td + n * per;
                }
            }
            Wave::Sin([_, _, _, td, ..]) => out.push(*td),
            Wave::Exp([_, _, a, _, b, _]) => out.extend([*a, *b]),
            Wave::Pwl(p) => out.extend(p.iter().map(|x| x.0)),
            Wave::None | Wave::Sffm(_) => {}
        }
        true
    }
}

/// What a circuit read from files and used, in words for a person, one line for each place: the drawing itself, then each
/// file. Empty when it used no model, subcircuit or function.
pub fn models_used(c: &Circuit) -> Vec<String> {
    let mut places: Vec<Option<String>> = vec![];
    for u in c.used.iter().filter(|u| u.what != "file") {
        if !places.contains(&u.file) {
            places.push(u.file.clone());
        }
    }
    places.sort();
    let mut out = vec![];
    for place in places {
        let items: Vec<String> = c
            .used
            .iter()
            .filter(|u| u.what != "file" && u.file == place)
            .map(|u| match (u.what, u.kind.as_str()) {
                ("model", k) => format!("model {} ({k}, line {})", u.name, u.line),
                (what, _) => format!("{what} {} (line {})", u.name, u.line),
            })
            .collect();
        out.push(match place {
            Some(f) => format!("Used from the file {f}: {}.", items.join("; ")),
            None => format!("Used from the drawing's own text: {}.", items.join("; ")),
        });
    }
    let read: Vec<&str> = c.used.iter().filter(|u| u.what == "file").map(|u| u.name.as_str()).collect();
    if !read.is_empty() {
        out.insert(0, format!("Files read: {}.", read.join(", ")));
    }
    out
}
