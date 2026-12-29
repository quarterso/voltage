//! What changed between two versions of a file of Voltage's: what Kernel and Hub show, asked through `--explain`.
#![allow(unused_imports)]

use std::path::Path;

use quarter_explain::{Line, Parts, Sort, count, headline, line, num, plain, with_unit};
use quarter_link::Kind;

/// A file's text, without the mark at its start. A file that is no UTF-8 is not compared.
fn text(b: &[u8]) -> Result<String, Parts> {
    String::from_utf8(b.to_vec()).map(|s| s.trim_start_matches('\u{feff}').to_string()).map_err(|_| Parts::no("it is not plain UTF-8 text"))
}

macro_rules! both {
    ($a:expr, $b:expr) => {
        match (text($a), text($b)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(p), _) | (_, Err(p)) => return Some(p),
        }
    };
}

/// Voltage's engine for [`quarter_explain::serve`].
pub fn parts(kind: Kind, _path: &Path, before: &[u8], after: &[u8]) -> Option<Parts> {
    Some(match kind {
        Kind::CircuitParts => { let (a, b) = both!(before, after); circuit_parts(&a, &b) }
        Kind::Capture => { let (a, b) = both!(before, after); capture(&a, &b) }
        Kind::Schematic | Kind::Board => { let (a, b) = both!(before, after); drawing(&a, &b) }
        _ => return None,
    })
}

// ---------- Voltage

fn circuit_parts(a: &str, b: &str) -> Parts {
    use crate::bom;
    let read = |t: &str| bom::read(&crate::csv::read_text(t));
    let diff = match (read(a), read(b)) {
        (Ok(a), Ok(b)) => bom::compare(&a, &b, None),
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    match diff {
        Ok(d) => told_parts(&d),
        Err(e) => Parts::no(e.message),
    }
}

fn told_parts(d: &crate::bom::BomDiff) -> Parts {
    use crate::bom::{self, ChangeKind};
    let describe = |p: &bom::Part| [&p.value, &p.footprint, &p.part_number].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ");
    let mut lines: Vec<Line> = d
        .changes
        .iter()
        .map(|c| {
            let field = match c.kind {
                ChangeKind::ValueChanged => "value",
                ChangeKind::FootprintSwap => "footprint",
                ChangeKind::PartSwap => "part",
                ChangeKind::QuantityChanged => "quantity",
                ChangeKind::DesignatorsMoved => "places",
                ChangeKind::ManufacturerChanged => "maker",
                ChangeKind::LcscChanged => "LCSC number",
                ChangeKind::OtherNumberChanged => "other part number",
                ChangeKind::RatedVoltageChanged => "rated voltage",
            };
            line(Sort::Changed, &c.key, field, &c.a, &c.b)
        })
        .collect();
    lines.extend(d.added.iter().map(|p| line(Sort::Added, &p.key, "", "", describe(p))));
    lines.extend(d.removed.iter().map(|p| line(Sort::Removed, &p.key, "", describe(p), "")));
    lines.extend(d.quantity_changes.iter().map(|q| line(Sort::Look, &q.part, "how many to buy", num(q.a), num(q.b))));
    let mut not_checked = d.notes.clone();
    not_checked.extend(d.not_checked.iter().cloned());
    if d.spelling_only > 0 {
        not_checked.insert(0, format!("{} written another way with the same value, so not counted as a change.", count(d.spelling_only, "value is", "values are")));
    }
    Parts {
        headline: headline(&[(d.changes.len(), "change to a part", "changes to parts"), (d.added.len(), "part added", "parts added"), (d.removed.len(), "part removed", "parts removed")], "The same parts. Only the layout of the file changed"),
        lines,
        not_checked,
        refused: None,
    }
}

/// A KiCad drawing: its parts as a parts list, and the names of its nets.
fn drawing(a: &str, b: &str) -> Parts {
    use crate::bom;
    let (a, b) = match (crate::kicad::read(a), crate::kicad::read(b)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return Parts::no(e),
    };
    // A drawing without any part is a sheet of labels, or a new one.
    // Parts that are not annotated share a name ("R?"): the second is told as "R?(2)".
    let parts = |rows: &[Vec<String>]| {
        let mut rows = rows.to_vec();
        let mut nth = std::collections::BTreeMap::<String, usize>::new();
        for r in rows.iter_mut().skip(1).filter(|r| r[0].ends_with('?')) {
            let n = nth.entry(r[0].clone()).or_default();
            *n += 1;
            if *n > 1 {
                r[0] = format!("{}({n})", r[0]);
            }
        }
        bom::read(&rows)
    };
    let d = match (parts(&a.rows), parts(&b.rows)) {
        (Ok(a), Ok(b)) => bom::compare(&a, &b, Some(bom::BomKey::Designator)),
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    let mut p = match d {
        Ok(d) => told_parts(&d),
        Err(e) => return Parts::no(e.message),
    };
    let (gone, new): (Vec<_>, Vec<_>) = (a.nets.difference(&b.nets).collect(), b.nets.difference(&a.nets).collect());
    if !gone.is_empty() || !new.is_empty() {
        let nets = headline(&[(new.len(), "net named", "nets named"), (gone.len(), "net name gone", "net names gone")], "");
        p.headline = if p.lines.is_empty() { nets } else { format!("{}, {nets}", p.headline) };
    } else if p.lines.is_empty() {
        p.headline = "The same parts and net names. Something else in the drawing changed".into();
    }
    p.lines.extend(new.iter().map(|n| line(Sort::Added, n.as_str(), "net", "", "")));
    p.lines.extend(gone.iter().map(|n| line(Sort::Removed, n.as_str(), "net", "", "")));
    p.not_checked.push(if b.board { "Where parts and tracks are, zones and design rules were not checked.".into() } else { "Which pins the wires join was not checked.".into() });
    if !b.sheets.is_empty() {
        p.not_checked.push(format!("It shows other sheets, which are files of their own: {}.", b.sheets.join(", ")));
    }
    p
}

fn capture(a: &str, b: &str) -> Parts {
    use crate::scope::{self, Tolerance};
    let read = |t: &str| scope::read(&crate::csv::read_text(t), None);
    let d = match (read(a), read(b)) {
        (Ok(a), Ok(b)) => scope::compare(&a, &b, &Tolerance::default()),
        (Err(e), _) | (_, Err(e)) => Err(e),
    };
    let d = match d {
        Ok(d) => d,
        Err(e) => return Parts::no(e.message),
    };
    let mut lines = vec![];
    for c in d.exceeding() {
        let unit = c.unit.as_ref();
        lines.push(line(Sort::Changed, &c.name, "peak", with_unit(c.a.max, unit), with_unit(c.b.max, unit)));
        lines.push(line(Sort::Changed, &c.name, "RMS", with_unit(c.a.rms, unit), with_unit(c.b.rms, unit)));
        lines.push(line(Sort::Look, &c.name, "furthest apart", with_unit(c.max_abs_diff, unit), format!("at {} {}", d.time_name, num(c.at_time))));
    }
    lines.extend(d.added.iter().map(|n| line(Sort::Added, n, "channel", "", "")));
    lines.extend(d.removed.iter().map(|n| line(Sort::Removed, n, "channel", "", "")));
    Parts {
        headline: headline(&[(d.exceeding().count(), "channel differs", "channels differ"), (d.added.len(), "channel added", "channels added"), (d.removed.len(), "channel removed", "channels removed")], "The same waveforms"),
        lines,
        not_checked: d.not_checked.clone(),
        refused: None,
    }
}
