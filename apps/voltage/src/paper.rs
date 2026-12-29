//! `voltage plot SCHEMATIC --to SHEETS.html|SHEET.svg` (row 45): a KiCad schematic on paper, every sheet at its true size with its title
//! block, to print or to save as a PDF. `voltage where SCHEMATIC BOARD NAME` (row 42) finds a component, a pin or a net in the schematic
//! and on the board, and `--to` writes one page with both, where a click on one marks it in the other.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use quarter_board::node::{parse, Node};
use quarter_plan::{Plan, Shape, Side};

use crate::wired::{At, Wired};

pub const USAGE: &str = "usage: voltage plot SCHEMATIC.kicad_sch|PROJECT --to SHEETS.html|SHEET.svg [--force]\n         a schematic to print: .html has every sheet on a page of its own size, and the browser prints it or saves it as a PDF; .svg holds a schematic of one sheet; exit codes: 0 written, 2 could not run, 5 written, and something of the schematic is not on the page";
pub const WHERE: &str = "usage: voltage where SCHEMATIC.kicad_sch|PROJECT BOARD.kicad_pcb [NAME] [--at X,Y] [--to PAGE.html] [--force]\n         finds NAME in the schematic and on the board: a component (R1), a pin (U1.3) or a net. --at finds the pad at a place of the board in mm, and the pin it belongs to. --to writes both drawings on one page: a click on a component marks it in both, and a click with Shift, or on a wire or a track, marks its net; exit codes: 0 it is in both, 2 could not run, 3 it is in one of the two only";

/// A sheet as it is used in the project: a file that is used twice is two of them.
struct Page {
    name: String,
    plan: Plan,
    /// Width and height of the paper in mm.
    size: (f32, f32),
    title: Vec<String>,
    /// The reference of each part of the drawing, and the net of each of its items, "" for none.
    parts: Vec<String>,
    nets: Vec<String>,
}

pub(crate) fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The paper of a sheet in mm.
fn paper(root: &Node) -> Option<(f32, f32)> {
    let p = root.one("paper")?;
    let (w, h) = match p.at(1) {
        "A5" => (210., 148.),
        "A4" => (297., 210.),
        "A3" => (420., 297.),
        "A2" => (594., 420.),
        "A1" => (841., 594.),
        "A0" => (1189., 841.),
        "A" | "USLetter" => (279.4, 215.9),
        "B" | "USLedger" => (431.8, 279.4),
        "C" => (558.8, 431.8),
        "D" => (863.6, 558.8),
        "E" => (1117.6, 863.6),
        "USLegal" => (355.6, 215.9),
        "User" => (p.num(2), p.num(3)),
        _ => return None,
    };
    if !(w > 0. && h > 0.) {
        return None;
    }
    Some(if p.items().iter().any(|i| i.is_word("portrait")) { (h, w) } else { (w, h) })
}

fn close(a: At, b: (f32, f32)) -> bool {
    let to = |v: f32| (f64::from(v) * 1e4).round() as i64;
    (a.0 - to(b.0)).abs() <= 5 && (a.1 - to(b.1)).abs() <= 5
}

/// Every sheet of a schematic in the order of [`Wired::sheets`].
fn pages(path: &Path) -> Result<(Vec<Page>, Wired), String> {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let first = quarter_report::read_text(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", path.display()))?;
    let open = crate::work::beside(&dir);
    let w = crate::wired::read(&first, &open)?;
    let names = w.names();
    let mut todo: Vec<(String, String, String)> = vec![("/".into(), String::new(), first)];
    let mut out = vec![];
    let mut k = 0;
    while k < todo.len() {
        let (name, folder, text) = todo[k].clone();
        let root = parse(&text)?;
        for s in root.all("sheet") {
            let file = s.field(&["Sheetfile", "Sheet file"]);
            let file = if folder.is_empty() { file } else { format!("{folder}/{file}") };
            let text = open(&file).ok_or_else(|| format!("its sheet {file} is not there"))?;
            todo.push((format!("{name}{}/", s.field(&["Sheetname", "Sheet name"])), file.rsplit_once('/').map_or(String::new(), |f| f.0.into()), text));
        }
        if w.sheets.get(k) != Some(&name) {
            return Err("its sheets could not be followed".into());
        }
        let mut plan = crate::plan::read(&text)?.plan;
        // The same sheet used twice has other references each time.
        let parts: Vec<String> = plan.parts.iter().map(|p| w.units.iter().find(|u| u.sheet == k && close(u.at, p.at)).map_or(p.name.clone(), |u| u.name.clone())).collect();
        let old: Vec<String> = plan.parts.iter().map(|p| p.name.clone()).collect();
        for i in plan.items.iter_mut().filter(|i| i.part > 0) {
            let n = i.part as usize - 1;
            if let Shape::Text { text, .. } = &mut i.shape {
                if *text == old[n] {
                    *text = parts[n].clone();
                }
            }
        }
        let net_at = |p: (f32, f32), q: (f32, f32)| {
            let wire = w.wires.iter().find(|x| x.sheet == k && (close(x.from, p) && close(x.to, q) || close(x.from, q) && close(x.to, p))).map(|x| x.net);
            let pin = || w.units.iter().filter(|u| u.sheet == k).flat_map(|u| &u.pins).find(|x| close(x.at, p)).map(|x| x.net);
            wire.or_else(pin).map_or(String::new(), |n| names[n].clone())
        };
        let nets = plan.items.iter().map(|i| match &i.shape {
            // Wires, and the lines of pins from their ends.
            Shape::Line { points, .. } if matches!(i.layer, 1 | 3) && points.len() > 1 => net_at(points[0], points[1]),
            _ => String::new(),
        }).collect();
        let block = root.one("title_block");
        let say = |k: &str| block.and_then(|b| b.one(k)).map(|n| n.at(1).to_string()).filter(|t| !t.is_empty());
        let mut title = vec![say("title").unwrap_or_else(|| path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()))];
        title.push([say("company"), say("rev").map(|r| format!("Rev {r}")), say("date")].into_iter().flatten().collect::<Vec<_>>().join("   "));
        let size = paper(&root).ok_or_else(|| format!("the paper size of sheet {name} is not known"))?;
        out.push(Page { name, plan, size, title, parts, nets });
        k += 1;
    }
    let many = out.len();
    for (i, p) in out.iter_mut().enumerate() {
        p.title.push(format!("Sheet {} of {many}: {}", i + 1, p.name));
    }
    Ok((out, w))
}

/// Text with a line over what stands in "~{...}".
fn barred(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, more)) = rest.split_once("~{") {
        let Some((inside, after)) = more.split_once('}') else { break };
        out += &format!("{}<tspan text-decoration=\"overline\">{}</tspan>", xml(before), xml(inside));
        rest = after;
    }
    out + &xml(rest)
}

/// The items of a drawing as SVG, layer by layer. `more` gives the attributes of an item by its place in the list.
fn items(plan: &Plan, more: &dyn Fn(usize) -> String) -> String {
    let mut out = String::new();
    for (l, layer) in plan.layers.iter().enumerate().filter(|l| l.1.on) {
        let ink = format!("#{:02x}{:02x}{:02x}", layer.ink[0], layer.ink[1], layer.ink[2]);
        let _ = writeln!(out, "<g opacity=\"{:.2}\">", layer.cover);
        for (n, i) in plan.items.iter().enumerate().filter(|i| i.1.layer as usize == l) {
            let own = more(n);
            match &i.shape {
                Shape::Line { points, wide } => {
                    let p = points.iter().map(|p| format!("{:.3},{:.3}", p.0, p.1)).collect::<Vec<_>>().join(" ");
                    let _ = writeln!(out, "<polyline points=\"{p}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"{wide:.3}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{own}/>");
                }
                Shape::Area(loops) => {
                    let d: String = loops.iter().filter(|l| !l.is_empty()).map(|l| format!("M{}Z", l.iter().map(|p| format!("{:.3} {:.3}", p.0, p.1)).collect::<Vec<_>>().join("L"))).collect();
                    let _ = writeln!(out, "<path d=\"{d}\" fill=\"{ink}\" fill-rule=\"evenodd\"{own}/>");
                }
                Shape::Text { at, text, high, turn, across, up } => {
                    let lines: Vec<&str> = text.lines().collect();
                    let tall = high * (1. + 1.6 * (lines.len().max(1) - 1) as f32);
                    let top = match up { Side::Start => 0., Side::Middle => -tall / 2., Side::End => -tall };
                    let side = match across { Side::Start => "start", Side::Middle => "middle", Side::End => "end" };
                    for (k, line) in lines.iter().enumerate() {
                        let y = at.1 + top + high * (1. + 1.6 * k as f32);
                        // A capital is 0.72 of the size of its letters.
                        let _ = writeln!(out, "<text x=\"{:.3}\" y=\"{y:.3}\" font-size=\"{:.3}\" text-anchor=\"{side}\" fill=\"{ink}\" transform=\"rotate({:.2} {:.3} {:.3})\"{own}>{}</text>", at.0, high / 0.72, -turn, at.0, at.1, barred(line));
                    }
                }
            }
        }
        out += "</g>\n";
    }
    out
}

/// One sheet with its frame and its title block, at its true size.
fn sheet(p: &Page, class: &str) -> String {
    let (w, h) = p.size;
    let mut out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"{class}\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\" font-family=\"sans-serif\">\n<rect width=\"{w}\" height=\"{h}\" fill=\"#fff\"/>\n");
    out += &items(&p.plan, &|n| marks(p.plan.items[n].part.checked_sub(1).map_or("", |i| p.parts[i as usize].as_str()), &p.nets[n]));
    let _ = writeln!(out, "<rect x=\"10\" y=\"10\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#444\" stroke-width=\"0.2\"/>", w - 20., h - 20.);
    for (k, t) in p.title.iter().enumerate() {
        let _ = writeln!(out, "<text x=\"{}\" y=\"{}\" font-size=\"3\" text-anchor=\"end\" fill=\"#444\">{}</text>", w - 12., h - 22. + 4.5 * k as f32, xml(t));
    }
    out + "</svg>\n"
}

fn marks(part: &str, net: &str) -> String {
    let one = |k: &str, v: &str| if v.is_empty() { String::new() } else { format!(" data-{k}=\"{}\"", xml(v)) };
    one("p", part) + &one("n", net)
}

/// What of the drawing is not on its paper.
fn missing(p: &Page) -> Vec<String> {
    let mut out: Vec<String> = p.plan.left_out.iter().map(|l| format!("Sheet {}: {}", p.name, l.trim_end_matches('.'))).collect();
    let r = p.plan.room;
    if !p.plan.items.is_empty() && (r.0 .0 < 0. || r.0 .1 < 0. || r.1 .0 > p.size.0 || r.1 .1 > p.size.1) {
        out.push(format!("Sheet {}: something reaches over the edge of the paper", p.name));
    }
    out
}

fn put(to: &Path, text: &str, force: bool) -> Result<(), String> {
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(to).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", to.display()))
}

/// The words, `--to` and `--force` of both commands.
fn given(mut args: impl Iterator<Item = String>, usage: &str) -> Result<(Vec<String>, Option<PathBuf>, Option<String>, bool), String> {
    let (mut files, mut to, mut at, mut force) = (vec![], None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--at" => at = Some(crate::cmd::next(&a, &mut args)?),
            "--force" => force = true,
            x if x.starts_with("--") => return Err(usage.into()),
            _ => files.push(a),
        }
    }
    Ok((files, to, at, force))
}

fn ends(p: &Path, kind: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(kind))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(plot(args))
}

pub fn cli_where(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(find(args))
}

fn plot(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, to, at, force) = given(args, USAGE)?;
    let ([file], Some(to), None) = (files.as_slice(), to, at) else { return Err(USAGE.into()) };
    let root = crate::netlist::load(file.as_ref())?.path;
    let (all, _) = pages(&root)?;
    let text = if ends(&to, "svg") {
        let [one] = all.as_slice() else { return Err(format!("the schematic has {} sheets, and an .svg holds one. Use --to with a name that ends with .html", all.len())) };
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", sheet(one, "s0"))
    } else if ends(&to, "html") {
        // Each sheet names the page it is printed on, so that an A3 sheet comes out as A3.
        let styles: String = all.iter().enumerate().map(|(k, p)| format!("@page s{k} {{ size: {}mm {}mm; margin: 0 }}\n.s{k} {{ page: s{k} }}\n", p.size.0, p.size.1)).collect();
        let sheets: String = all.iter().enumerate().map(|(k, p)| sheet(p, &format!("s{k}"))).collect();
        format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n{styles}body {{ margin: 0 }}\nsvg {{ display: block; break-after: page }}\n@media screen {{ body {{ background: #ddd }} svg {{ margin: 8px auto; box-shadow: 0 1px 4px #888 }} }}\n</style>\n</head>\n<body>\n{sheets}</body>\n</html>\n", xml(&all[0].title[0]))
    } else {
        return Err(format!("{} ends with neither .html nor .svg", to.display()));
    };
    put(&to, &text, force)?;
    let odd: Vec<String> = all.iter().flat_map(missing).collect();
    println!("Written: {}, {} {}, {} components. Print it at 100 %.", to.display(), all.len(), if all.len() == 1 { "sheet" } else { "sheets" }, all.iter().flat_map(|p| &p.parts).collect::<BTreeSet<_>>().len());
    odd.iter().for_each(|o| println!("[not checked] {o}."));
    Ok(if odd.is_empty() { 0 } else { 5 })
}

fn find(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, to, at, force) = given(args, WHERE)?;
    let (sch, pcb, name) = match (files.as_slice(), &at) {
        ([s, b], _) => (s, b, None),
        ([s, b, n], None) => (s, b, Some(n.clone())),
        _ => return Err(WHERE.into()),
    };
    if name.is_none() && at.is_none() && to.is_none() {
        return Err(WHERE.into());
    }
    if to.as_ref().is_some_and(|t| !ends(t, "html")) {
        return Err("--to names a page that ends with .html".into());
    }
    let loaded = crate::netlist::load(sch.as_ref())?;
    let board = crate::pcb::load(pcb.as_ref())?;
    let (all, w) = pages(&loaded.path)?;
    let mut code = 0;
    let name = match at {
        None => name,
        Some(at) => {
            let (x, y) = at.split_once(',').and_then(|(x, y)| Some((x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?))).ok_or("--at is a place x,y in mm")?;
            let dot = crate::copper::Shape { points: vec![(x, y)], ..Default::default() };
            let hit = board.feet.iter().flat_map(|f| f.pads.iter().map(move |p| (f, p))).find(|(_, p)| crate::copper::pad(p).iter().any(|s| !s.guess && s.apart(&dot, 1e-6).is_some()));
            let (f, p) = hit.ok_or_else(|| format!("there is no pad at {at}"))?;
            println!("At {at}: {} pad {}, net {}.", f.reference, p.number, if p.net.is_empty() { "none" } else { &p.net });
            Some(format!("{}.{}", f.reference, p.number))
        }
    };
    if let Some(name) = &name {
        let (here, there) = (in_schematic(&w, name), on_board(&board, name));
        if here.is_empty() && there.is_empty() {
            return Err(format!("{name} is no component, pin or net of the schematic or the board"));
        }
        let mut say = |which: &str, all: &[String]| {
            if all.is_empty() {
                println!("{which}: {name} is not there.");
                code = 3;
            }
            all.iter().for_each(|l| println!("{which}: {l}"));
        };
        say("Schematic", &here);
        say("Board", &there);
    }
    if let Some(to) = to {
        let text = quarter_report::read_text(pcb, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{pcb} was not opened: {e}"))?;
        put(&to, &both(&all, &crate::plan::read(&text)?.plan, name.as_deref()), force)?;
        println!("Written: {}.", to.display());
    }
    Ok(code)
}

/// Whether a net is called this, by its whole name or by what follows the last stroke.
fn called(net: &str, name: &str) -> bool {
    !net.is_empty() && (net.trim_start_matches('/') == name.trim_start_matches('/') || net.rsplit('/').next() == Some(name))
}

fn in_schematic(w: &Wired, name: &str) -> Vec<String> {
    let names = w.names();
    let mm = |p: At| format!("{:.2}, {:.2}", p.0 as f64 / 1e4, p.1 as f64 / 1e4);
    let sheet = |k: usize| w.sheets.get(k).cloned().unwrap_or_default();
    let mut out: Vec<String> = w.units.iter().filter(|u| u.name == name).map(|u| format!("{name} ({}) on sheet {} at {}", u.value, sheet(u.sheet), mm(u.at))).collect();
    if let Some((part, pin)) = name.rsplit_once('.') {
        for u in w.units.iter().filter(|u| u.name == part) {
            out.extend(u.pins.iter().filter(|p| crate::netlist::numbers(&p.number).iter().any(|n| n == pin)).map(|p| format!("{name} on sheet {} at {}, net {}", sheet(u.sheet), mm(p.at), names[p.net])));
        }
    }
    let on: Vec<usize> = (0..names.len()).filter(|n| called(&names[*n], name)).collect();
    for n in on {
        let pins: Vec<String> = w.units.iter().filter(|u| !u.name.starts_with('#')).flat_map(|u| u.pins.iter().filter(|p| p.net == n).map(|p| format!("{}.{} on sheet {} at {}", u.name, p.number, sheet(u.sheet), mm(p.at))).collect::<Vec<_>>()).collect();
        if !pins.is_empty() {
            out.push(format!("net {}: {}", names[n], pins.join("; ")));
        }
    }
    out
}

fn on_board(b: &crate::pcb::Pcb, name: &str) -> Vec<String> {
    let side = |back: bool| if back { "bottom" } else { "top" };
    let mut out: Vec<String> = b.feet.iter().filter(|f| f.reference == name).map(|f| format!("{name} ({}) on the {} at {:.2}, {:.2}", f.value, side(f.back), f.at.0, f.at.1)).collect();
    if let Some((part, pin)) = name.rsplit_once('.') {
        for f in b.feet.iter().filter(|f| f.reference == part) {
            out.extend(f.pads.iter().filter(|p| p.number == pin).map(|p| format!("{name} on the {} at {:.2}, {:.2}, net {}", side(f.back), p.mid.0, p.mid.1, if p.net.is_empty() { "none" } else { &p.net })));
        }
    }
    let nets: BTreeSet<&str> = b.feet.iter().flat_map(|f| &f.pads).map(|p| p.net.as_str()).filter(|n| called(n, name)).collect();
    for n in nets {
        let pads: Vec<String> = b.feet.iter().flat_map(|f| f.pads.iter().filter(|p| p.net == n).map(|p| format!("{}.{} at {:.2}, {:.2}", f.reference, p.number, p.mid.0, p.mid.1)).collect::<Vec<_>>()).collect();
        out.push(format!("net {n}: {}", pads.join("; ")));
    }
    out
}

const SCRIPT: &str = r#"
const all = [...document.querySelectorAll('[data-p],[data-n]')];
function mark(kind, name) {
  all.forEach(e => e.classList.toggle('on', name !== '' && e.dataset[kind] === name));
  document.getElementById('said').textContent = name === '' ? 'Click a component. Click with Shift, or on a wire or a track, for its net.' : (kind === 'p' ? 'Component ' : 'Net ') + name;
  for (const half of document.querySelectorAll('.half')) {
    const first = half.querySelector('.on');
    if (first) first.scrollIntoView({ block: 'center', inline: 'center' });
  }
}
document.addEventListener('click', e => {
  const t = e.target.closest('[data-p],[data-n]');
  if (!t) return mark('p', '');
  const net = t.dataset.n && (e.shiftKey || !t.dataset.p);
  mark(net ? 'n' : 'p', net ? t.dataset.n : t.dataset.p || '');
});
const start = document.body.dataset.start || '';
const kind = all.some(e => e.dataset.p === start) ? 'p' : 'n';
mark(kind, start);
"#;

/// Both drawings beside each other, each item with its component and its net.
fn both(sheets: &[Page], board: &Plan, start: Option<&str>) -> String {
    let left: String = sheets.iter().map(|p| sheet(p, "sheet")).collect();
    let r = board.room;
    let (x, y, w, h) = (r.0 .0 - 3., r.0 .1 - 3., r.1 .0 - r.0 .0 + 6., r.1 .1 - r.0 .1 + 6.);
    let drawn = items(board, &|n| {
        let i = &board.items[n];
        marks(i.part.checked_sub(1).map_or("", |k| board.parts[k as usize].name.as_str()), board.nets.get(i.net as usize).map_or("", String::as_str))
    });
    // A pin marks its component, and a net is marked by the name that the page has for it.
    let start = start.map(|s| {
        let part = s.rsplit_once('.').map_or(s, |p| p.0);
        let is = |n: &str| sheets.iter().any(|p| p.parts.iter().any(|x| x == n));
        if is(s) { s.to_string() } else if is(part) { part.to_string() } else { board.nets.iter().find(|n| called(n, s)).cloned().unwrap_or_default() }
    }).unwrap_or_default();
    format!("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Schematic and board</title>\n<style>\nbody {{ margin: 0; font: 14px sans-serif }}\n#said {{ height: 28px; line-height: 28px; padding: 0 12px }}\n.two {{ display: flex; height: calc(100vh - 28px) }}\n.half {{ flex: 1; overflow: auto; border-top: 1px solid #ccc; border-left: 1px solid #ccc }}\n[data-p], [data-n] {{ cursor: pointer }}\n.on {{ stroke: #ff7a00; fill-opacity: 1 }}\ntext.on, path.on {{ fill: #ff7a00; stroke: none }}\n</style>\n</head>\n<body data-start=\"{}\">\n<div id=\"said\"></div>\n<div class=\"two\">\n<div class=\"half\">\n{left}</div>\n<div class=\"half\">\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" viewBox=\"{x:.3} {y:.3} {w:.3} {h:.3}\" font-family=\"sans-serif\">\n{drawn}</svg>\n</div>\n</div>\n<script>{SCRIPT}</script>\n</body>\n</html>\n", xml(&start), w * 10.)
}
