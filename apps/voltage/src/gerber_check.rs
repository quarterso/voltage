//! `voltage gerber-check FOLDER`: the exact files that go to a board house, read back and held against what it can make. The
//! files may come from any program. The reading and the measuring are in `crates/gerber`, whose README names its sources and
//! what it does not do; here each finding becomes PASS, FAIL or Not checked, and nothing that was not read whole can pass.

use std::path::Path;

use quarter_gerber::check::SAME_MM;
use quarter_gerber::{check, folder, Board, Finding, Level, Limits, Report as Found, Role, Rules, P};
use quarter_report::{Answer, Cell, Part, Table, Verdict};

pub const USAGE: &str = "usage: voltage gerber-check FOLDER [HOUSE.csv] [--track MM] [--gap MM] [--drill MM] [--wall MM] [--drill-max MM] [--layers N] [--half-holes N] [--without mask|holes|mask,holes] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the Gerber and Excellon files of a folder, from any program, before you order: every file read whole, every layer there, the outline closed, copper and holes inside it, and the narrowest track, the narrowest gap, the smallest drill and the least wall between two holes or slots against the numbers of your board house, in mm. HOUSE.csv is the table of voltage fab: Rule,Value,From, of which track width, clearance, drill and hole to hole are used. --layers is the number of copper layers that you order. --without says that a board has no solder mask or no holes. The whole width of every drill has to lie inside the outline; a board with plated half holes on its edge says how many there are with --half-holes, and then their pads may reach over it too; holes that are not plated never pass there. The narrowest track is that of the drawn lines; a filled area that may be narrower than the limit somewhere is Not checked, for some programs write their tracks as areas; nets are not known, so a short is not seen; annular rings are in voltage fab; exit codes: 0 all passed, 2 could not run, 3 a check failed, 5 a limit is not given or something is not sure";

/// The findings of `crates/gerber` that belong to one check. Those that belong to none stand under the files, so that none is lost.
const LAYERS: &[&str] = &["layer-missing", "layer-extra", "layer-count", "twice", "unknown-layer", "no-drill", "drill-as-gerber"];
const OUTLINE: &[&str] = &["outline-open", "outline-empty", "outline-clear"];
const COPPER: &[&str] = &["copper-outside", "copper-not-whole"];
const INSIDE: &[&str] = &["holes-outside", "outside-not-measured", "holes-over-edge", "holes-row-at-edge", "holes-at-edge", "holes-inner-loop", "half-holes", "half-holes-count"];
/// Each of these is said again by the check of a size, which looks at the number itself.
const SIZES: &[&str] = &["track-narrow", "area-narrow", "area-not-measured", "gap-narrow", "gap-look", "gap-not-measured", "not-exact", "drill-small", "drill-large", "hole-wall", "holes-overlap", "wall-not-measured"];
/// What was in the file may not be what was measured.
const UNSURE: &[&str] = &["not-read", "no-end"];

/// Whether a file that was not read may have copper: it is named as copper, or its name says neither a layer nor holes.
fn may_be_copper(name: &str) -> bool {
    let holes = Path::new(name).extension().is_some_and(|e| ["drl", "xln", "exc", "drd"].iter().any(|h| e.eq_ignore_ascii_case(h)));
    Role::from_name(name).map_or(!holes, |role| matches!(role, Role::Copper(_)))
}

fn sentence(f: &Finding) -> String {
    let at = f.at_mm.map_or(String::new(), place);
    if f.file.is_empty() {
        return format!("{}{at}", f.text);
    }
    // Most findings begin with a verb, and the file is what they speak of.
    let verb = ["has ", "is ", "draws ", "drills ", "does ", "could "].iter().any(|v| f.text.starts_with(v));
    format!("{}{} {}{at}", f.file, if verb { "" } else { ":" }, f.text)
}

fn place(p: P) -> String {
    format!(", at x {:.3} y {:.3} mm", p.x, p.y)
}

fn mm(v: f64) -> String {
    let t = format!("{v:.4}");
    format!("{} mm", t.trim_end_matches('0').trim_end_matches('.'))
}

fn few(all: &[String]) -> String {
    let more = if all.len() > 5 { format!("; and {} more", all.len() - 5) } else { String::new() };
    format!("{}{more}.", all.iter().take(5).cloned().collect::<Vec<_>>().join("; "))
}

/// A check whose answer is a sentence. `open` is why it cannot be sure, beside what the findings say.
fn said(r: &Found, of: &str, what: &str, mine: &dyn Fn(&Finding) -> bool, found: String, mut open: Vec<String>) -> Verdict {
    // A file that cannot be read may be a good one: that is no fault of the board.
    let level = |f: &Finding| if f.code == "cannot-read" { Level::Warn } else { f.level };
    let all = |l: Level| r.findings.iter().filter(|f| level(f) == l && mine(f)).map(sentence).collect::<Vec<String>>();
    let stop = all(Level::Stop);
    open.extend(all(Level::Warn));
    let (found, answer) = if !stop.is_empty() {
        (few(&stop).trim_end_matches('.').to_string(), Answer::Crossed)
    } else if !open.is_empty() {
        (found, Answer::NotChecked(few(&open)))
    } else {
        (found, Answer::Held)
    };
    crate::cmd::verdict(of, what, found, answer)
}

/// A size in mm: how it was measured, the least and the most that it can be, and where.
struct Size {
    value: f64,
    low: f64,
    high: f64,
    more: String,
}

/// What is asked of a size. `without` is what is said when there is nothing to measure; then nothing can be too small.
struct Ask<'a> {
    of: &'a str,
    what: &'a str,
    limit: Option<f64>,
    option: &'a str,
    most: bool,
    without: String,
}

/// A size against its limit.
fn held(a: Ask, v: Option<Size>, open: Vec<String>) -> Verdict {
    let found = v.as_ref().map_or(a.without, |s| format!("{}{}", mm(s.value), s.more));
    let answer = match (a.limit, &v) {
        (None, _) => Answer::NotChecked(format!("No limit is given. Take it from the page of your board house and add {} MM.", a.option)),
        _ if !open.is_empty() => Answer::NotChecked(few(&open)),
        (Some(_), None) => Answer::Held,
        (Some(l), Some(s)) => {
            // A size on the limit is allowed: SAME_MM is ten nanometres.
            let (kept, lost) = if a.most { (s.high <= l + SAME_MM, s.low > l + SAME_MM) } else { (s.low >= l - SAME_MM, s.high < l - SAME_MM) };
            if kept {
                Answer::Held
            } else if lost {
                Answer::Crossed
            } else {
                Answer::NotChecked("An arc is measured to 0.001 mm, and this is closer to the limit than that.".into())
            }
        }
    };
    let (least, most) = if a.most { (None, a.limit) } else { (a.limit, None) };
    Verdict { place: vec![a.of.into()], what: a.what.into(), value: v.map(|s| s.value), found, least, most, unit: "mm".into(), answer }
}

/// Every check, in the order in which a person goes through a folder.
pub fn verdicts(board: &Board, rules: &Rules, r: &Found) -> Vec<Verdict> {
    let of = |codes: &'static [&'static str]| move |f: &Finding| codes.contains(&f.code);
    let unsure = |file: &str| r.findings.iter().filter(|f| f.file == file && UNSURE.contains(&f.code)).map(sentence).collect::<Vec<String>>();
    let mut out = vec![];
    let rest = |f: &Finding| ![LAYERS, OUTLINE, COPPER, INSIDE, SIZES].iter().any(|c| c.contains(&f.code));
    out.push(said(r, "Folder", "every file is read whole", &rest, format!("{} Gerber files and {} drill files", board.layers.len(), board.drills.len()), vec![]));

    let holes = &r.holes;
    let drilled = holes.holes + holes.slots > 0;
    let mut open = vec![];
    if r.layers_told.is_none() {
        open.push("nobody says how many copper layers the board has. Add --layers N".to_string());
    }
    if rules.no_holes && drilled {
        open.push("there are holes, and you said that the board has none".into());
    }
    // The file for plated holes may be here and have none in it.
    if drilled && r.copper.len() > 1 && holes.tools.iter().all(|t| t.plated == Some(false)) && !board.drills.iter().any(|d| d.1.plated == Some(true)) {
        open.push("only holes that are not plated are here, and the board has more than one copper layer".into());
    }
    out.push(said(r, "Folder", "every layer is there", &of(LAYERS), format!("{} copper layers", r.copper.len()), open));

    // The outline, and what has to lie inside it.
    let edge: Vec<String> = board.layers.iter().filter(|l| l.1 == Role::Outline).flat_map(|l| unsure(&l.0)).collect();
    let size = r.outline.as_ref().map_or("no outline".to_string(), |o| format!("{} x {}, {} closed", mm(o.width_mm), mm(o.height_mm), if o.loops == 1 { "1 line".to_string() } else { format!("{} lines", o.loops) }));
    let mut open = edge.clone();
    if r.outline.is_none() {
        open.push("there is no outline".into());
    }
    out.push(said(r, "Outline", "is closed", &of(OUTLINE), size, open));
    let bounded = r.outline.as_ref().is_some_and(|o| o.closed);
    let mut no_edge = edge;
    if !bounded {
        no_edge.push("there is no closed outline".into());
    }
    let mut open = no_edge.clone();
    if r.copper.is_empty() {
        open.push("there is no copper layer".into());
    }
    for (file, role, layer) in &board.layers {
        if matches!(role, Role::Copper(_)) {
            open.extend(unsure(file));
            if layer.negative {
                open.push(format!("{file} is drawn as its gaps"));
            }
        }
    }
    // Copper that was not read was not measured either.
    open.extend(r.findings.iter().filter(|f| f.code == "unknown-layer" || matches!(f.code, "cannot-read" | "not-a-board-file" | "not-entered") && may_be_copper(&f.file)).map(sentence));
    out.push(said(r, "Copper", "lies inside the box around the outline", &of(COPPER), String::new(), open));

    for (file, _, c) in &r.copper {
        // "empty" and "no-end" are not in the reasons of the layer itself.
        let mut open: Vec<String> = c.gap.why.clone();
        open.extend(r.findings.iter().filter(|f| f.file == *file && matches!(f.code, "no-end" | "empty")).map(sentence));
        let mut track = open.clone();
        // Some programs write their tracks as filled areas, and a pour can have a neck. That does not save a drawn track that is too thin.
        let narrow: Vec<String> = r.findings.iter().filter(|f| f.file == *file && matches!(f.code, "area-narrow" | "area-not-measured")).map(sentence).collect();
        let areas = match (c.regions, rules.track_mm) {
            (0, _) => String::new(),
            (n, None) => format!(", {n} filled areas not measured"),
            (n, _) if narrow.is_empty() => format!(", {n} filled areas nowhere narrower than the limit"),
            (n, _) => format!(", and {n} filled areas"),
        };
        if !rules.track_mm.zip(c.smallest_track_mm).is_some_and(|(limit, t)| t < limit - SAME_MM) {
            track.extend(narrow);
        }
        let v = c.smallest_track_mm.map(|t| Size { value: t, low: t, high: t, more: c.smallest_track_at_mm.map_or(String::new(), place) + &areas });
        out.push(held(Ask { of: file, what: "narrowest drawn track", limit: rules.track_mm, option: "--track", most: false, without: format!("no line is drawn{areas}") }, v, track));
        if !c.gap.complete {
            open.push("the layer is too large to measure its gaps".into());
        }
        if rules.gap_mm.is_some_and(|l| l >= c.gap.looked_mm) {
            open.push(format!("gaps were looked for up to {} only", mm(c.gap.looked_mm)));
        }
        let v = c.gap.smallest_mm.map(|g| Size { value: g, low: c.gap.least_mm.unwrap_or(g).min(g), high: g + c.gap.doubt_mm, more: c.gap.at_mm.map_or(String::new(), place) });
        out.push(held(Ask { of: file, what: "narrowest gap", limit: rules.gap_mm, option: "--gap", most: false, without: format!("none under {}", mm(c.gap.looked_mm)) }, v, open));
    }

    // The holes. A board that is said to have none, and has none, needs no check of them.
    if rules.no_holes && !drilled {
        return out;
    }
    let mut open: Vec<String> = board.drills.iter().flat_map(|d| unsure(&d.0)).collect();
    open.extend(r.findings.iter().filter(|f| f.code == "drill-as-gerber" || matches!(f.code, "cannot-read" | "not-a-board-file" | "not-entered") && Role::from_name(&f.file).is_none()).map(sentence));
    if !r.of("drill-zero").is_empty() || !r.of("tool-undefined").is_empty() {
        open.push("a tool has no diameter".into());
    }
    if !drilled {
        open.push("no hole was read. If the board has none, add --without holes".into());
    }
    let size = |v: Option<f64>, more: String| v.map(|v| Size { value: v, low: v, high: v, more });
    let ask = |what: &'static str, limit: Option<f64>, option: &'static str, most: bool, without: &str| Ask { of: "Holes", what, limit, option, most, without: without.into() };
    out.push(held(ask("smallest drill", rules.drill_mm, "--drill", false, "no hole"), size(holes.smallest_mm, String::new()), open.clone()));
    if rules.drill_max_mm.is_some() {
        out.push(held(ask("largest drill", rules.drill_max_mm, "--drill-max", true, "no hole"), size(holes.largest_mm, String::new()), open.clone()));
    }
    // From here on it matters where a hole is.
    open.extend(r.of("format-assumed").into_iter().map(sentence));
    let mut wall = open.clone();
    if !holes.wall_search_complete {
        wall.push("too many holes lie close together to measure them".into());
    }
    out.push(held(ask("least wall between two holes", rules.hole_wall_mm, "--wall", false, "fewer than two holes"), size(holes.least_wall_mm, holes.least_wall_at_mm.map_or(String::new(), place)), wall));
    open.extend(no_edge);
    out.push(said(r, "Holes", "lie inside the outline", &of(INSIDE), format!("{} holes and {} slots{}", holes.holes, holes.slots, if holes.half > 0 { format!(", {} of them half holes on the edge", holes.half) } else { String::new() }), open));
    out
}

/// The limits: from the options, and from the table of the board house where no option has them. The second list says where each is from.
fn rules(own: &std::collections::BTreeMap<String, String>, house: Option<&String>) -> Result<(Rules, Vec<(String, String)>, Option<quarter_report::Source>), String> {
    let number = |name: &str| crate::rows_b::positive(own, name);
    let mut from = vec![];
    let mut sizes = [("--track", "track width", number("--track")?), ("--gap", "clearance", number("--gap")?), ("--drill", "drill", number("--drill")?), ("--wall", "hole to hole", number("--wall")?)];
    sizes.iter().filter_map(|s| Some((s, s.2?))).for_each(|(s, v)| from.push((s.1.to_string(), format!("{}, typed", mm(v)))));
    let mut source = None;
    if let Some(house) = house {
        let table = crate::table::read(house, &["rule", "value", "from"], &["rule", "value", "from"])?;
        let mut seen: Vec<String> = vec![];
        for row in &table.rows {
            let rule = table.get(row, "rule").to_lowercase();
            if seen.contains(&rule) {
                return Err(format!("{house}: {rule} has two rows"));
            }
            seen.push(rule.clone());
            let Some(s) = sizes.iter_mut().find(|s| s.1 == rule) else {
                from.push((rule, "not part of this check".into()));
                continue;
            };
            if s.2.is_some() {
                return Err(format!("{rule} is in {house} and in {}. Give it once", s.0));
            }
            let v = crate::rows_b::needed(house, &rule, "Value", table.get(row, "value"))?;
            let why = table.get(row, "from");
            if v <= 0. {
                return Err(format!("{house}: {rule} has to be above 0"));
            }
            if why.is_empty() {
                return Err(format!("{house}: {rule} does not say where its number is from"));
            }
            s.2 = Some(v);
            from.push((rule, format!("{}, {why}", mm(v))));
        }
        source = Some(crate::cmd::source(house, &table.bytes));
    }
    let [track, gap, drill, wall] = sizes.map(|s| s.2);
    if gap.is_some_and(|g| g > 5.) {
        return Err("a gap over 5 mm is not measured".into());
    }
    let copper_layers = own.get("--layers").map(|v| v.parse::<u16>().ok().filter(|n| (1..=64).contains(n)).ok_or_else(|| format!("--layers is a whole number from 1 to 64, not \"{v}\""))).transpose()?;
    let half_holes = own.get("--half-holes").map(|v| v.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("--half-holes is a whole number above 0, not \"{v}\""))).transpose()?;
    let without: Vec<&str> = own.get("--without").map_or(vec![], |w| w.split(',').map(str::trim).collect());
    if let Some(w) = without.iter().find(|w| !matches!(**w, "mask" | "holes")) {
        return Err(format!("--without knows mask and holes, not \"{w}\""));
    }
    if half_holes.is_some() && without.contains(&"holes") {
        return Err("--half-holes and --without holes contradict each other".into());
    }
    let drill_max_mm = number("--drill-max")?;
    from.extend(drill_max_mm.map(|v| ("largest drill".to_string(), format!("{}, typed", mm(v)))));
    from.extend(copper_layers.map(|n| ("copper layers".to_string(), format!("{n}, typed"))));
    from.extend(half_holes.map(|n| ("plated half holes".to_string(), format!("{n}, typed"))));
    // A gap is looked for well past its limit, or one just over it would not be seen.
    let look_mm = gap.map_or(0.5, |g| (g * 1.5).max(0.5));
    Ok((Rules { track_mm: track, gap_mm: gap, drill_mm: drill, drill_max_mm, hole_wall_mm: wall, copper_layers, no_mask: without.contains(&"mask"), no_holes: without.contains(&"holes"), half_holes, look_mm }, from, source))
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (given, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--track", "--gap", "--drill", "--wall", "--drill-max", "--layers", "--half-holes", "--without"])?;
    let (dir, house) = match given.as_slice() {
        [dir] => (dir, None),
        [dir, house] => (dir, Some(house)),
        _ => return Err(USAGE.into()),
    };
    if Path::new(dir).is_file() {
        return Err(format!("{dir} is a file. Unpack it into a folder of its own, and name the folder"));
    }
    let (rules, from, table) = rules(&own, house)?;
    let mut sources = vec![];
    let board = folder::read_folder_with(Path::new(dir), &Limits::default(), &mut |name, bytes| sources.push(crate::cmd::source(name, bytes))).map_err(|e| format!("{dir} was not read: {e}"))?;
    if board.layers.is_empty() && board.drills.is_empty() && board.unread.is_empty() {
        return Err(format!("{dir} has no Gerber or drill file"));
    }
    let found = check(&board, &rules);
    let all = verdicts(&board, &rules, &found);
    let mut r = crate::rows_b::report("Files for the board house", &opts, format!("{dir}: {} Gerber files, {} drill files, {} holes and {} slots.", board.layers.len(), board.drills.len(), found.holes.holes, found.holes.slots), "Of", all);
    sources.extend(table);
    r.sources = sources;
    r.settings = from;
    r.aside = board.skipped.iter().cloned().chain(board.not_entered.iter().map(|n| format!("{n} (a link or a folder)"))).collect();
    let text = |s: &str| Cell::Text(s.into());
    let count = |n: usize| Cell::Shown(n as f64, n.to_string());
    let files = board.layers.iter().map(|(n, role, l)| vec![text(n), text(&role.words()), count(l.objects.len())]).chain(board.drills.iter().map(|(n, d)| vec![text(n), text("holes"), count(d.hits.len())]));
    r.parts.push(Part::Table(Table { title: "Files as they were read".into(), head: ["File", "Layer", "Objects"].map(String::from).to_vec(), rows: files.collect() }));
    let plated = |p: Option<bool>| p.map_or("not told", |p| if p { "yes" } else { "no" });
    let tools: Vec<Vec<Cell>> = found.holes.tools.iter().map(|t| vec![text(&t.file), text(&format!("T{}", t.number)), Cell::Shown(t.diameter_mm, mm(t.diameter_mm)), count(t.holes), count(t.slots), text(plated(t.plated))]).collect();
    if !tools.is_empty() {
        r.parts.push(Part::Table(Table { title: "Drills".into(), head: ["File", "Tool", "Diameter (mm)", "Holes", "Slots", "Plated"].map(String::from).to_vec(), rows: tools }));
    }
    r.how = vec![
        "Track: the thinnest line that is drawn on a layer. A filled area is held against the same limit: where two of its edges come closer than that, and not in a corner of 40 degrees or more, the check is Not checked. Gap: the least distance between copper that does not touch on that layer, edge to edge. Two pieces that are joined through a via count as apart.".into(),
        "Wall: the least board between two holes or slots, edge to edge. A size within 0.00001 mm of its limit is on the limit, and is allowed. Arcs are measured to 0.001 mm.".into(),
    ];
    r.last_word = "Not in it: shorts and opens (no net is known), places where two shapes meet by little, gaps inside one piece of copper, annular rings, solder mask openings, print over pads, copper to the true edge, and a second drill file that is missing. Look at the files in a Gerber viewer before you order. The board house has the last word on its own limits.".into();
    let notes: Vec<String> = found.findings.iter().filter(|f| f.level == Level::Note).map(sentence).collect();
    if !notes.is_empty() {
        r.parts.push(Part::Head("Good to know".into()));
        r.parts.push(Part::List(notes.clone()));
    }
    let lines: String = r.sorted().into_iter().map(|v| {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(": {}", v.found) };
        let limit = if v.range().is_empty() { String::new() } else { format!(", limit {}", v.range()) };
        format!("{tag} {} {}{found}{limit}. {}", v.place.concat(), v.what, v.answer.why()).trim_end().to_string() + "\n"
    }).collect();
    let more: String = notes.iter().map(|n| format!("note          {n}.\n")).chain(r.aside.iter().map(|a| format!("not used      {a}\n"))).collect();
    let words = format!("{}\n{}\n{lines}{more}", r.headline(), r.summary);
    let rows: Vec<_> = r.verdicts.iter().map(|v| serde_json::json!({"of": v.place.concat(), "what": v.what, "value_mm": v.value, "found": v.found, "least_mm": v.least, "most_mm": v.most, "verdict": v.answer.word(), "why": v.answer.why()})).collect();
    let layers: Vec<_> = board.layers.iter().map(|(n, role, _)| serde_json::json!({"file": n, "layer": role.words()})).collect();
    let json = serde_json::json!({"headline": r.headline(), "summary": r.summary, "exit_code": r.exit_code(), "rows": rows, "layers": layers, "notes": notes, "not_used": r.aside});
    opts.end(&r, &words, &json)
}
