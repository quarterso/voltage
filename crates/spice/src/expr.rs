//! Expressions: in `{...}`, in `.param`, in B sources and in `.meas`.

use crate::units::parse_number;

/// Deepest nesting we accept. Files come from other programs, and deep trees overflow the stack.
const MAX_DEPTH: usize = 200;

/// How `mc()`, `gauss()`, `flat()`, `unif()`, `aunif()` and `agauss()` are drawn while a netlist is read. Without draws
/// each gives its middle value, as before.
#[derive(Debug, Clone)]
pub enum Draws {
    /// Random, from a seed: the same seed gives the same values.
    Random(u64),
    /// Each draw at an end of its range, by the bits of the number: the first draw by bit 0, and so on. A Gaussian one at
    /// 3 sigma (`agauss` at its absolute variation).
    Corner(u64),
    /// Only counted.
    Count,
}

thread_local! {
    static DRAWS: std::cell::RefCell<Option<(Draws, usize)>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` with draws, and gives how many draws it took.
pub fn with_draws<R>(d: Draws, f: impl FnOnce() -> R) -> (R, usize) {
    DRAWS.with(|x| *x.borrow_mut() = Some((d, 0)));
    let r = f();
    let n = DRAWS.with(|x| x.borrow_mut().take().map_or(0, |x| x.1));
    (r, n)
}

/// splitmix64: small, and the same on every computer.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// One draw: from -1 to 1 for an even one, a standard normal for a Gaussian one. None without draws: the middle.
pub(crate) fn draw(gaussian: bool, corner_at: f64) -> Option<f64> {
    DRAWS.with(|x| {
        let mut x = x.borrow_mut();
        let (d, n) = x.as_mut()?;
        let k = *n as u64;
        *n += 1;
        match d {
            Draws::Count => None,
            Draws::Corner(bits) => Some(if k < 64 && (*bits >> k) & 1 == 1 { corner_at } else { -corner_at }),
            Draws::Random(seed) => {
                let unit = |i: u64| (mix(seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ mix(k.wrapping_mul(2).wrapping_add(i))) >> 11) as f64 / (1u64 << 53) as f64;
                Some(if gaussian {
                    // Box and Muller.
                    let (u1, u2) = (unit(0).max(f64::MIN_POSITIVE), unit(1));
                    (-2. * u1.ln()).sqrt() * (2. * std::f64::consts::PI * u2).cos()
                } else {
                    2. * unit(0) - 1.
                })
            }
        }
    })
}
const MAX_OPS: usize = 600;
const MAX_TOKENS: usize = 50_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Num(f64),
    /// A parameter or constant, in lower case.
    Name(String),
    /// `V(a)` or `V(a,b)`, as written.
    Volt(String, Option<String>),
    /// `I(part)`.
    Cur(String),
    /// A trace function that only makes sense on results: `vdb(out)`, `ic(Q1)`.
    Probe(String, Vec<String>),
    /// A bound input: a voltage difference or a current, by position.
    Var(usize),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Volt(String, Option<String>),
    Cur(String),
    Probe(String, Vec<String>),
    Sym(&'static str),
}

/// Functions that read a trace, only in `.meas` and in traces of a window.
const PROBES: [&str; 16] =
    ["vm", "vp", "vdb", "vr", "vi", "im", "ip", "idb", "ic", "ib", "ie", "id", "ig", "is", "onoise", "inoise"];

impl Expr {
    /// Parses a netlist expression.
    pub fn parse(text: &str) -> Result<Expr, String> {
        parse_with(text, false)
    }

    /// Parses a trace expression, where `vdb(out)` and `Ic(Q1)` are also allowed.
    pub fn parse_trace(text: &str) -> Result<Expr, String> {
        parse_with(text, true)
    }

    /// Whether it reads `time`, so that its value goes on while every voltage stays.
    pub(crate) fn reads_time(&self) -> bool {
        let mut reads = false;
        let _ = self.rewrite::<()>(&mut |x| {
            reads |= matches!(x, Expr::Name(n) if n == "time");
            Ok(None)
        });
        reads
    }

    /// The moments that it holds `time` against, as 0.3 in `if(time>0.3,5,0)`: it may jump there.
    pub(crate) fn moments(&self) -> Vec<f64> {
        fn number(e: &Expr) -> Option<f64> {
            Some(match e {
                Expr::Num(v) => *v,
                Expr::Neg(a) => -number(a)?,
                Expr::Bin(Op::Add, a, b) => number(a)? + number(b)?,
                Expr::Bin(Op::Sub, a, b) => number(a)? - number(b)?,
                Expr::Bin(Op::Mul, a, b) => number(a)? * number(b)?,
                Expr::Bin(Op::Div, a, b) => number(a)? / number(b)?,
                _ => return None,
            })
        }
        let mut all = vec![];
        let _ = self.rewrite::<()>(&mut |x| {
            if let Expr::Bin(Op::Lt | Op::Le | Op::Gt | Op::Ge, a, b) = x {
                let is_time = |e: &Expr| matches!(e, Expr::Name(n) if n == "time");
                let held = if is_time(a) { number(b) } else if is_time(b) { number(a) } else { None };
                all.extend(held.filter(|v| v.is_finite()));
            }
            Ok(None)
        });
        all
    }

    /// Rebuilds the tree, replacing leaves. `f` returns `None` to keep a node and go on into its children.
    pub(crate) fn rewrite<E>(&self, f: &mut dyn FnMut(&Expr) -> Result<Option<Expr>, E>) -> Result<Expr, E> {
        if let Some(e) = f(self)? {
            return Ok(e);
        }
        let mut go = |e: &Expr| -> Result<Box<Expr>, E> { Ok(Box::new(e.rewrite(f)?)) };
        Ok(match self {
            Expr::Neg(a) => Expr::Neg(go(a)?),
            Expr::Not(a) => Expr::Not(go(a)?),
            Expr::Bin(op, a, b) => Expr::Bin(*op, go(a)?, go(b)?),
            Expr::If(a, b, c) => Expr::If(go(a)?, go(b)?, go(c)?),
            Expr::Call(n, args) => {
                let mut out = Vec::with_capacity(args.len());
                for a in args {
                    out.push(*go(a)?);
                }
                Expr::Call(n.clone(), out)
            }
            leaf => leaf.clone(),
        })
    }
}

fn parse_with(text: &str, probes: bool) -> Result<Expr, String> {
    let toks = lex(text, probes)?;
    if toks.len() > MAX_TOKENS {
        return Err("the expression is too long".into());
    }
    let mut p = Parser { toks, at: 0, depth: 0, chain: 0 };
    let e = p.ternary()?;
    match p.toks.get(p.at) {
        None => Ok(e),
        Some(t) => Err(format!("did not expect {} in \"{}\"", show(t), clip(text))),
    }
}

fn clip(s: &str) -> String {
    let t = s.trim();
    if t.chars().count() > 60 { format!("{}...", t.chars().take(57).collect::<String>()) } else { t.to_string() }
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("the number {v}"),
        Tok::Name(n) | Tok::Cur(n) | Tok::Volt(n, _) | Tok::Probe(n, _) => format!("\"{n}\""),
        Tok::Sym(s) => format!("\"{s}\""),
    }
}

fn lex(text: &str, probes: bool) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() || ch == '{' || ch == '}' || ch == '\'' || ch == '"' {
            // Braces inside an expression only group. They act as parentheses.
            match ch {
                '{' => out.push(Tok::Sym("(")),
                '}' => out.push(Tok::Sym(")")),
                _ => {}
            }
            i += 1;
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let sign = usize::from(matches!(c.get(i + 1), Some('+' | '-')));
                if c.get(i + 1 + sign).is_some_and(char::is_ascii_digit) {
                    i += 2 + sign;
                }
            }
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            out.push(Tok::Num(parse_number(&word).ok_or_else(|| format!("\"{word}\" is not a number"))?));
        } else if ch.is_alphabetic() || ch == '_' || ch == '$' || ch == '@' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '.' | '$' | '@' | '#')) {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            let low = word.to_lowercase();
            let mut j = i;
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            let call = c.get(j) == Some(&'(');
            let is_probe = probes && PROBES.contains(&low.as_str());
            if call && (low == "v" || low == "i" || is_probe) {
                let close =
                    (j..c.len()).find(|&k| c[k] == ')').ok_or_else(|| format!("\"{word}(\" is not closed with \")\""))?;
                let inner: String = c[j + 1..close].iter().collect();
                let args: Vec<String> =
                    inner.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                i = close + 1;
                let mut a = args.into_iter();
                let first = a.next().ok_or_else(|| format!("{word}() needs a name inside"))?;
                let second = a.next();
                if a.next().is_some() {
                    return Err(format!("{word}() takes at most two names"));
                }
                out.push(match low.as_str() {
                    "v" => Tok::Volt(first, second),
                    "i" if second.is_none() => Tok::Cur(first),
                    "i" => return Err("I() takes one part name".into()),
                    _ => Tok::Probe(low, std::iter::once(first).chain(second).collect()),
                });
            } else {
                out.push(Tok::Name(low));
            }
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let sym = match two.as_str() {
                "**" => "^",
                "<=" => "<=",
                ">=" => ">=",
                "==" => "==",
                "!=" => "!=",
                "&&" => "&",
                "||" => "|",
                _ => "",
            };
            if !sym.is_empty() {
                out.push(Tok::Sym(sym));
                i += 2;
                continue;
            }
            let sym = match ch {
                '+' => "+",
                '-' => "-",
                '*' => "*",
                '/' => "/",
                '%' => "%",
                '^' => "^",
                '(' => "(",
                ')' => ")",
                ',' => ",",
                '?' => "?",
                ':' => ":",
                '<' => "<",
                '>' => ">",
                '&' => "&",
                '|' => "|",
                '!' | '~' => "!",
                '=' => "==",
                _ => return Err(format!("the character \"{ch}\" does not belong in \"{}\"", clip(text))),
            };
            out.push(Tok::Sym(sym));
            i += 1;
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
    /// Operators so far. Each one can make the tree one level deeper.
    chain: usize,
}

impl Parser {
    fn eat(&mut self, s: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Sym(t)) if *t == s);
        self.at += usize::from(hit);
        hit
    }

    fn need(&mut self, s: &str) -> Result<(), String> {
        if self.eat(s) {
            return Ok(());
        }
        Err(match self.toks.get(self.at) {
            Some(t) => format!("expected \"{s}\" but found {}", show(t)),
            None => format!("expected \"{s}\" at the end of the expression"),
        })
    }

    fn ternary(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the expression is nested too deeply".into());
        }
        let c = self.binary(0)?;
        let e = if self.eat("?") {
            let a = self.ternary()?;
            self.need(":")?;
            let b = self.ternary()?;
            Expr::If(Box::new(c), Box::new(a), Box::new(b))
        } else {
            c
        };
        self.depth -= 1;
        Ok(e)
    }

    fn binary(&mut self, level: usize) -> Result<Expr, String> {
        const LEVELS: [&[(&str, Op)]; 6] = [
            &[("|", Op::Or)],
            &[("&", Op::And)],
            &[("==", Op::Eq), ("!=", Op::Ne)],
            &[("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)],
            &[("+", Op::Add), ("-", Op::Sub)],
            &[("*", Op::Mul), ("/", Op::Div), ("%", Op::Rem)],
        ];
        let Some(ops) = LEVELS.get(level) else { return self.unary() };
        let mut left = self.binary(level + 1)?;
        while let Some((_, op)) = ops.iter().find(|(s, _)| self.eat(s)) {
            let right = self.binary(level + 1)?;
            left = Expr::Bin(*op, Box::new(left), Box::new(right));
            self.chain += 1;
            if self.chain > MAX_OPS {
                return Err("the expression has too many terms".into());
            }
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err("the expression is nested too deeply".into());
        }
        let e = if self.eat("-") {
            Expr::Neg(Box::new(self.unary()?))
        } else if self.eat("+") {
            self.unary()?
        } else if self.eat("!") {
            Expr::Not(Box::new(self.unary()?))
        } else {
            let base = self.atom()?;
            if self.eat("^") { Expr::Bin(Op::Pow, Box::new(base), Box::new(self.unary()?)) } else { base }
        };
        self.depth -= 1;
        Ok(e)
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let Some(t) = self.toks.get(self.at).cloned() else {
            return Err("the expression ends too early".into());
        };
        self.at += 1;
        Ok(match t {
            Tok::Num(v) => Expr::Num(v),
            Tok::Volt(a, b) => Expr::Volt(a, b),
            Tok::Cur(a) => Expr::Cur(a),
            Tok::Probe(a, b) => Expr::Probe(a, b),
            Tok::Name(n) => {
                if !self.eat("(") {
                    return Ok(Expr::Name(n));
                }
                let mut args = Vec::new();
                if !self.eat(")") {
                    loop {
                        args.push(self.ternary()?);
                        if self.eat(")") {
                            break;
                        }
                        self.need(",")?;
                    }
                }
                if matches!(n.as_str(), "if" | "ternary_fcn") && args.len() == 3 {
                    let mut a = args.into_iter();
                    let mut take = || Box::new(a.next().unwrap_or(Expr::Num(0.0)));
                    return Ok(Expr::If(take(), take(), take()));
                }
                Expr::Call(n, args)
            }
            Tok::Sym("(") => {
                let e = self.ternary()?;
                self.need(")")?;
                e
            }
            Tok::Sym(s) => return Err(format!("did not expect \"{s}\" here")),
        })
    }
}

/// A value with its slope along one input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slope {
    pub v: f64,
    pub d: f64,
}

/// Where a bound expression gets its inputs.
pub(crate) struct Inputs<'a> {
    pub vars: &'a [f64],
    /// The input the slope is taken along, if any.
    pub seed: Option<usize>,
    pub time: f64,
    pub temp_c: f64,
}

/// How many arguments a known function takes: `(least, most)`.
pub(crate) fn arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "arcsin" | "arccos" | "arctan" | "sinh" | "cosh"
        | "tanh" | "asinh" | "acosh" | "atanh" | "exp" | "ln" | "log" | "log10" | "sqrt" | "abs" | "sgn"
        | "floor" | "ceil" | "int" | "nint" | "round" | "u" | "stp" | "uramp" | "buf" | "inv" | "square" | "db" => (1, 1),
        "atan2" | "hypot" | "pow" | "pwr" | "pwrs" | "dnlim" | "uplim" => (2, 3),
        "min" | "max" => (1, 64),
        "limit" => (3, 3),
        "table" | "pwl" => (3, 10_000),
        // Monte Carlo functions give their middle value. The parser says so once.
        "gauss" | "mc" | "flat" | "agauss" | "aunif" | "unif" | "rand" | "random" | "white" => (1, 3),
        _ => return None,
    })
}

fn powr(x: f64, y: f64) -> f64 {
    if x >= 0.0 || y == y.trunc() {
        x.powf(y)
    } else {
        // The real part of the complex answer.
        (-x).powf(y) * (std::f64::consts::PI * y).cos()
    }
}

/// `exp` that goes on as a straight line far out, so a wild guess in Newton does not become infinity.
pub(crate) fn safe_exp(x: f64) -> (f64, f64) {
    if x > 300.0 {
        let e = 300f64.exp();
        (e * (1.0 + x - 300.0), e)
    } else {
        let e = x.exp();
        (e, e)
    }
}

pub(crate) fn eval(e: &Expr, at: &Inputs) -> Result<Slope, String> {
    let c = |v: f64| Slope { v, d: 0.0 };
    let truth = |b: bool| Slope { v: f64::from(b), d: 0.0 };
    Ok(match e {
        Expr::Num(v) => c(*v),
        Expr::Var(i) => Slope { v: at.vars[*i], d: f64::from(at.seed == Some(*i)) },
        Expr::Name(n) => match n.as_str() {
            "time" => c(at.time),
            "temp" | "temper" => c(at.temp_c),
            _ => c(constant(n).ok_or_else(|| format!("\"{n}\" is not defined. Add .param {n}=..."))?),
        },
        Expr::Volt(a, _) => return Err(format!("V({a}) cannot be used here")),
        Expr::Cur(a) => return Err(format!("I({a}) cannot be used here")),
        Expr::Probe(p, _) => return Err(format!("{p}() cannot be used here")),
        Expr::Neg(a) => {
            let a = eval(a, at)?;
            Slope { v: -a.v, d: -a.d }
        }
        Expr::Not(a) => truth(eval(a, at)?.v <= 0.5),
        Expr::If(q, a, b) => {
            if eval(q, at)?.v > 0.5 {
                eval(a, at)?
            } else {
                eval(b, at)?
            }
        }
        Expr::Bin(op, a, b) => {
            let (a, b) = (eval(a, at)?, eval(b, at)?);
            match op {
                Op::Add => Slope { v: a.v + b.v, d: a.d + b.d },
                Op::Sub => Slope { v: a.v - b.v, d: a.d - b.d },
                Op::Mul => Slope { v: a.v * b.v, d: a.d * b.v + a.v * b.d },
                Op::Div => Slope { v: a.v / b.v, d: (a.d * b.v - a.v * b.d) / (b.v * b.v) },
                Op::Rem => Slope { v: a.v % b.v, d: a.d },
                Op::Pow => pow(a, b),
                Op::Lt => truth(a.v < b.v),
                Op::Le => truth(a.v <= b.v),
                Op::Gt => truth(a.v > b.v),
                Op::Ge => truth(a.v >= b.v),
                Op::Eq => truth(a.v == b.v),
                Op::Ne => truth(a.v != b.v),
                Op::And => truth(a.v > 0.5 && b.v > 0.5),
                Op::Or => truth(a.v > 0.5 || b.v > 0.5),
            }
        }
        Expr::Call(n, args) => {
            let mut x = Vec::with_capacity(args.len());
            for a in args {
                x.push(eval(a, at)?);
            }
            call(n, &x)?
        }
    })
}

fn pow(a: Slope, b: Slope) -> Slope {
    let v = powr(a.v, b.v);
    let mut d = 0.0;
    if a.d != 0.0 {
        d += b.v * powr(a.v, b.v - 1.0) * a.d;
    }
    if b.d != 0.0 && a.v > 0.0 {
        d += v * a.v.ln() * b.d;
    }
    Slope { v, d }
}

fn call(n: &str, x: &[Slope]) -> Result<Slope, String> {
    let Some((lo, hi)) = arity(n) else {
        return Err(match n {
            "ddt" | "idt" | "sdt" | "idtmod" | "delay" | "absdelay" | "laplace" => {
                format!("the function {n}() is not supported yet")
            }
            _ => format!("there is no function called {n}()"),
        });
    };
    if x.len() < lo || x.len() > hi {
        return Err(format!("{n}() takes {lo} to {hi} values, not {}", x.len()));
    }
    let a = x[0];
    let one = |v: f64, slope: f64| Slope { v, d: if a.d == 0.0 { 0.0 } else { slope * a.d } };
    Ok(match n {
        "sin" => one(a.v.sin(), a.v.cos()),
        "cos" => one(a.v.cos(), -a.v.sin()),
        "tan" => one(a.v.tan(), 1.0 / a.v.cos().powi(2)),
        "asin" | "arcsin" => one(a.v.asin(), 1.0 / (1.0 - a.v * a.v).sqrt()),
        "acos" | "arccos" => one(a.v.acos(), -1.0 / (1.0 - a.v * a.v).sqrt()),
        "atan" | "arctan" => one(a.v.atan(), 1.0 / (1.0 + a.v * a.v)),
        "sinh" => one(a.v.sinh(), a.v.cosh()),
        "cosh" => one(a.v.cosh(), a.v.sinh()),
        "tanh" => one(a.v.tanh(), 1.0 - a.v.tanh().powi(2)),
        "asinh" => one(a.v.asinh(), 1.0 / (a.v * a.v + 1.0).sqrt()),
        "acosh" => one(a.v.acosh(), 1.0 / (a.v * a.v - 1.0).sqrt()),
        "atanh" => one(a.v.atanh(), 1.0 / (1.0 - a.v * a.v)),
        "exp" => {
            let (v, d) = safe_exp(a.v);
            one(v, d)
        }
        "ln" | "log" => one(a.v.ln(), 1.0 / a.v),
        "log10" => one(a.v.log10(), 1.0 / (a.v * std::f64::consts::LN_10)),
        "db" => one(20.0 * a.v.abs().log10(), 20.0 / (a.v * std::f64::consts::LN_10)),
        "sqrt" => one(a.v.sqrt(), if a.v > 0.0 { 0.5 / a.v.sqrt() } else { 0.0 }),
        "square" => one(a.v * a.v, 2.0 * a.v),
        "abs" => one(a.v.abs(), if a.v < 0.0 { -1.0 } else { 1.0 }),
        "sgn" => one(if a.v == 0.0 { 0.0 } else { a.v.signum() }, 0.0),
        "floor" => one(a.v.floor(), 0.0),
        "ceil" => one(a.v.ceil(), 0.0),
        "int" => one(a.v.trunc(), 0.0),
        "nint" | "round" => one(a.v.round(), 0.0),
        "u" | "stp" => one(f64::from(a.v > 0.0), 0.0),
        "uramp" => one(a.v.max(0.0), f64::from(a.v > 0.0)),
        "buf" => one(f64::from(a.v > 0.5), 0.0),
        "inv" => one(f64::from(a.v <= 0.5), 0.0),
        "atan2" => {
            let b = x[1];
            let r = a.v * a.v + b.v * b.v;
            Slope { v: a.v.atan2(b.v), d: if r > 0.0 { (a.d * b.v - b.d * a.v) / r } else { 0.0 } }
        }
        "hypot" => {
            let (b, v) = (x[1], a.v.hypot(x[1].v));
            Slope { v, d: if v > 0.0 { (a.v * a.d + b.v * b.d) / v } else { 0.0 } }
        }
        "pow" => pow(a, x[1]),
        "pwr" | "pwrs" => {
            // pwr is |x|^y. pwrs keeps the sign of x.
            let mag = pow(Slope { v: a.v.abs(), d: if a.v < 0.0 { -a.d } else { a.d } }, x[1]);
            if n == "pwrs" && a.v < 0.0 { Slope { v: -mag.v, d: -mag.d } } else { mag }
        }
        "min" | "uplim" => x[..if n == "min" { x.len() } else { 2 }]
            .iter()
            .copied()
            .fold(a, |m, y| if y.v < m.v { y } else { m }),
        "max" | "dnlim" => x[..if n == "max" { x.len() } else { 2 }]
            .iter()
            .copied()
            .fold(a, |m, y| if y.v > m.v { y } else { m }),
        "limit" => {
            let (lo, hi) = if x[1].v <= x[2].v { (x[1], x[2]) } else { (x[2], x[1]) };
            if a.v < lo.v {
                lo
            } else if a.v > hi.v {
                hi
            } else {
                a
            }
        }
        "table" | "pwl" => table(a, &x[1..])?,
        "rand" | "random" | "white" => one(0.5 * f64::from(n != "white"), 0.0),
        // mc(nominal, tolerance): even within nominal × (1 ± tolerance).
        "mc" | "unif" if x.len() >= 2 => draw(false, 1.).map_or(a, |u| Slope { v: a.v * (1. + x[1].v * u), d: a.d * (1. + x[1].v * u) }),
        "aunif" if x.len() >= 2 => draw(false, 1.).map_or(a, |u| Slope { v: a.v + x[1].v * u, d: a.d }),
        // flat(x): even within -x and x. gauss(x): Gaussian with sigma x.
        "flat" => draw(false, 1.).map_or(one(0.0, 0.0), |u| Slope { v: a.v * u, d: a.d * u }),
        "gauss" if x.len() == 1 => draw(true, 3.).map_or(one(0.0, 0.0), |z| Slope { v: a.v * z, d: a.d * z }),
        // agauss(nominal, variation, sigmas): the variation is that many sigma.
        "agauss" if x.len() >= 2 => {
            let sigmas = x.get(2).map_or(1., |s| s.v).max(1e-12);
            draw(true, sigmas).map_or(a, |z| Slope { v: a.v + x[1].v / sigmas * z, d: a.d })
        }
        "gauss" | "mc" | "agauss" | "aunif" | "unif" => a,
        _ => return Err(format!("there is no function called {n}()")),
    })
}

fn table(a: Slope, p: &[Slope]) -> Result<Slope, String> {
    if p.len() % 2 != 0 {
        return Err("table() needs pairs of x and y values".into());
    }
    let n = p.len() / 2;
    let (px, py) = (|i: usize| p[2 * i].v, |i: usize| p[2 * i + 1].v);
    for i in 1..n {
        if px(i) < px(i - 1) {
            return Err("the x values of a table must go up".into());
        }
    }
    if a.v <= px(0) {
        return Ok(Slope { v: py(0), d: 0.0 });
    }
    for i in 1..n {
        if a.v <= px(i) && px(i) > px(i - 1) {
            let m = (py(i) - py(i - 1)) / (px(i) - px(i - 1));
            return Ok(Slope { v: py(i - 1) + m * (a.v - px(i - 1)), d: m * a.d });
        }
    }
    Ok(Slope { v: py(n - 1), d: 0.0 })
}

pub(crate) fn constant(n: &str) -> Option<f64> {
    Some(match n {
        "pi" => std::f64::consts::PI,
        "e" => std::f64::consts::E,
        "k" | "boltz" | "boltzmann" => crate::num::BOLTZMANN,
        "q" | "echarge" => crate::num::CHARGE,
        "kelvin" => -273.15,
        "c" => 299_792_458.0,
        "i" | "j" => return None,
        "true" | "yes" => 1.0,
        "false" | "no" => 0.0,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(t: &str) -> f64 {
        let e = Expr::parse(t).unwrap();
        eval(&e, &Inputs { vars: &[], seed: None, time: 0.0, temp_c: 27.0 }).unwrap().v
    }

    #[test]
    fn arithmetic() {
        assert_eq!(val("1+2*3"), 7.0);
        assert_eq!(val("-2^2"), -4.0);
        assert_eq!(val("2**-1"), 0.5);
        assert_eq!(val("2^3^2"), 512.0);
        assert_eq!(val("(1+2)*3k"), 9000.0);
        assert_eq!(val("10%4"), 2.0);
        assert_eq!(val("(-2)^3"), -8.0);
        assert_eq!(val("1>0 ? 5 : 6"), 5.0);
        assert_eq!(val("if(2<1,5,6)"), 6.0);
        assert_eq!(val("!(1&&0)||0"), 1.0);
        assert_eq!(val("min(3,1,2)+max(3,9)"), 10.0);
        assert_eq!(val("limit(7,5,1)"), 5.0);
        assert_eq!(val("table(1.5,1,10,2,20)"), 15.0);
        assert_eq!(val("pwrs(-3,2)"), -9.0);
        assert!((val("log10(1Meg)*pi") - 6.0 * std::f64::consts::PI).abs() < 1e-12);
    }

    #[test]
    fn node_names_are_taken_raw() {
        assert_eq!(Expr::parse("V(+V, n-1)").unwrap(), Expr::Volt("+V".into(), Some("n-1".into())));
        assert!(Expr::parse("V(a").is_err());
        assert!(Expr::parse("V()").is_err());
        assert!(Expr::parse("I(a,b)").is_err());
    }

    #[test]
    fn broken_expressions_say_why() {
        for (t, want) in [
            ("1+", "ends too early"),
            ("(1", "expected \")\""),
            ("1 2", "did not expect"),
            ("a;b", "does not belong"),
            ("4k7k", "is not a number"),
        ] {
            let e = Expr::parse(t).unwrap_err();
            assert!(e.contains(want), "{t}: {e}");
        }
    }

    #[test]
    fn deep_and_long_input_is_an_error_not_a_crash() {
        assert!(Expr::parse(&"(".repeat(100_000)).is_err());
        assert!(Expr::parse(&"-".repeat(100_000)).is_err());
        assert!(Expr::parse(&"1?".repeat(40_000)).is_err());
        assert!(Expr::parse(&"1+".repeat(40_000)).is_err());
        assert!(Expr::parse(&("2^".repeat(40_000) + "1")).is_err());
    }

    #[test]
    fn slopes_match_differences() {
        for t in [
            "sin(x)*x", "exp(x/3)", "x^3", "3^x", "tanh(2*x)", "sqrt(x)+ln(x)", "atan2(x,2)", "hypot(x,3)",
            "1/x", "table(x,0,0,1,5,2,1)", "limit(x,0,1)", "pwrs(x,1.5)", "x>1?x*x:x", "max(x,2)", "asinh(x)",
        ] {
            let e = Expr::parse(t)
                .unwrap()
                .rewrite::<()>(&mut |e| Ok((*e == Expr::Name("x".into())).then_some(Expr::Var(0))))
                .unwrap();
            let at = |x: f64| {
                eval(&e, &Inputs { vars: &[x], seed: Some(0), time: 0.0, temp_c: 27.0 }).unwrap()
            };
            for x in [0.4, 1.3, 2.7] {
                let h = 1e-6;
                let want = (at(x + h).v - at(x - h).v) / (2.0 * h);
                assert!((at(x).d - want).abs() < 1e-6 * (1.0 + want.abs()), "{t} at {x}: {} {want}", at(x).d);
            }
        }
    }
}
