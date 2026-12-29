//! BOM compare. Reads a BOM CSV (KiCad, Altium, JLCPCB-style or hand made), finds
//! its columns by common header names, and compares two BOMs by reference
//! designator or by part number: parts added and removed, value changes,
//! footprint swaps, part number swaps, quantity changes, and changes of the
//! manufacturer, the LCSC number, other part numbers and the rated voltage. A column that
//! only one of the two files fills is said once, and is no difference on each line.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{json, Value};

use quarter_engine::{Report, ReportError};

use crate::value::same_value;

/// What a BOM line is matched by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BomKey {
    Designator,
    PartNumber,
}

impl BomKey {
    /// Read a key name from a request: "designator", "ref", "part_number", "mpn", ...
    pub fn from_name(name: &str) -> Option<BomKey> {
        match norm(name).as_str() {
            "designator" | "designators" | "ref" | "refs" | "reference" | "refdes" => Some(BomKey::Designator),
            "partnumber" | "pn" | "mpn" | "part" => Some(BomKey::PartNumber),
            _ => None,
        }
    }
}

const DESIGNATOR: &[&str] = &["reference", "references", "ref", "refs", "designator", "designators", "refdes", "referencedesignator", "referencedesignators"];
const PART_NUMBER: &[&str] = &["mpn", "manufacturerpartnumber", "mfrpartnumber", "mfrpn", "mfgpartnumber", "partnumber", "pn", "manufacturerpn", "partno"];
const VALUE: &[&str] = &["value", "val", "comment"];
const FOOTPRINT: &[&str] = &["footprint", "package", "pcbfootprint", "footprintname", "case", "casepackage"];
const QUANTITY: &[&str] = &["qty", "quantity", "qnty", "count"];
const MANUFACTURER: &[&str] = &["manufacturer", "mfg", "mfr", "manufacturername", "mfrname"];
const LCSC: &[&str] = &["lcsc", "lcscpart", "lcscpartnumber"];
const OTHER_NUMBERS: &[&str] = &["otherpartnumbers"];
const RATED_VOLTAGE: &[&str] = &["ratedvoltage", "voltagerating", "voltagerated", "ratedvoltagev", "voltageratingv", "vrated", "vrating", "voltage", "voltagev"];

/// Whether a field of a schematic holds the rated voltage of its part, by the names of the column.
pub(crate) fn rates(name: &str) -> bool {
    RATED_VOLTAGE.contains(&norm(name).as_str())
}

/// The columns that say more about which part it is, in the order of [`Line::more`].
const MORE: [(&str, ChangeKind); 4] = [("Manufacturer", ChangeKind::ManufacturerChanged), ("LCSC", ChangeKind::LcscChanged), ("Other part numbers", ChangeKind::OtherNumberChanged), ("Rated voltage", ChangeKind::RatedVoltageChanged)];

/// A CSV file that a spreadsheet may open has a `'` before a cell that it would run as a formula. The mark is not part of
/// the cell.
fn unmark(s: &str) -> &str {
    s.strip_prefix('\'').filter(|r| r.starts_with(['=', '+', '-', '@', '\t', '\r'])).unwrap_or(s)
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

fn find(header: &[String], names: &[&str]) -> Option<usize> {
    // The earliest alias in the list wins, so "MPN" beats a generic "Part Number".
    names.iter().find_map(|n| header.iter().position(|h| norm(h) == *n))
}

/// Where each known column is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Columns {
    pub designator: Option<usize>,
    pub part_number: Option<usize>,
    pub value: Option<usize>,
    pub footprint: Option<usize>,
    pub quantity: Option<usize>,
    pub manufacturer: Option<usize>,
    pub lcsc: Option<usize>,
    pub other_numbers: Option<usize>,
    pub rated_voltage: Option<usize>,
}

/// One BOM line after reading.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// 1-based row in the file.
    pub row: usize,
    pub designators: Vec<String>,
    pub part_number: String,
    pub value: String,
    pub footprint: String,
    pub quantity: f64,
    pub manufacturer: String,
    pub lcsc: String,
    pub other_numbers: String,
    pub rated_voltage: String,
    /// The cells of a row that a comma inside a number moved. It is not known which column they belong to. Empty for a whole row.
    #[serde(skip)]
    pub torn: Vec<String>,
    /// The words behind the last column that the heading names.
    #[serde(skip)]
    pub further: String,
}

impl Line {
    fn more(&self) -> [&str; 4] {
        [&self.manufacturer, &self.lcsc, &self.other_numbers, &self.rated_voltage]
    }
}

/// A whole BOM.
#[derive(Debug, Clone)]
pub struct Bom {
    pub header: Vec<String>,
    pub columns: Columns,
    pub lines: Vec<Line>,
    /// Lines whose quantity cell disagrees with their designator count.
    pub notes: Vec<String>,
    /// What was not read, or was read by a guess: a quantity that is no number, a line without a quantity or a designator, and
    /// the columns that are not known here. Each is a thing nobody compared.
    pub unread: Vec<String>,
}

/// Why a BOM could not be compared. `kind` uses the engine's error kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BomError {
    pub kind: &'static str,
    pub message: String,
}

impl BomError {
    fn new(kind: &'static str, message: impl Into<String>) -> BomError {
        BomError { kind, message: message.into() }
    }
}

/// True when some row in the first 15 has a designator or part number header.
pub fn looks_like_bom(rows: &[Vec<String>]) -> bool {
    header_row(rows).is_some()
}

fn header_row(rows: &[Vec<String>]) -> Option<usize> {
    rows.iter().take(15).position(|r| find(r, DESIGNATOR).is_some() || find(r, PART_NUMBER).is_some())
}

/// Split a designator cell: "C1, C2 C5;C7" and ranges "R1-R4" or "R1-4".
pub fn expand_designators(cell: &str) -> Vec<String> {
    let mut out = Vec::new();
    // A word processor writes the dash of a range longer.
    let cell = cell.replace(['\u{2013}', '\u{2014}', '\u{2212}'], "-");
    let toks: Vec<&str> = cell.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    let mut i = 0;
    while i < toks.len() {
        // "R1 - R4" with spaces is a range too. Taken for three words, it lost R2 and R3.
        let apart = if toks.get(i + 1) == Some(&"-") { toks.get(i + 2).and_then(|to| expand_range(&format!("{}-{to}", toks[i]))) } else { None };
        if let Some(mut r) = apart {
            out.append(&mut r);
            i += 3;
            continue;
        }
        match expand_range(toks[i]) {
            Some(mut r) => out.append(&mut r),
            None => out.push(toks[i].to_string()),
        }
        i += 1;
    }
    out
}

fn split_ref(s: &str) -> Option<(&str, u64)> {
    let pos = s.find(|c: char| c.is_ascii_digit())?;
    let (p, n) = s.split_at(pos);
    if !n.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((p, n.parse().ok()?))
}

fn expand_range(tok: &str) -> Option<Vec<String>> {
    let (lo, hi) = tok.split_once('-')?;
    let (p1, a) = split_ref(lo)?;
    if p1.is_empty() {
        return None;
    }
    let (p2, b) = if hi.chars().all(|c| c.is_ascii_digit()) { (p1, hi.parse().ok()?) } else { split_ref(hi)? };
    if p1 != p2 || b < a || b - a > 10_000 {
        return None;
    }
    Some((a..=b).map(|n| format!("{p1}{n}")).collect())
}

/// A BOM file for a command that looks up each line by its part number: the BOM, its bytes, and what makes the list of parts
/// doubtful. A cut file is refused.
pub fn load(path: &str) -> Result<(Bom, Vec<u8>, Vec<String>), String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    let text = String::from_utf8(bytes.clone()).map_err(|_| format!("{path} is not UTF-8 text"))?;
    if !text.ends_with('\n') {
        return Err(format!("{path} has no line end at its end, as in a file that was cut off"));
    }
    let bom = read(&crate::csv::read_text(&text)).map_err(|e| format!("{path}: {}", e.message))?;
    if bom.lines.is_empty() {
        return Err(format!("{path} has no lines"));
    }
    let doubts = bom.notes.iter().cloned().chain(bom.unread.iter().filter(|u| u.starts_with("row ")).cloned()).collect();
    Ok((bom, bytes, doubts))
}

impl Line {
    /// What a person calls the line: its designators, or its row.
    pub fn called(&self) -> String {
        if self.designators.is_empty() { format!("row {}", self.row) } else { self.designators.join(" ") }
    }
}

/// Read a BOM from parsed CSV rows.
pub fn read(rows: &[Vec<String>]) -> Result<Bom, BomError> {
    let h = header_row(rows).ok_or_else(|| BomError::new("no_key", "no designator or part number column in the first 15 rows"))?;
    let header: Vec<String> = rows[h].iter().map(|c| c.trim().to_string()).collect();
    let columns = Columns {
        designator: find(&header, DESIGNATOR),
        part_number: find(&header, PART_NUMBER),
        value: find(&header, VALUE),
        footprint: find(&header, FOOTPRINT),
        quantity: find(&header, QUANTITY),
        manufacturer: find(&header, MANUFACTURER),
        lcsc: find(&header, LCSC),
        other_numbers: find(&header, OTHER_NUMBERS),
        rated_voltage: find(&header, RATED_VOLTAGE),
    };
    // Of two columns of part numbers with one name, the second would not be compared.
    if let Some(i) = columns.part_number {
        if header.iter().filter(|h| norm(h) == norm(&header[i])).count() > 1 {
            return Err(BomError::new("duplicate_key", format!("the column \"{}\" stands twice", header[i])));
        }
    }
    let cell = |r: &Vec<String>, c: Option<usize>| c.and_then(|i| r.get(i)).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let mut unread = Vec::new();
    let wide = crate::csv::width(&header);
    let kind = crate::csv::Last::of(Some(header.as_slice()), wide, &rows[h + 1..]);
    for (i, r) in rows.iter().enumerate().skip(h + 1) {
        if r.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        // A last column "Comment" holds the value here, and a remark behind it moved nothing.
        let torn = if columns.value.is_some_and(|v| v + 1 == wide) { crate::csv::torn(r, wide) } else { crate::csv::torn_under(&header, r, &kind) };
        if let Some(row) = &torn {
            unread.push(format!("row {} {row}: a comma inside a cell moves what stands behind it, so its cells are not certain", i + 1));
        }
        let designators = columns.designator.map(|_| expand_designators(&cell(r, columns.designator))).unwrap_or_default();
        let qty_cell = cell(r, columns.quantity);
        let quantity = match qty_cell.parse::<f64>() {
            Ok(q) => q,
            Err(_) if !designators.is_empty() => {
                if !qty_cell.is_empty() {
                    unread.push(format!("row {}: the quantity \"{qty_cell}\" is not a number, so the {} designators were counted", i + 1, designators.len()));
                }
                designators.len() as f64
            }
            Err(_) => {
                // Neither a quantity nor a designator to count: one is a guess.
                unread.push(if qty_cell.is_empty() { format!("row {}: no quantity and no designator, so it was counted as 1", i + 1) } else { format!("row {}: the quantity \"{qty_cell}\" is not a number, so it was counted as 1", i + 1) });
                1.0
            }
        };
        if !qty_cell.is_empty() && !designators.is_empty() && quantity != designators.len() as f64 {
            notes.push(format!("row {}: quantity {} but {} designators", i + 1, qty_cell, designators.len()));
        }
        lines.push(Line {
            row: i + 1,
            designators,
            part_number: cell(r, columns.part_number),
            value: cell(r, columns.value),
            footprint: cell(r, columns.footprint),
            quantity,
            manufacturer: cell(r, columns.manufacturer),
            lcsc: cell(r, columns.lcsc),
            other_numbers: cell(r, columns.other_numbers),
            rated_voltage: cell(r, columns.rated_voltage),
            torn: if torn.is_some() { r.iter().map(|c| c.trim().to_string()).collect() } else { vec![] },
            further: r.iter().skip(wide).map(|c| c.trim()).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(", "),
        });
    }
    // A column that holds something and is none of the known ones is not compared. It is named, so that "nothing differs" is not read
    // as "nothing differs anywhere".
    let known = [columns.designator, columns.part_number, columns.value, columns.footprint, columns.quantity, columns.manufacturer, columns.lcsc, columns.other_numbers, columns.rated_voltage];
    let skipped: Vec<&str> = header.iter().enumerate().filter(|(i, name)| !name.is_empty() && !known.contains(&Some(*i)) && rows.iter().skip(h + 1).any(|r| !cell(r, Some(*i)).is_empty())).map(|(_, name)| name.as_str()).collect();
    if !skipped.is_empty() {
        unread.push(format!("the columns {} are not compared", skipped.join(", ")));
    }
    Ok(Bom { header, columns, lines, notes, unread })
}

/// The kinds of change a BOM compare reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    ValueChanged,
    FootprintSwap,
    PartSwap,
    QuantityChanged,
    DesignatorsMoved,
    ManufacturerChanged,
    LcscChanged,
    OtherNumberChanged,
    RatedVoltageChanged,
}

impl ChangeKind {
    pub fn column(self) -> &'static str {
        match self {
            ChangeKind::ValueChanged => "value",
            ChangeKind::FootprintSwap => "footprint",
            ChangeKind::PartSwap => "part_number",
            ChangeKind::QuantityChanged => "quantity",
            ChangeKind::DesignatorsMoved => "designators",
            ChangeKind::ManufacturerChanged => "manufacturer",
            ChangeKind::LcscChanged => "lcsc",
            ChangeKind::OtherNumberChanged => "other_part_numbers",
            ChangeKind::RatedVoltageChanged => "rated_voltage",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    pub key: String,
    pub kind: ChangeKind,
    pub a: String,
    pub b: String,
}

/// One part present on one side only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    pub key: String,
    pub part_number: String,
    pub value: String,
    pub footprint: String,
    pub quantity: f64,
}

/// How many of one part each side uses (grouped by part number, else value and footprint).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QuantityChange {
    pub part: String,
    pub a: f64,
    pub b: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BomDiff {
    pub key: BomKey,
    pub added: Vec<Part>,
    pub removed: Vec<Part>,
    pub changes: Vec<Change>,
    pub quantity_changes: Vec<QuantityChange>,
    pub unchanged: usize,
    /// Value cells that differ in spelling only ("100nF" and "0.1uF").
    pub spelling_only: usize,
    pub notes: Vec<String>,
    /// What was not compared, or was counted by a guess. With these, "nothing differs" is not a result.
    pub not_checked: Vec<String>,
}

impl BomDiff {
    pub fn has_differences(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty() || !self.changes.is_empty() || !self.quantity_changes.is_empty()
    }

    pub fn count(&self, kind: ChangeKind) -> usize {
        self.changes.iter().filter(|c| c.kind == kind).count()
    }

    /// The engine report. Cell values appear only with `show_values`.
    pub fn to_report(&self, a: &str, b: &str, show_values: bool) -> Report {
        let part = |p: &Part| {
            if show_values {
                json!({"key": [p.key], "part_number": p.part_number, "value": p.value, "footprint": p.footprint, "quantity": p.quantity})
            } else {
                json!({"key": [p.key]})
            }
        };
        let mut changed: Vec<Value> = self
            .changes
            .iter()
            .map(|c| {
                let mut v = json!({"key": [c.key], "column": c.kind.column(), "kind": c.kind});
                if show_values {
                    v["a"] = json!(c.a);
                    v["b"] = json!(c.b);
                }
                v
            })
            .collect();
        // In designator mode a count change per part is its own line, keyed by the part.
        if self.key == BomKey::Designator {
            for q in &self.quantity_changes {
                let mut v = json!({"key": [q.part], "column": "quantity", "kind": ChangeKind::QuantityChanged});
                if show_values {
                    v["a"] = json!(q.a);
                    v["b"] = json!(q.b);
                }
                changed.push(v);
            }
        }
        Report {
            a: a.to_string(),
            b: b.to_string(),
            key: vec![match self.key {
                BomKey::Designator => "designator".to_string(),
                BomKey::PartNumber => "part_number".to_string(),
            }],
            added: self.added.iter().map(part).collect(),
            removed: self.removed.iter().map(part).collect(),
            changed_count: Some(changed.len() as u64),
            changed,
            ..Report::default()
        }
    }
}

struct Item {
    part_number: String,
    value: String,
    footprint: String,
    quantity: f64,
    designators: BTreeSet<String>,
    more: [BTreeSet<String>; 4],
    further: BTreeSet<String>,
}

impl Item {
    fn of(l: &Line) -> Item {
        let mut i = Item {
            part_number: unmark(&l.part_number).to_string(),
            value: unmark(&l.value).to_string(),
            footprint: unmark(&l.footprint).to_string(),
            quantity: 0.0,
            designators: BTreeSet::new(),
            more: Default::default(),
            further: BTreeSet::new(),
        };
        i.add_more(l);
        i
    }

    fn add_more(&mut self, l: &Line) {
        for (to, said) in self.more.iter_mut().zip(l.more()) {
            if !said.is_empty() {
                to.insert(unmark(said).to_string());
            }
        }
        if !l.further.is_empty() {
            self.further.insert(l.further.clone());
        }
    }
}

fn part_label(part_number: &str, value: &str, footprint: &str) -> String {
    if part_number.is_empty() {
        format!("{value} {footprint}").trim().to_string()
    } else {
        part_number.to_string()
    }
}

/// What a torn row may speak of: every reference and every name in its cells.
fn doubtful(a: &Bom, b: &Bom, key: BomKey) -> BTreeSet<String> {
    let torn = a.lines.iter().chain(&b.lines).filter(|l| !l.torn.is_empty());
    torn.flat_map(|l| match key {
        BomKey::Designator => l.torn.iter().flat_map(|c| expand_designators(c)).map(|d| unmark(&d).to_string()).collect::<Vec<_>>(),
        BomKey::PartNumber => l.torn.iter().map(|c| unmark(c).to_string()).chain([part_label(unmark(&l.part_number), unmark(&l.value), unmark(&l.footprint))]).collect(),
    }).collect()
}

fn index(bom: &Bom, key: BomKey, side: &str) -> Result<BTreeMap<String, Item>, BomError> {
    let mut map: BTreeMap<String, Item> = BTreeMap::new();
    for l in &bom.lines {
        match key {
            BomKey::Designator => {
                for d in &l.designators {
                    let d = unmark(d);
                    let item = Item { quantity: 1.0, designators: BTreeSet::from([d.to_string()]), ..Item::of(l) };
                    if map.insert(d.to_string(), item).is_some() {
                        return Err(BomError::new("duplicate_key", format!("designator {d} appears more than once in file {side}")));
                    }
                }
            }
            BomKey::PartNumber => {
                let k = part_label(unmark(&l.part_number), unmark(&l.value), unmark(&l.footprint));
                let e = map.entry(k).or_insert_with(|| Item::of(l));
                e.add_more(l);
                e.quantity += l.quantity;
                e.designators.extend(l.designators.iter().map(|d| unmark(d).to_string()));
            }
        }
    }
    Ok(map)
}

/// What of two BOMs was not compared: what was read by a guess or not read, and, by designator, the lines that have none.
fn unchecked(a: &Bom, b: &Bom, key: BomKey) -> Vec<String> {
    let mut out = Vec::new();
    for (bom, side) in [(a, "a"), (b, "b")] {
        out.extend(bom.unread.iter().map(|n| format!("File {side}, {n}")));
        // A quantity column is not compared by itself, so one that disagrees with its references must not read as the same.
        out.extend(bom.notes.iter().map(|n| format!("File {side}, {n}: which of the two is right is not known")));
        if key == BomKey::Designator {
            out.extend(bom.lines.iter().filter(|l| l.designators.is_empty()).map(|l| format!("File {side}, row {}: no designator, so this line was not compared", l.row)));
        }
    }
    out
}

/// Whether two cells name one rated voltage: "50 V" and "50V", "6V3" and "6.3 V".
fn same_rating(a: &str, b: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let plain = |s: &str| {
        let s = s.replace('v', "V");
        match s.split_once('V') {
            Some((whole, part)) if digits(whole) && digits(part) => format!("{whole}.{part}V"),
            _ => s,
        }
    };
    same_value(&plain(a), &plain(b))
}

/// How many parts of a BOM have a part number, by their references. A quantity of 0 or NaN does not take the number away.
fn numbered(bom: &Bom) -> usize {
    bom.lines.iter().filter(|l| !l.part_number.is_empty()).map(|l| l.designators.len().max(1)).sum()
}

/// Pick a key: designators when both files have them, else part numbers. A column of part numbers that is empty is none: each
/// line would be a part that only one file has.
pub fn auto_key(a: &Bom, b: &Bom) -> Result<BomKey, BomError> {
    if a.columns.designator.is_some() && b.columns.designator.is_some() {
        Ok(BomKey::Designator)
    } else if a.columns.part_number.is_some() && b.columns.part_number.is_some() {
        match (numbered(a) > 0, numbered(b) > 0) {
            (false, true) => Err(BomError::new("no_key", "file a names no part number, and the two BOMs do not both name references")),
            (true, false) => Err(BomError::new("no_key", "file b names no part number, and the two BOMs do not both name references")),
            _ => Ok(BomKey::PartNumber),
        }
    } else {
        Err(BomError::new("no_key", "the two BOMs share neither a designator nor a part number column"))
    }
}

fn fmt_qty(q: f64) -> String {
    if q.fract() == 0.0 { format!("{}", q as i64) } else { format!("{q}") }
}

/// Compare two BOMs. `key` None picks one with [`auto_key`].
pub fn compare(a: &Bom, b: &Bom, key: Option<BomKey>) -> Result<BomDiff, BomError> {
    let key = match key {
        Some(k) => k,
        None => auto_key(a, b)?,
    };
    let need = |bom: &Bom, side: &str| -> Result<(), BomError> {
        let has = match key {
            BomKey::Designator => bom.columns.designator.is_some(),
            BomKey::PartNumber => bom.columns.part_number.is_some() || bom.columns.value.is_some(),
        };
        if has { Ok(()) } else { Err(BomError::new("missing_key", format!("file {side} has no {key:?} column"))) }
    };
    need(a, "a")?;
    need(b, "b")?;
    let (mut ia, mut ib) = (index(a, key, "a")?, index(b, key, "b")?);
    // A part of a torn row is neither the same nor another one: `unread` names the row.
    let doubt = doubtful(a, b, key);
    ia.retain(|k, _| !doubt.contains(k));
    ib.retain(|k, _| !doubt.contains(k));

    let to_part = |k: &String, it: &Item| Part {
        key: k.clone(),
        part_number: it.part_number.clone(),
        value: it.value.clone(),
        footprint: it.footprint.clone(),
        quantity: it.quantity,
    };
    let mut diff = BomDiff {
        key,
        added: ib.iter().filter(|(k, _)| !ia.contains_key(*k)).map(|(k, v)| to_part(k, v)).collect(),
        removed: ia.iter().filter(|(k, _)| !ib.contains_key(*k)).map(|(k, v)| to_part(k, v)).collect(),
        changes: Vec::new(),
        quantity_changes: Vec::new(),
        unchanged: 0,
        spelling_only: 0,
        notes: a.notes.iter().map(|n| format!("a {n}")).chain(b.notes.iter().map(|n| format!("b {n}"))).collect(),
        not_checked: Vec::new(),
    };
    diff.not_checked = unchecked(a, b, key);

    // A column of the maker or of a supplier's number is compared when both files name some. When one does, that is said.
    let named = |bom: &Bom, i: usize| bom.lines.iter().any(|l| !l.more()[i].is_empty());
    let both: [bool; 4] = std::array::from_fn(|i| named(a, i) && named(b, i));
    for (i, (what, _)) in MORE.iter().enumerate() {
        match (named(a, i), named(b, i)) {
            (true, false) => diff.not_checked.push(format!("File a, the column {what} is not compared: the other file names none")),
            (false, true) => diff.not_checked.push(format!("File b, the column {what} is not compared: the other file names none")),
            _ => {}
        }
    }

    // The same for the part numbers: a schematic often has none, and that is one thing to say, not a change of each part.
    let (na, nb) = (numbered(a), numbered(b));
    let numbers = (na > 0) == (nb > 0) || key == BomKey::PartNumber;
    if !numbers {
        let (none, some, n) = if na > 0 { ("b", "a", na) } else { ("a", "b", nb) };
        diff.not_checked.push(format!("In file {none} no part has a part number, so the part numbers of {} in file {some} are not compared", if n == 1 { "1 part".to_string() } else { format!("{n} parts") }));
    }
    // Parts whose rated voltage only one of the files names, and those with other words behind the last column.
    let (mut unrated, mut other): (Vec<&str>, Vec<&str>) = (vec![], vec![]);

    for (k, x) in &ia {
        let Some(y) = ib.get(k) else { continue };
        if !x.further.is_empty() && !y.further.is_empty() && x.further != y.further {
            other.push(k);
        }
        let mut found: Vec<Change> = Vec::new();
        let mut push = |kind, a: String, b: String| found.push(Change { key: k.clone(), kind, a, b });
        if x.value != y.value {
            if same_value(&x.value, &y.value) {
                diff.spelling_only += 1;
            } else {
                push(ChangeKind::ValueChanged, x.value.clone(), y.value.clone());
            }
        }
        if x.footprint.trim() != y.footprint.trim() {
            push(ChangeKind::FootprintSwap, x.footprint.clone(), y.footprint.clone());
        }
        if key == BomKey::Designator && numbers && x.part_number.trim() != y.part_number.trim() {
            push(ChangeKind::PartSwap, x.part_number.clone(), y.part_number.clone());
        }
        for (i, (_, kind)) in MORE.iter().enumerate() {
            let j = |s: &BTreeSet<String>| s.iter().cloned().collect::<Vec<_>>().join("; ");
            let (p, q) = (j(&x.more[i]), j(&y.more[i]));
            if *kind == ChangeKind::RatedVoltageChanged && both[i] && p.is_empty() != q.is_empty() {
                unrated.push(k);
                continue;
            }
            // The name of a maker is the same in capitals, and 50 V is the same as 50V.
            let same = match kind {
                ChangeKind::ManufacturerChanged => p.eq_ignore_ascii_case(&q),
                ChangeKind::RatedVoltageChanged => same_rating(&p, &q),
                _ => p == q,
            };
            if both[i] && !same {
                push(*kind, p, q);
            }
        }
        if key == BomKey::PartNumber {
            if x.quantity != y.quantity {
                push(ChangeKind::QuantityChanged, fmt_qty(x.quantity), fmt_qty(y.quantity));
            }
            if x.designators != y.designators {
                let j = |s: &BTreeSet<String>| s.iter().cloned().collect::<Vec<_>>().join(",");
                push(ChangeKind::DesignatorsMoved, j(&x.designators), j(&y.designators));
            }
        }
        if found.is_empty() {
            diff.unchanged += 1;
        }
        diff.changes.append(&mut found);
    }

    if !unrated.is_empty() {
        unrated.sort_by_key(|k| natural(k));
        diff.not_checked.push(format!("Only one of the two files names the rated voltage of {}, so it is not compared", unrated.join(", ")));
    }

    if !other.is_empty() {
        other.sort_by_key(|k| natural(k));
        diff.not_checked.push(format!("Behind the last column the two files have other words for {}, and they are not compared", other.join(", ")));
    }

    // Without the numbers of one file the parts have two names each, and all counts would differ.
    if key == BomKey::Designator && numbers {
        let count = |m: &BTreeMap<String, Item>| {
            let mut c: BTreeMap<String, f64> = BTreeMap::new();
            for it in m.values() {
                *c.entry(part_label(&it.part_number, &it.value, &it.footprint)).or_default() += 1.0;
            }
            c
        };
        let (ca, cb) = (count(&ia), count(&ib));
        let parts: BTreeSet<&String> = ca.keys().chain(cb.keys()).collect();
        for p in parts {
            let (qa, qb) = (ca.get(p).copied().unwrap_or(0.0), cb.get(p).copied().unwrap_or(0.0));
            if qa != qb {
                diff.quantity_changes.push(QuantityChange { part: p.clone(), a: qa, b: qb });
            }
        }
    }
    diff.changes.sort_by(|x, y| natural(&x.key).cmp(&natural(&y.key)).then(x.kind.cmp(&y.kind)));
    diff.added.sort_by_key(|p| natural(&p.key));
    diff.removed.sort_by_key(|p| natural(&p.key));
    Ok(diff)
}

/// Sort key so R2 comes before R10.
fn natural(s: &str) -> (String, u64, String) {
    match split_ref(s) {
        Some((p, n)) => (p.to_string(), n, String::new()),
        None => (s.to_string(), 0, s.to_string()),
    }
}

/// Map a refusal to the engine's report shape.
pub fn refused(a: &str, b: &str, e: &BomError) -> Report {
    Report {
        a: a.to_string(),
        b: b.to_string(),
        error: Some(ReportError { kind: e.kind.to_string(), message: e.message.clone() }),
        ..Report::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csv::read_text;

    #[test]
    fn expands_lists_and_ranges() {
        assert_eq!(expand_designators("C1, C2 C5;C7"), ["C1", "C2", "C5", "C7"]);
        assert_eq!(expand_designators("R1-R4"), ["R1", "R2", "R3", "R4"]);
        assert_eq!(expand_designators("R8-10"), ["R8", "R9", "R10"]);
        // With spaces, and with the dash of a word processor: R2 and R3 were lost.
        for cell in ["R1 - R4", "R1\u{2013}R4", "R1 \u{2013} R4"] {
            assert_eq!(expand_designators(cell), ["R1", "R2", "R3", "R4"], "{cell}");
        }
        assert_eq!(expand_designators("C9, R1 - R3 C5"), ["C9", "R1", "R2", "R3", "C5"]);
        assert_eq!(expand_designators("BT+ BT- R1"), ["BT+", "BT-", "R1"]);
        assert_eq!(expand_designators("TP-GND"), ["TP-GND"]);
        assert_eq!(expand_designators("R5-C7"), ["R5-C7"]);
    }

    #[test]
    fn finds_kicad_and_altium_headers() {
        let k = read(&read_text("Refs,Value,Footprint,Qty,DNP\n\"C1,C2\",100nF,C_0402,2,\n")).unwrap();
        assert_eq!(k.columns.designator, Some(0));
        assert_eq!(k.columns.quantity, Some(3));
        assert_eq!(k.lines[0].designators, ["C1", "C2"]);
        let a = read(&read_text("Title,Board\n\nComment,Description,Designator,Footprint,LibRef,Quantity\n10k,Resistor,\"R1, R2\",0603,RES,2\n")).unwrap();
        assert_eq!(a.columns.value, Some(0));
        assert_eq!(a.columns.designator, Some(2));
        assert_eq!(a.lines[0].value, "10k");
    }

    #[test]
    fn quantity_that_disagrees_is_noted() {
        let b = read(&read_text("Reference,Value,Qty\n\"R1,R2\",10k,3\n")).unwrap();
        assert_eq!(b.notes.len(), 1);
    }

    /// QA of 23 December: "R1,R2" with a quantity of 2 in one file and 3 in the other was "nothing differs", exit 0.
    #[test]
    fn a_quantity_that_disagrees_is_not_the_same() {
        let of = |q: u32| read(&read_text(&format!("Reference,Value,Qty\n\"R1,R2\",10k,{q}\n"))).unwrap();
        for key in [BomKey::Designator, BomKey::PartNumber] {
            let d = compare(&of(2), &of(3), Some(key)).unwrap();
            assert!(d.not_checked.iter().any(|n| n.contains("File b, row 2: quantity 3 but 2 designators")), "{key:?}: {d:?}");
            assert!(compare(&of(2), &of(2), Some(key)).unwrap().not_checked.is_empty());
        }
    }

    #[test]
    fn duplicate_designator_is_refused() {
        let a = read(&read_text("Reference,Value\nR1,10k\nR1,4k7\n")).unwrap();
        let b = read(&read_text("Reference,Value\nR1,10k\n")).unwrap();
        let e = compare(&a, &b, None).unwrap_err();
        assert_eq!(e.kind, "duplicate_key");
    }

    /// Audit A10: a quantity that is no number became the number of designators, or 1, and nothing said so. A line without a
    /// designator was left out of a compare by designator, and nothing said so.
    #[test]
    fn a_quantity_that_is_no_number_and_a_line_without_a_designator_are_not_checked() {
        let a = read(&read_text("Reference,Value,Qty\n\"R1,R2\",10k,two\n,4k7,5\n")).unwrap();
        let d = compare(&a, &a, Some(BomKey::Designator)).unwrap();
        assert!(d.not_checked.iter().any(|n| n.contains("\"two\"") && n.contains("row 2")), "{:?}", d.not_checked);
        assert!(d.not_checked.iter().any(|n| n.contains("row 3") && n.contains("no designator")), "{:?}", d.not_checked);
        let clean = read(&read_text("Reference,Value,Qty\n\"R1,R2\",10k,2\n")).unwrap();
        assert!(compare(&clean, &clean, None).unwrap().not_checked.is_empty());
    }

    /// Audit A12: a column that is not known was not compared, and was not named, so two BOMs that differ in it read as
    /// the same.
    #[test]
    fn a_column_that_is_not_compared_is_named() {
        let a = read(&read_text("Reference,Value,Supplier\nR1,10k,Mouser\n")).unwrap();
        let b = read(&read_text("Reference,Value,Supplier\nR1,10k,Farnell\n")).unwrap();
        let d = compare(&a, &b, None).unwrap();
        assert!(!d.has_differences());
        assert!(d.not_checked.iter().any(|n| n.contains("Supplier") && n.contains("not compared")), "{:?}", d.not_checked);
    }
}
