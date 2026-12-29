//! Digital designs: the modules in a folder, how they hang together, and the tests among them. A test is run with the
//! simulator that is on this computer (Icarus Verilog, or GHDL for VHDL), and what it said is told in plain words.

mod offers;
mod run;
mod say;
mod synth;

pub use run::{Job, Outcome, Tool, Tools, Verdict, run};
pub use offers::{Offer, check, offers};
pub use synth::{Counts, NOT_DONE, SynthResult, Synthesis, Target, choose_top, source_files, synth};
pub use say::{Note, notes, telling, verdict};

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Verilog,
    Vhdl,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub name: String,
    /// "input", "output", "inout", as it is written.
    pub way: String,
    /// "[7:0]", or nothing.
    pub range: String,
}

/// A module, an interface or a package; in VHDL an entity or a package.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub name: String,
    pub file: PathBuf,
    pub line: usize,
    pub language: Language,
    pub ports: Vec<Port>,
    /// Names of others in this folder that it needs.
    pub uses: Vec<String>,
    /// It does something by itself at the beginning, as a test does.
    pub starts: bool,
    pub package: bool,
}

/// A module that nothing else uses, that has no ports, and that does something by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Test {
    pub name: String,
    pub file: PathBuf,
    pub line: usize,
    pub language: Language,
    /// All files that it needs, packages first.
    pub files: Vec<PathBuf>,
    /// The file that it writes its waves to by itself.
    pub dump: Option<String>,
    /// Files that it reads while it runs.
    pub reads: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Design {
    pub modules: Vec<Module>,
    pub tests: Vec<Test>,
    /// Folders with files that are included by others.
    pub includes: Vec<PathBuf>,
    /// Changes with every letter of the files, so a result can be told to be of another text.
    pub sum: u64,
}

pub fn language(p: &Path) -> Option<Language> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "v" | "sv" => Some(Language::Verilog),
        "vhd" | "vhdl" => Some(Language::Vhdl),
        _ => None,
    }
}

/// The text without comments and without what stands in quotes, with every line where it was.
fn bare(s: &str, l: Language) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    let blank = |out: &mut Vec<u8>, c: u8| out.push(if c == b'\n' { c } else { b' ' });
    while i < b.len() {
        let two = &b[i..(i + 2).min(b.len())];
        if (l == Language::Verilog && two == b"//") || (l == Language::Vhdl && two == b"--") {
            while i < b.len() && b[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
        } else if l == Language::Verilog && two == b"/*" {
            let end = s[i + 2..].find("*/").map_or(b.len(), |e| i + e + 4);
            b[i..end].iter().for_each(|c| blank(&mut out, *c));
            i = end;
        } else if b[i] == b'"' {
            out.push(b'"');
            i += 1;
            while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                if b[i] == b'\\' && i + 1 < b.len() && l == Language::Verilog {
                    blank(&mut out, b[i]);
                    i += 1;
                }
                blank(&mut out, b[i]);
                i += 1;
            }
            if i < b.len() {
                out.push(b[i]);
                i += 1;
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Token<'a> {
    text: &'a str,
    at: usize,
}

fn tokens(s: &str) -> Vec<Token<'_>> {
    let b = s.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'`' || c >= 128;
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let from = i;
        if word(b[i]) {
            while i < b.len() && word(b[i]) {
                i += 1;
            }
        } else {
            i += 1;
        }
        // Bytes above 127 are kept together, so a cut never falls into a letter.
        out.push(Token { text: s.get(from..i).unwrap_or("?"), at: from });
    }
    out
}

/// The place behind the bracket that closes the one at `i`.
fn close(t: &[Token], i: usize) -> usize {
    let mut deep = 0i32;
    for (k, x) in t.iter().enumerate().skip(i) {
        match x.text {
            "(" | "[" | "{" => deep += 1,
            ")" | "]" | "}" => {
                deep -= 1;
                if deep <= 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    t.len()
}

fn verilog_ports(t: &[Token], s: &str) -> Vec<Port> {
    let (mut out, mut way, mut range, mut i) = (vec![], String::new(), String::new(), 0);
    let mut name = None;
    while i < t.len() {
        match t[i].text {
            w @ ("input" | "output" | "inout" | "ref") => (way, range) = (w.into(), String::new()),
            "[" => {
                let e = close(t, i);
                // Behind a name it is how many there are, not how wide it is.
                if name.is_none() {
                    range = s[t[i].at..t[e - 1].at + 1].to_string();
                }
                i = e;
                continue;
            }
            "=" => {
                while i < t.len() && t[i].text != "," {
                    i = if matches!(t[i].text, "(" | "{" | "[") { close(t, i) } else { i + 1 };
                }
                continue;
            }
            "," => {
                if let Some(n) = name.take() {
                    out.push(Port { name: n, way: way.clone(), range: range.clone() });
                }
            }
            "wire" | "reg" | "logic" | "signed" | "unsigned" | "var" | "bit" | "tri" | "integer" | "." => {}
            x if x.starts_with(|c: char| c.is_alphabetic() || c == '_') => name = Some(x.to_string()),
            _ => {}
        }
        i += 1;
    }
    if let Some(n) = name {
        out.push(Port { name: n, way, range });
    }
    out
}

fn verilog(file: &Path, text: &str) -> Vec<(Module, BTreeSet<String>)> {
    let s = bare(text, Language::Verilog);
    let t = tokens(&s);
    let line = |at: usize| s[..at].matches('\n').count() + 1;
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        let end = match t[i].text { "module" | "macromodule" => "endmodule", "interface" => "endinterface", "package" => "endpackage", "program" => "endprogram", _ => { i += 1; continue } };
        let kind = t[i].text;
        let at = t[i].at;
        i += 1;
        while t.get(i).is_some_and(|x| matches!(x.text, "automatic" | "static")) {
            i += 1;
        }
        let Some(name) = t.get(i).map(|x| x.text).filter(|n| n.starts_with(|c: char| c.is_alphabetic() || c == '_')) else { continue };
        i += 1;
        let stop = t[i..].iter().position(|x| x.text == end).map_or(t.len(), |e| i + e);
        // Imports and parameters stand before the ports.
        let mut k = i;
        while k < stop && !matches!(t[k].text, "(" | ";") {
            if t[k].text == "#" && t.get(k + 1).is_some_and(|x| x.text == "(") {
                k = close(&t, k + 1);
            } else if t[k].text == "import" {
                k = t[k..stop].iter().position(|x| x.text == ";").map_or(stop, |e| k + e + 1);
            } else {
                k += 1;
            }
        }
        let mut ports = vec![];
        if t.get(k).is_some_and(|x| x.text == "(") && k < stop {
            let e = close(&t, k);
            ports = verilog_ports(&t[k + 1..(e - 1).max(k + 1)], &s);
            k = e;
        }
        // Ports in the old way: named in the brackets, told below.
        if ports.iter().any(|p| p.way.is_empty()) {
            let mut j = k;
            while j < stop {
                if matches!(t[j].text, "input" | "output" | "inout") {
                    let e = t[j..stop].iter().position(|x| x.text == ";").map_or(stop, |e| j + e);
                    for p in verilog_ports(&t[j..e], &s) {
                        if let Some(o) = ports.iter_mut().find(|o| o.name == p.name) {
                            (o.way, o.range) = (p.way, p.range);
                        }
                    }
                    j = e;
                }
                j += 1;
            }
        }
        let body = &t[i..stop];
        let names = body.iter().map(|x| x.text).filter(|x| x.starts_with(|c: char| c.is_alphabetic() || c == '_')).map(String::from).collect();
        out.push((Module { name: name.into(), file: file.into(), line: line(at), language: Language::Verilog, ports, uses: vec![], starts: body.iter().any(|x| x.text == "initial") || kind == "program", package: kind == "package" }, names));
        i = stop + 1;
    }
    out
}

fn vhdl(file: &Path, text: &str) -> Vec<(Module, BTreeSet<String>)> {
    let s = bare(text, Language::Vhdl).to_lowercase();
    let t = tokens(&s);
    let line = |at: usize| s[..at].matches('\n').count() + 1;
    // Where the pieces of the file begin: entities, packages, and architectures with the entity that they belong to.
    let begins: Vec<(usize, &str)> = (0..t.len()).filter(|i| (*i == 0 || t[*i - 1].text == ";") && t.get(*i + 2).is_some_and(|x| matches!(x.text, "is" | "of") || t[*i + 1].text == "body")).filter_map(|i| match t[i].text {
        "entity" => Some((i, t[i + 1].text)),
        "architecture" if t[i + 2].text == "of" => t.get(i + 3).map(|x| (i, x.text)),
        "package" => Some((i, if t[i + 1].text == "body" { t[i + 2].text } else { t[i + 1].text })),
        _ => None,
    }).collect();
    // The words of everything that belongs to a name: a design does not use the test that stands below it.
    let own = |name: &str| -> Vec<&str> { begins.iter().enumerate().filter(|x| x.1.1 == name).flat_map(|(k, (from, _))| &t[*from..begins.get(k + 1).map_or(t.len(), |n| n.0)]).map(|x| x.text).collect() };
    let mut out = vec![];
    for i in 0..t.len() {
        let first = i == 0 || t[i - 1].text == ";";
        if !first || !matches!(t[i].text, "entity" | "package") || t.get(i + 1).is_none_or(|n| n.text == "body") || t.get(i + 2).is_none_or(|n| n.text != "is") {
            continue;
        }
        let end = t[i..].iter().position(|x| x.text == "end").map_or(t.len(), |e| i + e);
        let mut ports = vec![];
        if let Some(p) = t[i..end].iter().position(|x| x.text == "port").map(|p| i + p + 1).filter(|p| t.get(*p).is_some_and(|x| x.text == "(")) {
            let e = close(&t, p);
            for part in t[p + 1..(e - 1).max(p + 1)].split(|x| x.text == ";") {
                let Some(c) = part.iter().position(|x| x.text == ":") else { continue };
                let way = part.get(c + 1).map_or("in", |x| x.text);
                let range = part.iter().position(|x| x.text == "(").map_or(String::new(), |r| s[part[r].at..part[close(part, r) - 1].at + 1].to_string());
                ports.extend(part[..c].iter().filter(|x| x.text != "," && x.text != "signal").map(|x| Port { name: x.text.into(), way: match way { "in" => "input", "out" | "buffer" => "output", _ => "inout" }.into(), range: range.clone() }));
            }
        }
        out.push((Module { name: t[i + 1].text.into(), file: file.into(), line: line(t[i].at), language: Language::Vhdl, ports, uses: vec![], starts: own(t[i + 1].text).contains(&"process"), package: t[i].text == "package" }, own(t[i + 1].text).into_iter().map(String::from).filter(|x| x.starts_with(|c: char| c.is_alphabetic())).collect()));
    }
    out
}

/// What stands in quotes behind a word like $dumpfile.
fn quoted(text: &str, word: &str) -> Vec<String> {
    let clean = bare(text, Language::Verilog);
    clean.match_indices(word).filter_map(|(i, _)| {
        let a = i + clean.get(i..)?.find('"')? + 1;
        // Only in the same call.
        if clean[i..a].contains(';') {
            return None;
        }
        let e = a + text.get(a..)?.find('"')?;
        Some(text[a..e].to_string())
    }).collect()
}

impl Design {
    /// Reads all designs under a folder. Folders that tools write to are left out.
    pub fn folder(root: &Path) -> Design {
        let (mut files, mut includes, mut todo) = (vec![], BTreeSet::new(), vec![(root.to_path_buf(), 0)]);
        while let Some((d, deep)) = todo.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let (p, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
                let Ok(kind) = e.file_type() else { continue };
                if kind.is_dir() && deep < 8 && !name.starts_with('.') && !["node_modules", "target", "obj_dir", "build", "sim_build", "work", "db", "incremental_db"].contains(&name.as_str()) {
                    todo.push((p, deep + 1));
                } else if kind.is_file() && language(&p).is_some() {
                    files.push(p);
                } else if p.extension().is_some_and(|e| e == "vh" || e == "svh") {
                    includes.insert(d.clone());
                }
            }
            if files.len() > 5000 {
                break;
            }
        }
        files.sort();
        let texts = files.into_iter().filter_map(|f| { let b = std::fs::read(&f).ok().filter(|b| b.len() < 8 << 20)?; Some((f, String::from_utf8_lossy(&b).into_owned())) }).collect::<Vec<_>>();
        let mut d = Design::texts(&texts);
        d.includes = includes.into_iter().collect();
        d
    }

    pub fn texts(texts: &[(PathBuf, String)]) -> Design {
        let mut found: Vec<(Module, BTreeSet<String>)> = texts.iter().flat_map(|(f, s)| match language(f) { Some(Language::Vhdl) => vhdl(f, s), Some(Language::Verilog) => verilog(f, s), None => vec![] }).collect();
        let known: BTreeSet<String> = found.iter().map(|m| m.0.name.clone()).collect();
        for (m, names) in &mut found {
            m.uses = names.iter().filter(|n| known.contains(*n) && **n != m.name).cloned().collect();
        }
        let modules: Vec<Module> = found.into_iter().map(|m| m.0).collect();
        let used: BTreeSet<&String> = modules.iter().flat_map(|m| &m.uses).collect();
        let tests = modules.iter().filter(|m| m.starts && !m.package && m.ports.is_empty() && !used.contains(&m.name)).map(|m| {
            let files = needs(&modules, m);
            let all = || texts.iter().filter(|t| files.contains(&t.0)).map(|t| t.1.as_str());
            let vl = m.language == Language::Verilog;
            let dump = all().flat_map(|s| if vl { quoted(s, "$dumpfile") } else { vec![] }).next();
            let reads = all().flat_map(|s| if vl { ["$readmemh", "$readmemb"].iter().flat_map(|w| quoted(s, w)).collect() } else { vec![] }).collect();
            Test { name: m.name.clone(), file: m.file.clone(), line: m.line, language: m.language, files, dump, reads }
        }).collect();
        let mut h = DefaultHasher::new();
        texts.hash(&mut h);
        Design { modules, tests, includes: vec![], sum: h.finish() }
    }

    /// Modules that stand at the top: nothing uses them. Tests first.
    pub fn tops(&self) -> Vec<&Module> {
        let used: BTreeSet<&String> = self.modules.iter().flat_map(|m| &m.uses).collect();
        let mut v: Vec<&Module> = self.modules.iter().filter(|m| !m.package && !used.contains(&m.name)).collect();
        v.sort_by_key(|m| (!self.tests.iter().any(|t| t.name == m.name), m.name.clone()));
        v
    }
}

/// The files that a module needs, each behind those that it needs itself.
pub(crate) fn needs(all: &[Module], m: &Module) -> Vec<PathBuf> {
    fn visit<'a>(by: &BTreeMap<&'a str, &'a Module>, m: &'a Module, seen: &mut BTreeSet<&'a str>, out: &mut Vec<&'a Module>) {
        if seen.insert(&m.name) {
            m.uses.iter().filter_map(|u| by.get(u.as_str())).for_each(|u| visit(by, u, seen, out));
            out.push(m);
        }
    }
    // The first of two with one name is taken, unless the other stands beside the one that asks.
    let mut by: BTreeMap<&str, &Module> = BTreeMap::new();
    for x in all {
        let near = |o: &Module| o.file.parent() == m.file.parent();
        by.entry(&x.name).and_modify(|o| if !near(o) && near(x) { *o = x }).or_insert(x);
    }
    let (mut seen, mut out) = (BTreeSet::new(), vec![]);
    visit(&by, m, &mut seen, &mut out);
    out.sort_by_key(|m| !m.package);
    let mut files = vec![];
    for m in out {
        if !files.contains(&m.file) {
            files.push(m.file.clone());
        }
    }
    files
}

/// A small design with tests, to begin with.
pub const START: &[(&str, &str)] = &[
    ("README.md", include_str!("../start/README.md")),
    ("rtl/blink.v", include_str!("../start/rtl/blink.v")),
    ("rtl/uart_tx.v", include_str!("../start/rtl/uart_tx.v")),
    ("test/blink_tb.v", include_str!("../start/test/blink_tb.v")),
    ("test/uart_tx_tb.v", include_str!("../start/test/uart_tx_tb.v")),
];

/// Writes the first design into a folder that is empty or not there yet.
pub fn start(dir: &Path) -> Result<(), String> {
    if std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} is not empty", dir.display()));
    }
    for (name, text) in START {
        let f = dir.join(name);
        f.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&f, text)).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(())
}

/// Where the test is run, so that the files it reads are found: beside it, or at the top of the project.
pub fn place(t: &Test, root: &Path) -> PathBuf {
    let beside = t.file.parent().unwrap_or(root).to_path_buf();
    [beside.clone(), root.to_path_buf()].into_iter().find(|d| t.reads.iter().all(|r| d.join(r).exists())).unwrap_or(beside)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = "// module ghost();\n`timescale 1ns/1ps\nmodule counter #(parameter W = 8, parameter TOP = {W{1'b1}}) (\n  input  wire clk, rst,\n  input  logic [W-1:0] load = '0,\n  output reg [W-1:0] q /* module other */\n);\n  always @(posedge clk) q <= rst ? 0 : q + 1;\nendmodule\n";
    const OLD: &str = "module half(a, b, s, c);\n  input a, b;\n  output [3:0] s;\n  output c;\n  assign s = a ^ b;\n  assign c = a & b;\nendmodule\n";
    const TB: &str = "module tb;\n  import pkg::*;\n  reg clk = 0;\n  counter #(.W(4)) dut (.clk(clk), .rst(1'b0), .q());\n  initial begin $dumpfile(\"out.vcd\"); $dumpvars; $readmemh(\"rom.hex\", m); $display(\"module fake\"); end\nendmodule\n";
    const PKG: &str = "package pkg;\n  typedef enum {A, B} s;\nendpackage\n";

    fn all() -> Design {
        Design::texts(&[("a/tb.sv", TB), ("a/counter.v", COUNTER), ("a/old.v", OLD), ("b/pkg.sv", PKG)].map(|(f, s)| (PathBuf::from(f), s.to_string())))
    }

    #[test]
    fn modules_ports_and_tests_are_found() {
        let d = all();
        assert_eq!(d.modules.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["tb", "counter", "half", "pkg"]);
        let c = &d.modules[1];
        assert_eq!(c.line, 3);
        assert_eq!(c.ports.iter().map(|p| format!("{} {}{}", p.way, p.name, p.range)).collect::<Vec<_>>(), ["input clk", "input rst", "input load[W-1:0]", "output q[W-1:0]"]);
        assert_eq!(d.modules[2].ports.iter().map(|p| format!("{} {}{}", p.way, p.name, p.range)).collect::<Vec<_>>(), ["input a", "input b", "output s[3:0]", "output c"]);
        assert_eq!(d.tests.len(), 1);
        let t = &d.tests[0];
        assert_eq!((t.name.as_str(), t.dump.as_deref(), t.reads.as_slice()), ("tb", Some("out.vcd"), &["rom.hex".to_string()][..]));
        assert_eq!(t.files, ["b/pkg.sv", "a/counter.v", "a/tb.sv"].map(PathBuf::from));
        assert_eq!(d.tops().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["tb", "half"]);
    }

    #[test]
    fn vhdl_is_read() {
        let d = Design::texts(&[
            (PathBuf::from("and2.vhd"), "library ieee; use ieee.std_logic_1164.all;\n-- entity no is\nEntity And2 is\n  port (a, b : in std_logic; q : out std_logic_vector(3 downto 0));\nend And2;\narchitecture x of And2 is begin q(0) <= a and b; end x;\n".into()),
            (PathBuf::from("tb.vhd"), "entity tb is end tb;\narchitecture t of tb is begin dut: entity work.and2 port map(a, b, q); process begin wait; end process; end t;\n".into()),
        ]);
        assert_eq!(d.modules[0].ports.iter().map(|p| format!("{} {}{}", p.way, p.name, p.range)).collect::<Vec<_>>(), ["input a", "input b", "output q(3 downto 0)"]);
        assert_eq!((d.modules[0].line, d.tests.len(), d.tests[0].files.len()), (3, 1, 2));
        // Both in one file, as people write small ones.
        let one = "library ieee;\nentity adder is port (a : in bit; q : out bit); end adder;\narchitecture x of adder is begin q <= a; end x;\nlibrary ieee;\nentity adder_tb is end adder_tb;\narchitecture t of adder_tb is signal a, q : bit; begin dut: entity work.adder port map(a, q); process begin wait; end process; end t;\n";
        let d = Design::texts(&[(PathBuf::from("adder.vhd"), one.into())]);
        assert_eq!(d.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["adder_tb"]);
        assert_eq!(d.modules.iter().map(|m| (m.name.as_str(), m.starts, m.uses.len())).collect::<Vec<_>>(), [("adder", false, 0), ("adder_tb", true, 1)]);
        assert_ne!(d.sum, Design::texts(&[(PathBuf::from("adder.vhd"), one.replace("q <= a", "q <= not a"))]).sum);
    }

    #[test]
    fn half_a_file_is_no_trouble() {
        for n in 0..COUNTER.len() {
            let _ = Design::texts(&[(PathBuf::from("a.v"), COUNTER[..n].into()), (PathBuf::from("b.vhd"), TB[..n.min(TB.len())].into())]);
        }
        assert!(Design::texts(&[(PathBuf::from("a.v"), "module é (\u{1F600}; /* ".into())]).tests.is_empty());
    }
}
