//! What was kept of reading real scope files against a second program: `apps/voltage/proofs/scopes.json`, written by
//! `tools/check/bench.py --proof`. Voltage shows its summary, and `tests/proofs.rs` fails when the record no longer fits.

use serde::Deserialize;

const RECORD: &str = include_str!("../proofs/scopes.json");

#[derive(Debug, Deserialize)]
pub struct Record {
    pub date: String,
    /// FNV-1a of `scope.rs` and `csv.rs` as they were when the files were read.
    pub reader_fnv64: String,
    pub second_program: String,
    #[serde(default)]
    pub wrong: usize,
    pub files: Vec<File>,
}

#[derive(Debug, Deserialize)]
pub struct File {
    pub file: String,
    /// "not named in the file" when no file says whose it is.
    pub maker: String,
    pub model: String,
    pub named_by: String,
    pub sha256: String,
    pub numbers: usize,
    /// As a part of the larger of the highest and the lowest value.
    pub largest_difference: f64,
}

pub const UNNAMED: &str = "not named in the file";

pub fn record() -> Result<Record, String> {
    serde_json::from_str(RECORD).map_err(|e| format!("proofs/scopes.json: {e}"))
}

/// FNV-1a, 64 bits, as tools/check/bench.py makes it.
pub fn fnv64(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in parts.iter().flat_map(|p| p.bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The reader's source as it is now.
pub fn reader_now() -> String {
    fnv64(&[include_str!("scope.rs"), include_str!("csv.rs")])
}

/// "read against a second program: 28 files from 5 makers, largest difference 2.2e-16 (4 more files of no named maker)".
pub fn line() -> String {
    let Ok(r) = record() else { return "not read against a second program yet".into() };
    if r.files.is_empty() {
        return "not read against a second program yet".into();
    }
    let named: Vec<&File> = r.files.iter().filter(|f| f.maker != UNNAMED).collect();
    let mut makers: Vec<&str> = named.iter().map(|f| f.maker.as_str()).collect();
    makers.sort_unstable();
    makers.dedup();
    let largest = r.files.iter().map(|f| f.largest_difference).fold(0., f64::max);
    let more = r.files.len() - named.len();
    let stale = if r.reader_fnv64 == reader_now() { String::new() } else { ", the reader has changed since".into() };
    format!(
        "read against a second program: {} files from {} makers, largest difference {largest:.1e}{}{stale}",
        named.len(),
        makers.len(),
        if more > 0 { format!(" ({more} more files of no named maker)") } else { String::new() }
    )
}

/// The reader that a file went through, when no real file has proven it: what the files are called, and what is not known. Made
/// from the name and the bytes of the file, and None for one that an ordinary table reader read. A file that only may be of such a
/// kind is called one: the words may stand on a page that does not need them, and are never missing on one that does.
pub fn unproven(name: &str, bytes: &[u8]) -> Option<(String, String)> {
    const WRITTEN: &str = "read from the layout as written down, the tests write the bytes themselves, and no real instrument file was tried";
    let said = |what: &str, why: &str| Some((what.to_string(), why.to_string()));
    // In the order in which a capture finds its reader.
    if crate::wfm::is_wfm(bytes) {
        return said("Tektronix .wfm files", WRITTEN);
    }
    if crate::isf::is_isf(name) {
        return said("Tektronix .isf files", WRITTEN);
    }
    if crate::binwave::is_bin(name) {
        return said(if bytes.starts_with(b"RG") { "Rigol .bin files" } else { "Keysight .bin files" }, WRITTEN);
    }
    let top = String::from_utf8_lossy(&bytes[..bytes.len().min(16 * 1024)]);
    let lines = || top.lines().take(60).map(|l| l.split([',', ';', '\t']).map(|c| c.trim_matches(|x: char| x.is_whitespace() || x == '"' || x == '\u{feff}').to_lowercase()).collect::<Vec<_>>());
    let key = |c: &str| c.split_once('=').map(|(k, _)| k.chars().filter(char::is_ascii_alphanumeric).collect::<String>());
    if lines().any(|l| ["t0", "tinc"].iter().all(|k| l.iter().any(|c| key(c).as_deref() == Some(k)))) {
        return said("Rigol DHO800 and DHO900 files", "read by a file that somebody posted, and never tried with a real one");
    }
    // "Time,Channel A" and below it "(ms),(V)".
    let letter = |c: &str| c.strip_prefix("channel ").is_some_and(|r| { let mut r = r.chars(); r.next().is_some_and(|c| ('a'..='h').contains(&c)) && !r.next().is_some_and(char::is_alphanumeric) });
    let units = |l: &[String]| l.iter().filter(|c| !c.is_empty()).count() > 1 && l.iter().all(|c| c.is_empty() || (c.starts_with('(') && c.ends_with(')')));
    if lines().any(|l| l.iter().any(|c| letter(c)) || units(&l)) {
        return said("PicoScope files", "read after its manual, and none of its own was tried");
    }
    None
}

/// What the page of a report says of its files: each reader once, in the order of the files.
pub fn once<'a>(of: impl IntoIterator<Item = &'a (String, String)>) -> Vec<(String, String)> {
    of.into_iter().fold(vec![], |mut all, r| {
        if !all.contains(r) {
            all.push(r.clone());
        }
        all
    })
}
