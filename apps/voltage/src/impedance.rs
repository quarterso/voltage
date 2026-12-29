//! `voltage impedance BOARD.kicad_pcb`: how wide a trace of 50 Ω is on each copper layer, from the stackup in the board itself.
//!
//! An outer layer is a microstrip over the next copper layer: Hammerstad and Jensen, 1980, with the thickness of the copper
//! ([`crate::calc`]). An inner one lies between two planes: Wheeler's stripline of 1978, and when the planes are not equally
//! far or the dielectrics differ, each side is half of a centred line of its own height, and the halves add as capacitances:
//! y = 1 / (2 · Z of a centred line in air with b = 2h + t), Z = k / √((y1 + y2) · (εr1 · y1 + εr2 · y2)).
//! The halves alone read up to 8 % high where one plane is much nearer. k = 1 - 0.19 a² (1 - 2.7 t/b) / (1 + 1.9 w/b), with
//! a = (h2 - h1) / (h2 + h1) and b the whole distance, takes that away. It is from no book: it was fitted here to a field solver
//! and is within 2 % of it for h1 of b/16 and more, w of b/20 to 5b and t up to 0.15b. A line outside of that is Not checked.
//! All are held against a field solver in tests/calc_design.rs. The papers themselves were not opened.
//!
//! The next layer has to be a plane, and the board does not show here whether copper really lies under the trace: a layer of
//! the type "power" counts as one, others only when they are named with --plane.

use quarter_board::node::{Node, parse};
use serde_json::json;

use crate::calc::board::stripline;
use crate::calc::strip;

pub const USAGE: &str = "usage: voltage impedance BOARD.kicad_pcb [--ohms 50] [--plane LAYER]... [--json]\n         the width of a trace of that impedance on every copper layer, from the stackup of the board. A layer beside it counts as a plane when the board calls it power, or when --plane names it; exit 0 every signal layer has its width, 5 one could not be worked out, 2 refused";

#[derive(Debug, Clone, PartialEq)]
struct Copper {
    name: String,
    /// In mm.
    thick: Option<f64>,
    plane: bool,
}

/// What lies between two copper layers: how high in mm, and its dielectric constant.
type Between = Result<(f64, f64), String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Width {
    pub layer: String,
    pub how: String,
    /// The width in mm, and the impedance of the same width when every dielectric is 10 % thinner and 10 % thicker.
    pub width: Result<(f64, f64, f64), String>,
}

/// A positive number of a list such as `(thickness 0.48 locked)`.
fn number(n: &Node) -> Option<f64> {
    n.at(1).parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.)
}

fn stack(text: &str) -> Result<(Vec<Copper>, Vec<Between>), String> {
    let root = parse(text)?;
    if root.name() != "kicad_pcb" {
        return Err("it is not a KiCad board (.kicad_pcb)".into());
    }
    let kinds: Vec<(String, String)> = root.one("layers").map(|l| l.items().iter().skip(1).map(|n| (n.at(1).to_string(), n.at(2).to_string())).collect()).unwrap_or_default();
    let stack = root.one("setup").and_then(|s| s.one("stackup")).ok_or("the board has no stackup. Fill in Board Setup, Physical Stackup in KiCad and save it")?;
    let (mut copper, mut between) = (Vec::<Copper>::new(), Vec::<Between>::new());
    let mut open: Option<Between> = None;
    for l in stack.all("layer") {
        let (name, kind) = (l.at(1).to_string(), l.one("type").map_or("", |t| t.at(1)).to_lowercase());
        if kind == "copper" {
            if !copper.is_empty() {
                between.push(open.take().unwrap_or_else(|| Err("nothing lies between the two copper layers in the stackup".into())));
            }
            open = None;
            let plane = kinds.iter().any(|(n, k)| *n == name && k == "power");
            copper.push(Copper { thick: l.one("thickness").and_then(number), plane, name });
        } else if !copper.is_empty() && !kind.contains("mask") && !kind.contains("paste") && !kind.contains("silk") {
            // One dielectric, or several sheets of one (addsublayer): each has its thickness and its constant.
            let (high, er): (Vec<Option<f64>>, Vec<Option<f64>>) = (l.all("thickness").map(number).collect(), l.all("epsilon_r").map(number).collect());
            let sheets = 1 + l.items().iter().filter(|i| i.is_word("addsublayer")).count();
            let this: Between = (|| {
                let all = |v: &[Option<f64>], what: &str| if v.len() == sheets { v.iter().copied().collect::<Option<Vec<f64>>>() } else { None }.ok_or_else(|| format!("{name} has no {what} in the stackup"));
                let (h, e) = (all(&high, "thickness")?, all(&er, "dielectric constant")?);
                if e.iter().any(|v| *v < 1.) {
                    return Err(format!("{name} has a dielectric constant below 1"));
                }
                Ok((h.iter().sum(), series(&h, &e)))
            })();
            open = Some(match (open.take(), this) {
                (None, t) => t,
                (Some(Ok((h, e))), Ok((k, f))) => Ok((h + k, series(&[h, k], &[e, f]))),
                (Some(Err(e)), _) | (_, Err(e)) => Err(e),
            });
        }
    }
    if copper.len() < 2 {
        return Err(format!("the stackup has {} copper layer{}, and a trace needs a plane beside it", copper.len(), if copper.len() == 1 { "" } else { "s" }));
    }
    Ok((copper, between))
}

/// Sheets one over the other, as capacitors in series.
fn series(h: &[f64], er: &[f64]) -> f64 {
    h.iter().sum::<f64>() / h.iter().zip(er).map(|(h, e)| h / e).sum::<f64>()
}

/// A line between two planes: the distance and the constant to each side, and the copper, all in one unit.
pub fn inner(w: f64, t: f64, a: (f64, f64), b: (f64, f64)) -> f64 {
    let half = |h: f64| { let b = 2. * h + t; 1. / (2. * stripline(w / b, t / b)) };
    let (ya, yb) = (half(a.0), half(b.0));
    let all = a.0 + b.0 + t;
    let off = (a.0 - b.0) / (a.0 + b.0);
    let k = 1. - 0.19 * off * off * (1. - 2.7 * t / all) / (1. + 1.9 * w / all);
    k / ((ya + yb) * (a.1 * ya + b.1 * yb)).sqrt()
}

/// The width at which a falling impedance is the wanted one, between a fiftieth and sixty times the height.
fn width(want: f64, h: f64, of: impl Fn(f64) -> f64) -> Result<f64, String> {
    let (mut a, mut b) = (h * 0.02, h * 60.);
    if !(of(b)..=of(a)).contains(&want) {
        return Err(format!("no width gives it here: from {:.3} mm to {:.1} mm wide it goes from {:.0} Ω to {:.0} Ω", a, b, of(a), of(b)));
    }
    for _ in 0..80 {
        let m = (a * b).sqrt();
        if of(m) > want { a = m } else { b = m }
    }
    Ok((a * b).sqrt())
}

pub fn widths(text: &str, want: f64, planes: &[String]) -> Result<Vec<Width>, String> {
    let (mut copper, between) = stack(text)?;
    for p in planes {
        copper.iter_mut().find(|c| c.name.eq_ignore_ascii_case(p)).ok_or_else(|| format!("the stackup has no copper layer {p}"))?.plane = true;
    }
    let n = copper.len();
    let mut out = vec![];
    for (i, c) in copper.iter().enumerate().filter(|(_, c)| !c.plane) {
        let beside: Vec<usize> = i.checked_sub(1).into_iter().chain((i + 1 < n).then_some(i + 1)).collect();
        let how = format!("{} {}", if beside.len() == 1 { "microstrip over" } else { "stripline between" }, beside.iter().map(|k| copper[*k].name.as_str()).collect::<Vec<_>>().join(" and "));
        let made = (|| {
            if let Some(k) = beside.iter().find(|k| !copper[**k].plane) {
                return Err(format!("{} beside it is not called a plane in the board. If it is one under the trace, add --plane {}", copper[*k].name, copper[*k].name));
            }
            let t = c.thick.ok_or_else(|| format!("{} has no thickness in the stackup", c.name))?;
            let gaps = beside.iter().map(|k| between[(*k).min(i)].clone()).collect::<Result<Vec<_>, String>>()?;
            let of = |w: f64, k: f64| match gaps[..] {
                [(h, er)] => strip(w, h * k, t, er).0,
                [a, b] => inner(w, t, (a.0 * k, a.1), (b.0 * k, b.1)),
                _ => f64::NAN,
            };
            let near = gaps.iter().map(|g| g.0).fold(f64::INFINITY, f64::min);
            if t > near {
                return Err(format!("the copper of {} is thicker than the dielectric beside it, and the formulas do not hold there", c.name));
            }
            let w = width(want, near, |w| of(w, 1.))?;
            if let [a, b] = gaps[..] {
                let all = a.0 + b.0 + t;
                if near < all / 16. || t > 0.15 * all || !(all / 20. ..=5. * all).contains(&w) {
                    return Err("one plane is so much nearer than the other, or the copper so thick, that the formula was not proven there".into());
                }
            }
            Ok((w, of(w, 0.9), of(w, 1.1)))
        })();
        out.push(Width { layer: c.name.clone(), how, width: made });
    }
    if out.is_empty() {
        return Err("every copper layer of the board is a plane, so there is no layer for a trace".into());
    }
    Ok(out)
}

const NOT_IN_IT: &str = "Not in it: solder mask (it takes some ohms from an outer trace), the roughness and the sloped edges of the copper, and what the board house really presses. The board does not show whether the plane is whole under the trace. Ask the board house for its own stackup and its own width before you order controlled impedance.";

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(command(args))
}

fn command(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut ohms, mut planes, mut as_json) = (None::<String>, 50., vec![], false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ohms" => {
                let t = crate::cmd::next(&a, &mut args)?;
                ohms = t.trim().trim_end_matches(['Ω', 'Ω']).trim().parse::<f64>().ok().filter(|v| (5. ..=300.).contains(v)).ok_or_else(|| format!("\"{t}\" is not an impedance from 5 to 300 Ω"))?;
            }
            "--plane" => planes.push(crate::cmd::next(&a, &mut args)?),
            "--json" => as_json = true,
            x if x.starts_with("--") || file.is_some() => return Err(format!("\"{x}\" is not known here. {USAGE}")),
            _ => file = Some(a),
        }
    }
    let file = file.ok_or(USAGE)?;
    let text = quarter_report::read_file(&file, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{file} was not opened: {e}"))?;
    let all = widths(&String::from_utf8(text).map_err(|_| format!("{file} is not a text file, so it is no KiCad board"))?, ohms, &planes).map_err(|e| format!("{file}: {e}"))?;
    let code = if all.iter().any(|w| w.width.is_err()) { 5 } else { 0 };
    if as_json {
        println!("{:#}", json!({"ohms": ohms, "exit_code": code, "not_in_it": NOT_IN_IT, "layers": all.iter().map(|w| json!({"layer": w.layer, "how": w.how, "width_mm": w.width.as_ref().ok().map(|x| x.0), "ohms_if_10_percent_thinner": w.width.as_ref().ok().map(|x| x.1), "ohms_if_10_percent_thicker": w.width.as_ref().ok().map(|x| x.2), "not_checked": w.width.as_ref().err()})).collect::<Vec<_>>()}));
        return Ok(code);
    }
    println!("A trace of {ohms} Ω, from the stackup in {file}:");
    for w in &all {
        match &w.width {
            Ok((mm, thin, thick)) => println!("  {}: {mm:.3} mm wide, {}. The same width is {thin:.1} Ω with a dielectric 10 % thinner, and {thick:.1} Ω with one 10 % thicker", w.layer, w.how),
            Err(e) => println!("  {}: Not checked, {}: {e}.", w.layer, w.how),
        }
    }
    println!("{NOT_IN_IT}");
    Ok(code)
}
