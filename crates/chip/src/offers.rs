//! What can stand where a person is typing: the names of this file, the modules of the design with all their ports
//! written out, and the words of the language. And what the simulator says about a text that was not saved yet.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::run::Job;
use crate::{Design, Language, Module, Note, Tools, bare, language, needs, notes, tokens, verilog, vhdl};

/// One thing that can be written in.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub name: String,
    /// "input [7:0]", "module, 4 ports".
    pub about: String,
    /// The text from here to the cursor gives way to it.
    pub from: usize,
    pub put: String,
    /// Where in `put` the cursor stands afterwards.
    pub cursor: usize,
}

const VERILOG: &str = "module endmodule input output inout wire reg logic bit byte integer int real time parameter localparam assign always always_ff always_comb always_latch initial final begin end if else case casez casex endcase default for while repeat forever posedge negedge or and not function endfunction task endtask generate endgenerate genvar signed unsigned typedef enum struct union packed package endpackage import export interface endinterface modport assert property endproperty sequence endsequence cover assume unique priority fork join join_any join_none wait disable automatic string void return defparam supply0 supply1 tri";
const VHDL: &str = "library use entity is port generic map end architecture of begin signal variable constant process if then elsif else case when others for loop while wait until in out inout buffer and or not xor nand nor xnor to downto type subtype array record range report assert severity function procedure return package body component generate null all after with select open std_logic std_logic_vector unsigned signed integer natural positive boolean rising_edge falling_edge to_integer to_unsigned to_signed resize ieee std_logic_1164 numeric_std work note warning error failure";
const TASKS: &[(&str, &str)] = &[("$display", "writes a line"), ("$write", "writes without a new line"), ("$error", "the test is wrong here, and goes on"), ("$fatal", "the test is wrong here, and ends"), ("$warning", "a warning"), ("$info", "a note"), ("$finish", "ends the test"), ("$stop", "stops the test"), ("$monitor", "writes a line at every change"), ("$time", "the time, as a whole number"), ("$realtime", "the time"), ("$random", "a random number"), ("$urandom", "a random number without a sign"), ("$urandom_range", "a random number between two"), ("$readmemh", "fills a memory from a file, in hex"), ("$readmemb", "fills a memory from a file, in bits"), ("$dumpfile", "the file for waves"), ("$dumpvars", "what goes into the waves"), ("$clog2", "how many bits a number of things needs"), ("$signed", "takes it with a sign"), ("$unsigned", "takes it without a sign"), ("$bits", "how many bits it has"), ("$past", "the value one tick before")];
const MARKS: &[(&str, &str)] = &[("`timescale", "1ns / 1ps"), ("`define", "NAME value"), ("`include", "\"file.vh\""), ("`ifdef", "NAME"), ("`ifndef", "NAME"), ("`else", ""), ("`endif", ""), ("`default_nettype", "none")];
const KINDS: &[&str] = &["input", "output", "inout", "wire", "reg", "logic", "bit", "byte", "integer", "int", "real", "time", "parameter", "localparam", "genvar", "signal", "variable", "constant"];
/// A list that is longer is no help.
const MOST: usize = 40;

/// Whether a word is one of the language.
fn key(w: &str, l: Language) -> bool {
    static BOTH: OnceLock<[HashSet<&str>; 2]> = OnceLock::new();
    let [v, h] = BOTH.get_or_init(|| [VERILOG, VHDL].map(|w| w.split(' ').collect()));
    if l == Language::Verilog { v.contains(w) } else { h.contains(w.to_ascii_lowercase().as_str()) }
}

/// What was declared in a text: the name, and "reg [7:0]".
fn declared(clean: &str, l: Language) -> BTreeMap<String, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    let t = tokens(clean);
    if l == Language::Vhdl {
        // "name, other : in std_logic_vector(7 downto 0)"
        for i in 1..t.len() {
            if t[i].text != ":" || t.get(i + 1).is_none_or(|x| x.text == "=") {
                continue;
            }
            let (mut deep, mut end) = (0, t.len().min(i + 8));
            for (k, x) in t.iter().enumerate().skip(i + 1).take(400) {
                match x.text {
                    "(" => deep += 1,
                    ")" if deep > 0 => deep -= 1,
                    ";" | ")" => { end = k; break }
                    ":" if deep == 0 => { end = k; break }
                    _ => {}
                }
            }
            let kind = clean[t[i].at + 1..t.get(end).map_or(clean.len(), |x| x.at)].split_whitespace().collect::<Vec<_>>().join(" ");
            let mut k = i;
            while k > 0 && is_name(t[k - 1].text) {
                out.insert(t[k - 1].text.into(), kind.trim_end_matches(':').trim().chars().take(40).collect());
                if k < 2 || t[k - 2].text != "," { break }
                k -= 2;
            }
        }
        return out;
    }
    // `begun`: words of this kind were just read, and the next one goes with them, as in "input wire".
    let (mut kind, mut waits, mut begun, mut i) = (String::new(), false, false, 0);
    while i < t.len() {
        let x = t[i].text;
        if KINDS.contains(&x) {
            if !begun { kind.clear() }
            kind = format!("{kind} {x}").trim().into();
            (waits, begun) = (true, true);
        } else if x == "[" && waits {
            let e = (i..t.len().min(i + 200)).find(|k| t[*k].text == "]").unwrap_or(i);
            kind = format!("{kind} {}", &clean[t[i].at..t[e].at + 1]);
            i = e;
        } else if waits && is_name(x) && !key(x, l) {
            // "wire state_t s": the last name before the sign is the one.
            if t.get(i + 1).is_some_and(|n| is_name(n.text) && !key(n.text, l)) {
                kind = format!("{kind} {x}");
            } else {
                out.entry(x.into()).or_insert_with(|| kind.clone());
                (waits, begun) = (false, false);
            }
        } else if x == "," && !kind.is_empty() {
            waits = true;
        } else if matches!(x, ";" | ")") {
            (kind, waits, begun) = (String::new(), false, false);
        } else if x == "=" {
            // "reg a = b, c": what stands behind the sign is no new name until the comma.
            waits = false;
        }
        i += 1;
    }
    out
}

fn is_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
}

/// The part of a file that a place stands in: its module, with its name, or what is outside of all. For VHDL the body
/// with the name of its entity.
fn part(clean: &str, at: usize, l: Language) -> (std::ops::Range<usize>, Option<String>) {
    let t = tokens(clean);
    let word = |i: usize, w: &str| t.get(i).is_some_and(|x| if l == Language::Vhdl { x.text.eq_ignore_ascii_case(w) } else { x.text == w });
    let (mut out, mut open) = ((0..clean.len(), None), None::<(usize, String)>);
    for i in 0..t.len() {
        let begins = match l {
            Language::Verilog if ["module", "interface", "package", "program"].iter().any(|w| word(i, w)) => { let n = if word(i + 1, "automatic") || word(i + 1, "static") { i + 2 } else { i + 1 }; t.get(n).map(|x| x.text) }
            // "entity x is", and not "entity work.x".
            Language::Vhdl if (word(i, "entity") || word(i, "package")) && word(i + 2, "is") => t.get(i + 1).map(|x| x.text),
            Language::Vhdl if word(i, "architecture") && word(i + 2, "of") && word(i + 4, "is") => t.get(i + 3).map(|x| x.text),
            _ => None,
        };
        let ends = l == Language::Verilog && ["endmodule", "endinterface", "endpackage", "endprogram"].iter().any(|w| word(i, w));
        if begins.is_some() || ends {
            let to = if ends { t[i].at + t[i].text.len() } else { t[i].at };
            if let Some((from, name)) = open.take().filter(|o| o.0 <= at && at < to) {
                return (from..to, Some(name));
            }
            if ends && to <= at {
                out.0.start = to;
            }
        }
        if let Some(n) = begins {
            open = Some((t[i].at, n.to_string()));
        }
    }
    match open.filter(|o| o.0 <= at) { Some((from, name)) => (from..clean.len(), Some(name)), None => out }
}

/// Whether a new name is written at a place, such as behind "input wire" or "module". There nothing is offered.
fn new_name(clean: &str, from: usize, l: Language, d: &Design) -> bool {
    let begins = clean[..from].rfind(|c| matches!(c, ';' | '(' | ')')).map_or(0, |i| i + 1);
    let t = tokens(&clean[begins..from]);
    let is = |w: &str, all: &[&str]| if l == Language::Vhdl { all.iter().any(|a| a.eq_ignore_ascii_case(w)) } else { all.contains(&w) };
    let Some(last) = t.last().map(|x| x.text) else {
        // "port (a" and "port (a : in bit; b" in VHDL.
        return l == Language::Vhdl && open_port(clean, from);
    };
    if l == Language::Vhdl {
        let lists = ["signal", "variable", "constant"];
        return is(last, &["signal", "variable", "constant", "entity", "architecture", "type", "subtype", "function", "procedure", "package", "component", "label"])
            || last == "," && (t.iter().any(|x| is(x.text, &lists)) && !t.iter().any(|x| x.text == ":") || open_port(clean, from) && !t.iter().any(|x| x.text == ":"));
    }
    if is(last, KINDS) || is(last, &["signed", "unsigned", "module", "interface", "package", "program", "task", "function", "modport"]) {
        return true;
    }
    // "input wire [7:0] a", and not a name inside of the brackets.
    let shut = t.iter().filter(|x| x.text == "[").count() == t.iter().filter(|x| x.text == "]").count();
    let first = t.iter().rposition(|x| matches!(x.text, "begin" | "end" | "else")).map_or(0, |i| i + 1);
    let tells = t.get(first).is_some_and(|x| is(x.text, KINDS));
    if shut && tells && matches!(last, "]" | ",") && !(last == "]" && t.iter().any(|x| x.text == "=")) {
        return true;
    }
    // "counter u1": the name of this use of a module.
    t.len() == first + 1 && d.modules.iter().any(|m| m.name == last && !m.package)
}

/// Inside of the brackets behind "port" or "generic", and not behind "port map".
fn open_port(clean: &str, at: usize) -> bool {
    let mut deep = 0;
    for (i, c) in clean[..at].char_indices().rev() {
        match c {
            ')' => deep += 1,
            '(' if deep == 0 => return matches!(last_word(&clean[..i]).1.to_ascii_lowercase().as_str(), "port" | "generic"),
            '(' => deep -= 1,
            _ => {}
        }
    }
    false
}

/// The parts of the bracket that begins behind `o`, without those of inner ones. `None` when it is not closed before
/// the statement ends.
fn inside(clean: &str, o: usize) -> Option<(usize, Vec<&str>)> {
    let (mut deep, mut from, mut out) = (0, o + 1, vec![]);
    for (i, c) in clean[o + 1..].char_indices().map(|(i, c)| (i + o + 1, c)) {
        match c {
            '(' | '[' | '{' => deep += 1,
            ')' if deep == 0 => { out.push(&clean[from..i]); return Some((i, out)) }
            ')' | ']' | '}' => deep -= 1,
            ',' if deep == 0 => { out.push(&clean[from..i]); from = i + 1 }
            ';' => return None,
            _ => {}
        }
    }
    None
}

/// The bracket that is open at a place, and not closed before it.
fn open(clean: &str, at: usize) -> Option<usize> {
    let mut deep = 0;
    for (i, c) in clean[..at].char_indices().rev() {
        match c {
            ')' => deep += 1,
            '(' if deep == 0 => return Some(i),
            '(' => deep -= 1,
            ';' => return None,
            _ => {}
        }
    }
    None
}

/// The word that ends a text, and the text before it.
fn last_word(s: &str) -> (&str, &str) {
    let s = s.trim_end();
    let a = s.char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')).last().map_or(s.len(), |x| x.0);
    (&s[..a], &s[a..])
}

/// The module whose ports are connected in the bracket at `at`.
fn owner(clean: &str, at: usize, l: Language) -> Option<String> {
    let before = &clean[..at];
    if l == Language::Vhdl {
        let (before, map) = last_word(before);
        let (before, port) = last_word(before);
        if !map.eq_ignore_ascii_case("map") || !port.eq_ignore_ascii_case("port") {
            return None;
        }
        // "entity work.adder(rtl) generic map (...) port map (": back to the name.
        let mut rest = before.trim_end();
        loop {
            if rest.ends_with(')') {
                rest = rest[..open(rest, rest.len() - 1)?].trim_end();
                let (b, w) = last_word(rest);
                if w.eq_ignore_ascii_case("map") {
                    rest = last_word(b).0.trim_end();
                }
                continue;
            }
            let w = last_word(rest).1;
            return Some(w.rsplit('.').next()?.to_string()).filter(|w| is_name(w));
        }
    }
    let (rest, _) = last_word(before);
    let mut rest = rest.trim_end();
    if rest.ends_with(')') {
        rest = rest[..open(rest, rest.len() - 1)?].trim_end().strip_suffix('#')?.trim_end();
    }
    Some(last_word(rest).1.to_string()).filter(|w| is_name(w))
}

/// A use of a module with every port written out, joined to a signal of the same name where there is one.
fn whole(m: &Module, names: &BTreeMap<String, String>, lead: &str, l: Language, taken: &BTreeSet<&str>) -> String {
    let label = std::iter::once(format!("u_{}", m.name)).chain((2..).map(|n| format!("u_{}_{n}", m.name))).find(|n| !taken.contains(n.as_str())).unwrap_or_default();
    let ports: Vec<String> = m.ports.iter().map(|p| {
        let same = names.keys().find(|n| if l == Language::Vhdl { n.eq_ignore_ascii_case(&p.name) } else { **n == p.name });
        match l { Language::Vhdl => format!("{lead}        {} => {}", p.name, same.map_or("open", |s| s)), Language::Verilog => format!("{lead}    .{}({})", p.name, same.map_or("", |s| s)) }
    }).collect();
    match l {
        Language::Vhdl if ports.is_empty() => format!("{label} : entity work.{};", m.name),
        Language::Vhdl => format!("{label} : entity work.{}\n{lead}    port map (\n{}\n{lead}    );", m.name, ports.join(",\n")),
        Language::Verilog if ports.is_empty() => format!("{} {label} ();", m.name),
        Language::Verilog => format!("{} {label} (\n{}\n{lead});", m.name, ports.join(",\n")),
    }
}

/// Blocks that are written again and again. "|" is where the cursor goes, and each line gets the indent of the first.
fn blocks(l: Language, clock: &str, new: bool) -> Vec<(String, &'static str, String)> {
    let b = |name: &str, about, put: &str| (name.replace("CLK", clock), about, put.replace("CLK", clock));
    match l {
        Language::Vhdl => vec![
            b("process (CLK)", "at every tick", "process (CLK)\nbegin\n    if rising_edge(CLK) then\n        |\n    end if;\nend process;"),
            b("process (all)", "logic without memory", "process (all)\nbegin\n    |\nend process;"),
            b("case is", "one way for each value", "case | is\n    when others => null;\nend case;"),
            b("entity is", "with its architecture", "entity | is\n    port (\n        clk : in std_logic\n    );\nend entity;"),
        ],
        Language::Verilog => {
            let mut v = vec![
                b("always @(posedge CLK)", "at every tick", "always @(posedge CLK) begin\n    |\nend"),
                b("always @(*)", "logic without memory", "always @(*) begin\n    |\nend"),
                b("initial begin", "once, at the beginning", "initial begin\n    |\nend"),
                b("case ()", "one way for each value", "case (|)\n    default: ;\nendcase"),
                b("for ()", "again and again", "for (i = 0; i < |; i = i + 1) begin\nend"),
                b("module ()", "a new one", "module | (\n    input wire clk\n);\n\nendmodule"),
            ];
            if new {
                v.insert(0, b("always_ff @(posedge CLK)", "at every tick", "always_ff @(posedge CLK) begin\n    |\nend"));
                v.insert(1, b("always_comb", "logic without memory", "always_comb begin\n    |\nend"));
            }
            v
        }
    }
}

/// What can stand at `at`. With `asked` also when nothing was typed yet.
pub fn offers(d: &Design, file: &Path, text: &str, at: usize, asked: bool) -> Vec<Offer> {
    let Some(l) = language(file) else { return vec![] };
    let clean = bare(text, l);
    if !text.is_char_boundary(at) || clean.len() != text.len() || !clean.is_char_boundary(at) {
        return vec![];
    }
    let vl = l == Language::Verilog;
    let from = text[..at].char_indices().rev().take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || vl && matches!(c, '$' | '`')).last().map_or(at, |x| x.0);
    let typed = &text[from..at];
    let line = text[..from].rfind('\n').map_or(0, |i| i + 1);
    let seen = text[line..at].trim_end().len();
    // In a remark or between quotes there is nothing to offer.
    if clean[from..at] != *typed || seen > 0 && clean[line..line + seen].ends_with(' ') || clean[line..at].matches('"').count() % 2 == 1 || typed.starts_with(|c: char| c.is_ascii_digit()) {
        return vec![];
    }
    let low = typed.to_lowercase();
    // How well a name fits what was typed: as it is written, in other letters, or somewhere inside.
    let fits = |n: &str| {
        let x = n.to_lowercase();
        if n.starts_with(typed) { Some(0) } else if x.starts_with(&low) { Some(1) } else if low.len() >= 3 && x.contains(&low) { Some(2) } else { None }
    };
    let plain = |name: &str, about: String, put: String| Offer { name: name.into(), about, from, cursor: put.len(), put };
    let first = clean[..from].trim_end();
    let dot = vl && clean[..from].ends_with('.');
    let ports = open(&clean, from).filter(|_| dot || !vl && first.ends_with(['(', ',']));
    // Nothing to look for, as after most keys: the names of a long file are not read for it.
    if ports.is_none() && !asked && (typed.is_empty() || typed.len() < 2 && !typed.starts_with(['$', '`'])) {
        return vec![];
    }
    let (around, inside_of) = part(&clean, at, l);
    let mut names = declared(&clean[around.clone()], l);
    let there: BTreeSet<&str> = tokens(&clean[around.clone()]).into_iter().filter(|t| around.start + t.at != from && is_name(t.text) && !key(t.text, l)).map(|t| t.text).collect();
    // What is being typed is no name yet, also where it looks like one.
    if !there.contains(typed) {
        names.remove(typed);
    }
    if let Some(e) = inside_of.as_ref().filter(|_| !vl) {
        // The ports of a body in VHDL stand in its entity, which may be in another file.
        if let Some(m) = d.modules.iter().find(|m| !m.package && m.name.eq_ignore_ascii_case(e)) {
            m.ports.iter().for_each(|p| _ = names.entry(p.name.clone()).or_insert_with(|| format!("{} {}", p.way, p.range).trim().into()));
        }
        for x in tokens(&clean).windows(3).filter(|x| x[0].text.eq_ignore_ascii_case("entity") && x[1].text.eq_ignore_ascii_case(e) && x[2].text.eq_ignore_ascii_case("is")) {
            names.extend(declared(&clean[part(&clean, x[0].at, l).0], l));
        }
    }

    // The ports of the module that is connected here.
    if let Some(o) = ports {
        if let Some(m) = owner(&clean, o, l).and_then(|n| d.modules.iter().find(|m| if vl { m.name == n } else { m.name.eq_ignore_ascii_case(&n) })) {
            // While it is not closed, what follows may be another statement, so only what stands before counts.
            let before = format!("{})", &clean[..from]);
            let all = inside(&clean, o).filter(|x| x.0 >= at).map(|x| x.1).or(inside(&before, o).map(|x| x.1)).unwrap_or_default();
            let word = |p: &str| p.trim_start().trim_start_matches('.').trim_start().split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_string();
            let mine = all.iter().position(|p| { let i = p.as_ptr() as usize; let c = if p.is_empty() { 0 } else { i }; c != 0 && (c..=c + p.len()).contains(&(clean.as_ptr() as usize + from)) });
            let named: Vec<String> = all.iter().enumerate().filter(|(i, p)| Some(*i) != mine && if vl { p.trim_start().starts_with('.') } else { p.contains("=>") }).map(|(_, p)| word(p)).collect();
            // Those that are given by their place come first.
            let placed = if vl { 0 } else { all.iter().enumerate().take_while(|(i, p)| Some(*i) != mine && !p.contains("=>") && !p.trim().is_empty()).count() };
            let has = |p: &str| m.ports.iter().take(placed).any(|x| x.name == p) || named.iter().any(|n| if vl { n == p } else { n.eq_ignore_ascii_case(p) });
            let left: Vec<_> = m.ports.iter().filter(|p| !has(&p.name)).collect();
            let follows = clean[at..].trim_start().starts_with(if vl { "(" } else { "=>" });
            let join = |p: &crate::Port| {
                let same = names.keys().find(|n| if vl { **n == p.name } else { n.eq_ignore_ascii_case(&p.name) }).map_or("", |s| s);
                if vl { format!("{}({same})", p.name) } else { format!("{} => {same}", p.name) }
            };
            let mut out: Vec<(u8, Offer)> = left.iter().filter_map(|p| {
                let put = if follows { p.name.clone() } else { join(p) };
                let cursor = if !follows && vl && put.ends_with("()") { put.len() - 1 } else { put.len() };
                Some((fits(&p.name)?, Offer { name: p.name.clone(), about: format!("{} {}", p.way, p.range).trim().into(), from, put, cursor }))
            }).collect();
            // One that is typed whole comes before a longer one.
            out.sort_by_key(|x| (x.0, if typed.is_empty() { 0 } else { x.1.name.len() }));
            let mut out: Vec<Offer> = out.into_iter().map(|x| x.1).collect();
            if typed.is_empty() && left.len() > 1 && !follows {
                let lead: String = " ".repeat(clean[line..from].chars().count() - usize::from(dot));
                let lead = if clean[line..from].trim_matches([' ', '.']).is_empty() { lead } else { format!("{}    ", text[line..from].chars().take_while(|c| *c == ' ').collect::<String>()) };
                let put = left.iter().map(|p| join(p)).collect::<Vec<_>>().join(&format!(",\n{lead}{}", if vl { "." } else { "" }));
                out.insert(0, plain(&format!("all {} ports", left.len()), "each in its own line".into(), put));
            }
            return out;
        }
        if dot {
            return vec![];
        }
    }
    if dot || !asked && (typed.is_empty() || typed.len() < 2 && !typed.starts_with(['$', '`']) || new_name(&clean, from, l, d)) {
        return vec![];
    }
    if typed.starts_with('$') || typed.starts_with('`') {
        let list = if typed.starts_with('$') { TASKS } else { MARKS };
        return list.iter().filter(|x| x.0.starts_with(&low) && x.0 != low).map(|(n, about)| plain(n, (*about).into(), if typed.starts_with('`') && !about.is_empty() { format!("{n} {about}") } else { (*n).into() })).collect();
    }

    let starts = clean[line..from].trim().is_empty();
    let lead: String = text[line..from].chars().take_while(|c| *c == ' ').collect();
    let words: &str = if vl { VERILOG } else { VHDL };
    let here: BTreeSet<&str> = there.into_iter().chain(names.keys().map(String::as_str)).collect();
    // A word that is whole needs no help: Enter after "end" begins a line, and does not make it "endmodule".
    if !asked && (key(typed, l) || here.contains(typed) || d.modules.iter().any(|m| m.name == typed)) {
        return vec![];
    }
    let mut out: Vec<(u8, u8, Offer)> = vec![];
    // Not the one that the cursor stands in. Another of the same file is as good as any.
    let mine = |n: &str| inside_of.as_ref().is_some_and(|m| if vl { m == n } else { m.eq_ignore_ascii_case(n) });
    if starts {
        // A clock is one bit, and no constant. An input comes before a signal of the module.
        let bit: Vec<(&String, String)> = names.iter().filter(|(_, k)| !k.contains(['[', '(']) && !["parameter", "localparam", "constant", "integer", "real", "time", "genvar", "natural"].iter().any(|w| k.to_lowercase().split(' ').any(|x| x == *w))).map(|(n, k)| (n, k.to_lowercase())).collect();
        let named = |n: &str| { let n = n.to_lowercase(); n.contains("clk") || n.contains("clock") };
        let clock = bit.iter().find(|(n, _)| { let n = n.to_lowercase(); n == "clk" || n == "clock" }).or(bit.iter().find(|(n, k)| named(n) && k.split(' ').any(|x| x == "input" || x == "in"))).or(bit.iter().find(|(n, _)| named(n))).map_or("clk", |x| x.0.as_str());
        for (name, about, put) in blocks(l, clock, file.extension().is_some_and(|e| e.eq_ignore_ascii_case("sv"))) {
            if let Some(k) = fits(&name).filter(|k| *k < 2) {
                let put = put.replace('\n', &format!("\n{lead}"));
                let cursor = put.find('|').unwrap_or(put.len());
                out.push((k, 2, Offer { name, about: about.into(), from, cursor, put: put.replacen('|', "", 1) }));
            }
        }
    }
    for m in d.modules.iter().filter(|m| !mine(&m.name) && !d.tests.iter().any(|t| t.name == m.name)) {
        if let Some(k) = fits(&m.name) {
            let about = if m.package { "package".to_string() } else { format!("{}, {} ports", if vl { "module" } else { "entity" }, m.ports.len()) };
            let put = if starts && !m.package && m.language == l { whole(m, &names, &lead, l, &here) } else { m.name.clone() };
            out.push((k, 1, plain(&m.name, about, put)));
        }
    }
    for n in here.iter().filter(|n| **n != typed && !d.modules.iter().any(|m| m.name == **n && !mine(n))) {
        if let Some(k) = fits(n) {
            out.push((k, 0, plain(n, names.get(*n).cloned().unwrap_or_default(), (*n).into())));
        }
    }
    for w in words.split(' ').filter(|w| *w != typed) {
        if let Some(k) = fits(w).filter(|k| *k < 2) {
            out.push((k, 3, plain(w, String::new(), w.into())));
        }
    }
    out.sort_by(|a, b| (a.0, a.1, a.2.name.len(), &a.2.name).cmp(&(b.0, b.1, b.2.name.len(), &b.2.name)));
    out.truncate(MOST);
    out.into_iter().map(|x| x.2).collect()
}

/// What the simulator says about a file as it stands in the editor, not saved yet. `out` is a folder for this alone.
/// None when there is no simulator for it, or when it was stopped.
pub fn check(d: &Design, file: &Path, text: &str, tools: &Tools, out: &Path, stop: &AtomicBool) -> Option<Vec<Note>> {
    let l = language(file)?;
    let tool = match l { Language::Verilog => tools.iverilog.as_ref(), Language::Vhdl => tools.ghdl.as_ref() }?;
    std::fs::create_dir_all(out).ok()?;
    let half = out.join(file.file_name()?);
    std::fs::write(&half, text).ok()?;
    // The design with this file as it is now.
    let new: Vec<(Module, BTreeSet<String>)> = match l { Language::Verilog => verilog(file, text), Language::Vhdl => vhdl(file, text) };
    let mut all: Vec<Module> = d.modules.iter().filter(|m| m.file != file).cloned().collect();
    let known: BTreeSet<String> = all.iter().map(|m| &m.name).chain(new.iter().map(|m| &m.0.name)).cloned().collect();
    let mine: Vec<Module> = new.into_iter().map(|(mut m, n)| { m.uses = n.iter().filter(|n| known.contains(*n) && **n != m.name).cloned().collect(); m }).collect();
    all.extend(mine.iter().cloned());
    let mut files: Vec<PathBuf> = vec![];
    for f in mine.iter().flat_map(|m| needs(&all, m)) {
        if !files.contains(&f) {
            files.push(f);
        }
    }
    if !files.iter().any(|f| f == file) {
        files.push(file.into());
    }
    let say = |p: &Path| p.to_string_lossy().into_owned();
    let names = files.iter().map(|f| say(if f == file { &half } else { f }));
    let mut args: Vec<String> = match l {
        Language::Verilog => ["-g2012", "-Wall", "-Wno-timescale", "-t", "null"].map(String::from).to_vec(),
        Language::Vhdl => vec!["-a".into(), "--std=08".into(), format!("--workdir={}", out.display())],
    };
    if l == Language::Verilog {
        args.extend(d.includes.iter().map(PathBuf::as_path).chain(files.iter().filter_map(|f| f.parent())).map(|i| format!("-I{}", i.display())));
        args.extend(mine.iter().filter(|m| !m.package).flat_map(|m| ["-s".into(), m.name.clone()]));
    }
    args.extend(names);
    let done = Job::new(&tool.path, file.parent()?, Duration::from_secs(10)).run(&args, stop, || false);
    if done.stopped || done.late {
        return None;
    }
    let mut out: Vec<Note> = notes(&done.said).into_iter().filter(|n| n.file == half || half.ends_with(&n.file)).map(|n| Note { file: file.into(), ..n }).collect();
    out.dedup();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const COUNTER: &str = "module counter #(parameter W = 8) (\n  input wire clk,\n  input wire rst,\n  output reg [W-1:0] q\n);\nendmodule\n";
    const ADDER: &str = "entity adder is port (a, b : in std_logic; q : out std_logic); end entity;\narchitecture r of adder is begin end;\n";

    fn design() -> Design {
        Design::texts(&[("rtl/counter.v", COUNTER), ("rtl/adder.vhd", ADDER)].map(|(f, s)| (PathBuf::from(f), s.to_string())))
    }

    /// The offers where "|" stands.
    fn at(file: &str, text: &str, asked: bool) -> Vec<Offer> {
        let i = text.find('|').unwrap();
        offers(&design(), Path::new(file), &text.replacen('|', "", 1), i, asked)
    }

    fn put(text: &str, o: &Offer) -> String {
        let i = text.find('|').unwrap();
        let t = text.replacen('|', "", 1);
        format!("{}{}{}", &t[..o.from], o.put, &t[i..])
    }

    #[test]
    fn names_of_the_file_come_with_what_they_are() {
        let v = at("a.v", "module top(input wire clk, input wire [3:0] count_in);\n  reg [7:0] counted, other = count_in;\n  assign x = cou|;\nendmodule\n", false);
        assert_eq!(v.iter().map(|o| (o.name.as_str(), o.about.as_str())).collect::<Vec<_>>(), [("counted", "reg [7:0]"), ("count_in", "input wire [3:0]"), ("counter", "module, 3 ports")]);
        assert_eq!(v[2].put, "counter", "in the middle of a line it is only a name");
        // One letter is too little, and a name that is there whole is not offered again.
        assert!(at("a.v", "reg ab;\nassign a|", false).is_empty());
        assert!(!at("a.v", "reg ab;\nassign a|", true).is_empty());
        assert!(at("a.v", "reg ab;\nassign ab|", false).is_empty());
        assert!(at("a.v", "begin\nend|", false).is_empty() && at("a.v", "begin\nend|", true).iter().any(|o| o.name == "endmodule"));
    }

    #[test]
    fn a_module_comes_with_its_ports() {
        let text = "module top(input wire clk);\n  wire [7:0] q;\n  coun|\nendmodule\n";
        let v = at("rtl/top.v", text, false);
        assert_eq!(put(text, &v[0]), "module top(input wire clk);\n  wire [7:0] q;\n  counter u_counter (\n      .clk(clk),\n      .rst(),\n      .q(q)\n  );\nendmodule\n");
        // A second one has another name.
        let again = "module top(input wire clk);\n  counter u_counter (.clk(clk));\n  coun|\nendmodule\n";
        assert!(at("rtl/top.v", again, false)[0].put.starts_with("counter u_counter_2 ("));
        // It does not offer itself.
        assert!(at("rtl/counter.v", "module counter();\n  coun|\nendmodule\n", false).iter().all(|o| o.name != "counter" || !o.put.contains('(')));
    }

    #[test]
    fn behind_a_dot_stand_the_ports_that_are_left() {
        let text = "module top(input wire clk);\n  reg rst;\n  counter #(.W(4)) u (\n    .clk(clk),\n    .|\n  );\nendmodule\n";
        let v = at("rtl/top.v", text, false);
        assert_eq!(v.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["all 2 ports", "rst", "q"]);
        assert!(put(text, &v[0]).contains("    .clk(clk),\n    .rst(rst),\n    .q()\n  );"), "{}", put(text, &v[0]));
        assert_eq!((v[1].put.as_str(), v[2].put.as_str(), v[2].cursor), ("rst(rst)", "q()", 2));
        // The bracket is there already.
        assert_eq!(at("rtl/top.v", "counter u (.r|(x));", false)[0].put, "rst");
        // In the value of a port, and for a module that nobody knows, there is nothing.
        assert!(at("rtl/top.v", "counter u (.clk(a.|));", false).is_empty());
        assert!(at("rtl/top.v", "other u (.|);", false).is_empty());
    }

    #[test]
    fn a_new_name_is_left_alone() {
        for quiet in ["module top(\n  input wire enabled,\n  output wire led|\n);", "module top(input wire rst_n, input wire rst|);", "module top(input wire data_in, output reg [7:0] data|);", "module top;\n  wire enabled, led|;\nendmodule", "module cou|", "module top;\n  counter cou|", "task cou|"] {
            assert!(at("rtl/top.v", quiet, false).is_empty(), "{quiet}: {:?}", at("rtl/top.v", quiet, false));
        }
        for quiet in ["architecture r of top is\n  signal add_a, add|", "entity top is port (adder_in, add|", "entity top is port (adder_in : in std_logic; add|"] {
            assert!(at("rtl/top.vhd", quiet, false).is_empty(), "{quiet}: {:?}", at("rtl/top.vhd", quiet, false));
        }
        // And a name that is used is helped with, also in brackets.
        assert_eq!(at("a.v", "module t #(parameter WIDTH = 8) (input wire [WID|", false)[0].name, "WIDTH");
        assert_eq!(at("a.v", "module t(input wire count_in);\n  reg x = cou|", false)[0].name, "count_in");
    }

    #[test]
    fn only_the_module_around_counts() {
        let two = "module a(input wire clk);\n  wire [7:0] q;\nendmodule\nmodule b(input wire clk);\n  coun|\nendmodule\n";
        assert!(at("rtl/top.v", two, false)[0].put.contains(".q()"), "the wire q is of the other one: {:?}", at("rtl/top.v", two, false)[0].put);
        assert!(at("rtl/top.v", "module alpha_one(input wire clk);\nendmodule\nmodule b;\n  wire clock;\n  assign x = clo|\nendmodule\n", false).iter().all(|o| o.name != "clk"));
        // A module of the same file can be used as any other.
        let d = Design::texts(&[(PathBuf::from("all.v"), format!("{COUNTER}module t;\n  coun\nendmodule\n"))]);
        let text = format!("{COUNTER}module t;\n  coun\nendmodule\n");
        let v = offers(&d, Path::new("all.v"), &text, text.find("coun\n").unwrap() + 4, false);
        assert!(v[0].put.starts_with("counter u_counter ("), "{v:?}");
    }

    #[test]
    fn the_ports_that_are_left_are_those_of_this_use() {
        let n = |f: &str, t: &str| at(f, t, false).into_iter().map(|o| o.name).collect::<Vec<_>>();
        // The one below is another statement, though this one is not closed yet.
        assert_eq!(n("rtl/top.v", "module top;\n  counter u1 (.clk(clk), .|\n  counter u2 (.clk(clk), .rst(rst), .q(q2));\nendmodule"), ["all 2 ports", "rst", "q"]);
        assert_eq!(n("rtl/top.v", "counter u1 (.rst(bus.q), .|);"), ["all 2 ports", "clk", "q"]);
        // Given by their place.
        assert_eq!(n("rtl/top.vhd", "u : entity work.adder port map (x, |);"), ["all 2 ports", "b", "q"]);
        assert_eq!(n("rtl/top.v", "counter u1 (.r|, .clk(c));"), ["rst"]);
    }

    #[test]
    fn a_clock_is_one_bit_and_no_constant() {
        let name = |t: &str| at("t.v", t, false).into_iter().find(|o| o.name.starts_with("always @(posedge")).unwrap().name;
        assert_eq!(name("module t #(parameter CLKS_PER_BIT = 87) (input i_Clock, input i_Rst);\n  reg [7:0] r_Clock_Count;\n  alw|"), "always @(posedge i_Clock)");
        assert_eq!(name("module t (input wire sys_clk);\n  reg clk_on;\n  alw|"), "always @(posedge sys_clk)");
    }

    #[test]
    fn a_long_file_does_not_hold_up_the_keys() {
        let long: String = (0..10_000).map(|i| format!("  signal sig{i}_a : std_logic_vector(7 downto 0);\n")).collect();
        let text = format!("architecture r of top is\n  signal x : std_logic_vector(7 downto 0\n{long}begin\n  y <= sig99|;\nend;");
        let t = std::time::Instant::now();
        assert!(!at("rtl/top.vhd", &text, false).is_empty());
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        println!("10,000 lines: {:?}", t.elapsed());
    }

    #[test]
    fn vhdl_is_offered_too() {
        let v = at("rtl/top.vhd", "architecture r of top is\n  signal a, sum_out : std_logic;\nbegin\n  x <= su|;\nend;\n", false);
        assert_eq!((v[0].name.as_str(), v[0].about.as_str()), ("sum_out", "std_logic"));
        let text = "architecture r of top is\n  signal A : std_logic;\nbegin\n  add|\nend;\n";
        assert_eq!(put(text, &at("rtl/top.vhd", text, false)[0]), "architecture r of top is\n  signal A : std_logic;\nbegin\n  u_adder : entity work.adder\n      port map (\n          a => A,\n          b => open,\n          q => open\n      );\nend;\n");
        let v = at("rtl/top.vhd", "u : entity work.adder(r) port map (a => x, |);", false);
        assert_eq!(v.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["all 2 ports", "b", "q"]);
        assert_eq!(v[1].put, "b => ");
    }

    #[test]
    fn blocks_tasks_and_silence() {
        let text = "module t;\n  reg sys_clk;\n  alw|\nendmodule\n";
        let v = at("t.v", text, false);
        assert_eq!(v[0].name, "always @(*)");
        let o = v.iter().find(|o| o.name == "always @(posedge sys_clk)").unwrap();
        assert_eq!((o.put.as_str(), o.cursor), ("always @(posedge sys_clk) begin\n      \n  end", 38));
        assert!(at("t.sv", text, false).iter().any(|o| o.name == "always_ff @(posedge sys_clk)"));
        assert_eq!(at("t.v", "initial $dis|", false)[0].name, "$display");
        assert_eq!(at("t.v", "`times|", false)[0].put, "`timescale 1ns / 1ps");
        for quiet in ["// an al|", "$display(\"al|\");", "/* al| */", "x = 8'd1; // foo |", "assign x = 12|"] {
            assert!(at("t.v", quiet, true).is_empty(), "{quiet}");
        }
        // Nothing here falls over a text that is half written, or not English.
        let whole = "module größe #(parameter W = 8) (input wire [W-1:0] é, output reg q);\n counter u (.clk(é), .q(q)); // ü\nendmodule";
        for i in (0..=whole.len()).filter(|i| whole.is_char_boundary(*i)) {
            for f in ["a.v", "a.sv", "a.vhd"] {
                for o in offers(&design(), Path::new(f), &whole[..i], i, true).into_iter().chain(offers(&design(), Path::new(f), whole, i, true)) {
                    assert!(o.from <= i && o.put.is_char_boundary(o.cursor), "{o:?}");
                }
            }
        }
    }

    #[test]
    fn a_text_that_is_not_saved_is_checked() {
        let tools = Tools::find();
        if tools.iverilog.is_none() {
            return println!("SKIPPED: no Icarus Verilog here");
        }
        let dir = std::env::temp_dir().join(format!("quarter-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("rtl")).unwrap();
        let (top, stop) = (dir.join("rtl/top.v"), AtomicBool::new(false));
        std::fs::write(dir.join("rtl/counter.v"), COUNTER).unwrap();
        std::fs::write(&top, "module top; endmodule\n").unwrap();
        let d = Design::folder(&dir);
        let say = |t: &str| check(&d, &top, t, &tools, &dir.join("out"), &stop).unwrap();
        assert!(say("module top(input wire clk);\n  wire [7:0] q;\n  counter u (.clk(clk), .rst(1'b0), .q(q));\nendmodule\n").iter().all(|n| !n.wrong));
        let n = say("module top(input wire clk);\n  wire [7:0] q;\n  counter u (.clk(clk), .reset(1'b0), .q(q));\nendmodule\n");
        assert!(n.iter().any(|n| n.wrong && n.line == 3 && n.file == top && n.text.contains("reset")), "{n:?}");
        let n = say("module top(input wire clk);\n  assign x = \nendmodule\n");
        assert!(n.iter().any(|n| n.wrong && n.line >= 2), "{n:?}");
        assert_eq!(std::fs::read_to_string(&top).unwrap(), "module top; endmodule\n", "the file itself is not touched");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
