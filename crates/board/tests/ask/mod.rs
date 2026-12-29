//! Questions for KiCad. The tests run where no KiCad is, so each question goes into a file: the drawing, and what we say
//! of it. `tools/check/kicad.py` gives every drawing to KiCad and holds the two answers against each other.
//! The file is the one that KICAD_ASK names. Without it nothing is asked, and the test says so.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::Mutex;

static ONE: Mutex<()> = Mutex::new(());

/// Whether somebody will ask KiCad.
pub fn asked() -> bool {
    let there = std::env::var_os("KICAD_ASK").is_some();
    if !there {
        println!("nobody asks KiCad here. Run tools/check/kicad.py");
    }
    there
}

/// A word as JSON has it.
pub fn word(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if (c as u32) < 32 => out += &format!("\\u{:04x}", c as u32),
            c => out.push(c),
        }
    }
    out + "\""
}

pub fn list(all: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", all.into_iter().collect::<Vec<_>>().join(","))
}

/// Nets as lists of pins, "R1.2".
pub fn nets(all: &BTreeSet<BTreeSet<String>>) -> String {
    list(all.iter().map(|n| list(n.iter().map(|p| word(p)))))
}

/// `kind` says how the answers are compared, `files` are name and text, the first one is the drawing, and `here` is what we
/// say, as JSON.
pub fn ask(kind: &str, name: &str, files: &[(&str, &str)], here: &str) {
    let Some(to) = std::env::var_os("KICAD_ASK") else { return };
    let files = list(files.iter().map(|(n, t)| format!("[{},{}]", word(n), word(t))));
    // One question, one line. Inside a word JSON has no line ends.
    let here = here.replace('\n', " ");
    let line = format!("{{\"ask\":{},\"name\":{},\"files\":{files},\"here\":{here}}}\n", word(kind), word(name));
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::OpenOptions::new().create(true).append(true).open(to).and_then(|mut f| f.write_all(line.as_bytes())).expect("KICAD_ASK");
}

/// Every pin of a part with the name of its net, as JSON.
pub fn names(w: &quarter_board::wired::Wired) -> String {
    let names = w.names();
    let all: BTreeSet<String> = w.units.iter().filter(|u| !u.off_board && !u.name.starts_with('#')).flat_map(|u| u.pins.iter().map(|p| format!("{}:{}", word(&format!("{}.{}", u.name, p.number)), word(&names[p.net]))).collect::<Vec<_>>()).collect();
    format!("{{{}}}", all.into_iter().collect::<Vec<_>>().join(","))
}
