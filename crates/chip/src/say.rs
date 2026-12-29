//! What a simulator said, in plain words, and whether a test passed.

use std::path::PathBuf;

use crate::Verdict;

/// One thing that a tool said about a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub file: PathBuf,
    pub line: usize,
    /// A mistake. The others are warnings.
    pub wrong: bool,
    pub text: String,
    /// What it means and what to do, when that is known.
    pub help: Option<String>,
}

/// "C:\x\a.v:12: error: text" in its parts.
fn parts(l: &str) -> Option<(&str, usize, &str)> {
    let from = if l.as_bytes().get(1) == Some(&b':') { 2 } else { 0 };
    let a = from + l.get(from..)?.find(':')?;
    let rest = &l[a + 1..];
    let e = rest.find(|c: char| !c.is_ascii_digit())?;
    let line = rest[..e].parse().ok()?;
    // GHDL and Verilator write the column too.
    let mut text = rest[e..].strip_prefix(':')?;
    let n = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    if n > 0 {
        text = text[n..].strip_prefix(':').unwrap_or(text);
    }
    Some((&l[..a], line, text.trim()))
}

/// The name that stands in quotes of any kind.
fn name(s: &str) -> Option<&str> {
    let a = s.find(['`', '\'', '"'])? + 1;
    let e = a + s[a..].find(['`', '\'', '"'])?;
    Some(&s[a..e])
}

fn help(t: &str) -> Option<String> {
    let n = name(t).unwrap_or("it");
    let has = |x: &str| t.contains(x);
    Some(if has("syntax error") {
        "The line does not fit the language. Often a semicolon is missing at the end of the line before, or an \"end\".".into()
    } else if has("Unknown module type") {
        let n = t.rsplit(' ').next().unwrap_or(n);
        format!("No file here has a module called {n}. Check the name, or open the folder that it is in.")
    } else if has("Unable to bind") || has("Could not find variable") {
        format!("{n} was never declared here. Check how it is written, or declare it as a wire or a reg.")
    } else if has("is not a valid l-value") || has("cannot be driven by") && has("wire") {
        format!("{n} is a wire, and an always or initial block can only set a reg or a logic. Declare it as one of these.")
    } else if has("reg") && has("cannot be driven by primitives or continuous assignment") {
        format!("{n} is a reg, and \"assign\" can only drive a wire. Declare it as a wire, or set it in an always block.")
    } else if has("Port") && has("expects") && has("bits, got") {
        "The wire at this port is not as wide as the port. The bits that are too many are cut off, and those that are missing are 0 or unknown.".into()
    } else if has("is not a port of") {
        format!("The module has no port called {n}. Look at its first lines for the right name.")
    } else if has("already been declared") || has("already declared") {
        format!("{n} is declared twice.")
    } else if has("No top level modules") {
        "There is nothing to run: no module stands at the top.".into()
    } else if has("implicit definition of wire") {
        format!("{n} was not declared, so the tool made it a wire of one bit. Often this is a name that was written wrong.")
    } else if has("sorry:") {
        "The simulator does not know this part of SystemVerilog yet. It is not your mistake.".into()
    } else if has("Unable to open input file") || has("Include file") && has("not found") {
        "A file that is named here is not there, or not where it was looked for.".into()
    } else if has("no declaration for") {
        format!("{n} was never declared here. Check how it is written, and the \"use\" lines at the top.")
    } else if has("Latch inferred") || has("latch") && has("infer") {
        "Not every way through this block sets the value, so it has to remember the old one. Give it a value at the top of the block.".into()
    } else {
        return None;
    })
}

/// What stands in the words of a tool about lines of files.
pub fn notes(said: &str) -> Vec<Note> {
    let mut out: Vec<Note> = vec![];
    for l in said.lines() {
        let l = l.trim_end();
        let plain = l.trim_start_matches("%Error: ").trim_start_matches("ERROR: ").trim_start_matches("FATAL: ").trim_start_matches("WARNING: ");
        let plain = if let Some(r) = plain.strip_prefix("%Warning-").or(plain.strip_prefix("%Error-")) { r.split_once(": ").map_or(plain, |x| x.1) } else { plain };
        let Some((file, line, text)) = parts(plain) else { continue };
        // A line that goes on with the one before begins with a lonely colon.
        if let Some(more) = text.strip_prefix(": ").or(text.strip_prefix(":")) {
            if let Some(n) = out.last_mut().filter(|n| n.line == line) {
                n.text = format!("{} {}", n.text, more.trim());
                n.help = help(&n.text);
            }
            continue;
        }
        let warning = text.starts_with("warning:") || l.starts_with("%Warning") || l.starts_with("WARNING:") || text.contains(":warning:");
        let text = ["error:", "warning:", "sorry:"].iter().fold(text, |t, p| t.strip_prefix(p).unwrap_or(t)).trim();
        if text.is_empty() && !l.starts_with("ERROR") && !l.starts_with("FATAL") {
            continue;
        }
        let n = Note { file: file.into(), line, wrong: !warning, text: if text.is_empty() { "an assertion did not hold".into() } else { text.into() }, help: help(if l.contains("sorry:") { l } else { text }) };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// The words of a line that a person wrote into a test, with the sign that stands right behind each. Names such as
/// `frame_error` are names and no words, and so are paths.
fn words(l: &str) -> Vec<(&str, char)> {
    let mut out = vec![];
    for part in l.split_whitespace() {
        if part.contains(['/', '\\']) {
            continue;
        }
        let mut at = 0;
        while at < part.len() {
            let rest = &part[at..];
            let Some(from) = rest.find(|c: char| c.is_alphanumeric() || c == '_') else { break };
            let end = rest[from..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(rest.len(), |e| from + e);
            let sign = rest[end..].chars().next().unwrap_or(' ');
            out.push((&rest[from..end], sign));
            at += end;
        }
    }
    out
}

/// "0 of 10 tests passed", "7 out of 8 checks passed", "0/10 passed" and "passed: 3/10": how many passed, of how many.
/// Read before [`words`], which drops what has a stroke in it. "Test 3 of 10 passed" is the number of a test, and no count.
fn counts(t: &str) -> Vec<(u64, u64)> {
    let raw: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == '=').filter(|x| !x.is_empty()).collect();
    let plain: Vec<String> = raw.iter().map(|x| x.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_lowercase()).collect();
    let word = |i: usize| plain.get(i).map_or("", String::as_str);
    let num = |i: usize| word(i).parse::<u64>().ok();
    let passed = |i: usize| matches!(word(i), "passed" | "pass" | "passes");
    let mut out = vec![];
    for i in 0..plain.len() {
        // The two numbers, and where the words behind them begin.
        let stroke = word(i).split_once('/').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u64>().ok()?, i + 1)));
        let spelled = || -> Option<(u64, u64, usize)> {
            match (word(i + 1), word(i + 2)) {
                ("of", _) => Some((num(i)?, num(i + 2)?, i + 3)),
                ("out", "of") => Some((num(i)?, num(i + 3)?, i + 4)),
                _ => None,
            }
        };
        let Some((n, m, after)) = stroke.or_else(spelled) else { continue };
        let ordinal = i > 0 && matches!(word(i - 1), "test" | "case" | "check" | "vector" | "step" | "iteration" | "run") && !raw[i - 1].ends_with(':');
        let mut k = after;
        while k < after + 2 && matches!(word(k), "test" | "tests" | "testcases" | "case" | "cases" | "check" | "checks" | "vectors" | "assertions" | "has" | "have" | "was" | "were") {
            k += 1;
        }
        if !ordinal && (passed(k) || i > 0 && passed(i - 1)) {
            out.push((n, m));
        }
    }
    out
}

/// What one line says about the test: Some(true) that it is good, Some(false) that it is not, None nothing.
fn line(l: &str) -> Option<bool> {
    let t = l.trim();
    if t.starts_with("ERROR:") || t.starts_with("FATAL:") || t.starts_with("%Error") || t.starts_with("Assertion failed") || t.contains(":(assertion error)") || t.contains(":(assertion failure)") || t.contains(":error:") {
        return Some(false);
    }
    // What the simulator says of itself: its own files, warnings, and where it ended.
    if t.starts_with("VCD info:") || t.starts_with("WARNING:") || t.starts_with("Time:") || t.contains("$finish called at") || t.contains(":(assertion warning)") {
        return None;
    }
    // GHDL puts the place and the time before the words: "tb.vhd:12:5:@30ns:(report note): all passed".
    let t = t.split_once("): ").filter(|x| x.0.contains(":(")).map_or(t, |x| x.1);
    let of = counts(t);
    if of.iter().any(|(n, m)| n < m) {
        return Some(false);
    }
    // "0 of 0 passed" checked nothing.
    let nothing = of.iter().any(|(n, m)| *m == 0 || n > m);
    let w = words(t);
    let low: Vec<String> = w.iter().map(|x| x.0.to_lowercase()).collect();
    let count = |i: usize| low.get(i).filter(|x| x.bytes().all(|b| b.is_ascii_digit())).and_then(|x| x.parse::<u64>().ok());
    let is_bad = |x: &str| matches!(x, "fail" | "fails" | "failed" | "failure" | "failures" | "error" | "errors" | "mismatch" | "mismatches" | "wrong");
    let is_good = |x: &str| matches!(x, "pass" | "passed" | "passes" | "success" | "successful" | "successfully");
    // "3 passed, 1 failed" or "passed 3, failed 1": the first word with a number beside it shows how this line counts.
    let first = (0..low.len()).find(|i| (is_bad(&low[*i]) || is_good(&low[*i])) && (i.checked_sub(1).and_then(count).is_some() || count(i + 1).is_some()));
    let before = first.is_some_and(|i| !matches!(w[i].1, ':' | '=') && i.checked_sub(1).and_then(count).is_some());
    let number = |i: usize| if matches!(w[i].1, ':' | '=') { count(i + 1) } else if before { i.checked_sub(1).and_then(count) } else { count(i + 1) };
    let mut good = None;
    for (i, x) in low.iter().enumerate() {
        let last = i.checked_sub(1).map_or("", |k| low[k].as_str());
        // "TEST_PASSED" is written by many as one word.
        let whole = ["test_", "tests_", "all_", "all_tests_", "sim_", "simulation_"].iter().find_map(|p| x.strip_prefix(p)).unwrap_or(x);
        if is_bad(whole) {
            match number(i) {
                Some(0) => {
                    // "frame error = 0" is a signal. "0 errors" and "failed: 0" are a sum.
                    if whole != "error" && whole != "wrong" {
                        good = good.or(Some(true));
                    }
                    continue;
                }
                Some(_) => return Some(false),
                None => {}
            }
            let next = low.get(i + 1).map_or("", String::as_str);
            if matches!(last, "no" | "without" | "zero") {
                if whole != "error" || next.is_empty() || w[i].1 != ' ' {
                    good = good.or(Some(true));
                }
            } else if whole == "error" && matches!(next, "rate" | "bit" | "signal" | "flag" | "budget" | "margin" | "vector" | "correction") {
                // It speaks about an error, and has none.
            } else if whole == "error" && next == "count" {
                if count(i + 2) == Some(0) { good = good.or(Some(true)) } else if count(i + 2).is_some() { return Some(false) }
            } else {
                return Some(false);
            }
        } else if is_good(whole) {
            if matches!(last, "not" | "never") {
                return Some(false);
            }
            let alone = low.len() <= 3 || i == 0 || i + 1 == low.len();
            let about = low.iter().any(|x| matches!(x.as_str(), "test" | "tests" | "check" | "checks" | "all" | "case" | "cases" | "simulation" | "testbench"));
            let shouted = w[i].0.len() > 3 && w[i].0.chars().all(|c| !c.is_lowercase());
            match number(i) {
                Some(0) => {}
                Some(_) => good = good.or(Some(true)),
                // "low pass filter" and "passed through" are no verdict.
                None if shouted || about || (alone && low.len() <= 8) => good = good.or(Some(true)),
                None => {}
            }
        }
    }
    good.filter(|_| !nothing)
}

/// Whether a line can count for the verdict, or be a note. These are kept however long the output is.
pub fn telling(l: &str) -> bool {
    line(l).is_some() || l.starts_with("ERROR:") || l.starts_with("WARNING:") || l.starts_with("FATAL:")
}

/// Whether a run passed, from what it said. A test that says nothing about itself did not pass: it checked nothing
/// that anyone can see. One bad line is enough.
pub fn verdict(said: &str, good_end: bool) -> Verdict {
    let (mut bad, mut good) = (!good_end, false);
    for l in said.lines() {
        match line(l) {
            Some(true) => good = true,
            Some(false) => bad = true,
            None => {}
        }
    }
    if bad { Verdict::Failed } else if good { Verdict::Passed } else { Verdict::Silent }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_icarus_says_is_told() {
        let n = notes("a/tb.v:12: syntax error\na/tb.v:13: error: Malformed statement\nC:\\x\\c.sv:7: error: Unable to bind wire/reg/memory `cuont' in `tb.dut'\ntop.v:3: error: Unknown module type: countr\n2 error(s) during elaboration.\nx.v:9: warning: Port 3 (q) of counter expects 8 bits, got 4.\nx.v:9:        : Padding 4 high bits of the port.\nvvp: cannot open\n");
        assert_eq!(n.len(), 5, "{n:#?}");
        assert_eq!((n[0].line, n[0].wrong, n[0].text.as_str()), (12, true, "syntax error"));
        assert!(n[0].help.as_deref().unwrap().contains("semicolon"));
        assert_eq!((n[2].file.to_str().unwrap(), n[2].line), ("C:\\x\\c.sv", 7));
        assert!(n[2].help.as_deref().unwrap().starts_with("cuont was never declared"));
        assert!(n[3].help.as_deref().unwrap().contains("called countr."));
        assert!(!n[4].wrong && n[4].text.ends_with("Padding 4 high bits of the port."));
    }

    #[test]
    fn what_others_say_is_told() {
        let n = notes("%Error: top.sv:4:9: Can't find definition of variable: 'q'\n%Warning-WIDTHTRUNC: top.sv:8:5: Operator ASSIGNW expects 4 bits\nalu.vhd:10:14: no declaration for \"foo\"\nalu.vhd:12:3:warning: declaration of \"a\" hides port\nERROR: tb.v:20: count is 3, expected 4\n       Time: 50 Scope: tb\n");
        assert_eq!(n.iter().map(|n| (n.line, n.wrong)).collect::<Vec<_>>(), [(4, true), (8, false), (10, true), (12, false), (20, true)], "{n:#?}");
        assert!(n[2].help.as_deref().unwrap().starts_with("foo was never"));
        assert_eq!(n[4].text, "count is 3, expected 4");
    }

    #[test]
    fn a_test_has_to_say_that_it_passed() {
        for (s, v) in [
            ("", Verdict::Silent),
            ("time 5 q=3\n", Verdict::Silent),
            ("All tests passed\n", Verdict::Passed),
            ("PASS\n", Verdict::Passed),
            ("10 tests, 0 errors\n", Verdict::Passed),
            ("errors: 0\n", Verdict::Passed),
            ("No mismatches found\n", Verdict::Passed),
            ("Errors = 3\n", Verdict::Failed),
            ("3 passed, 1 failed\n", Verdict::Failed),
            ("4 passed, 0 failed\n", Verdict::Passed),
            ("test 2 FAILED: got 5\nAll tests passed\n", Verdict::Failed),
            ("did not pass\n", Verdict::Failed),
            ("ERROR: tb.v:20: x\n       Time: 1\nPASS", Verdict::Failed),
            ("tb.vhd:20:5:@30ns:(assertion error): wrong sum\n", Verdict::Failed),
            ("tb.vhd:20:5:@30ns:(report note): all tests passed\n", Verdict::Passed),
            // The number behind a word belongs to it, also when one stands before it.
            ("Passed: 3, Failed: 0\n", Verdict::Passed),
            ("passed 3 failed 0\n", Verdict::Passed),
            ("passed 3 failed 2\n", Verdict::Failed),
            ("Tests: 10 Errors: 0\n", Verdict::Passed),
            ("t=100 errors=0\n", Verdict::Passed),
            ("t=100 errors=4\n", Verdict::Failed),
            ("0 passed\n", Verdict::Silent),
            // A count of those that passed, under the count of all, is a failure.
            ("0 of 10 tests passed\n", Verdict::Failed),
            ("0/10 tests passed\n", Verdict::Failed),
            ("7 out of 8 checks passed\n", Verdict::Failed),
            ("Passed: 3/10\n", Verdict::Failed),
            ("9/10 vectors passed\nPASS\n", Verdict::Failed),
            ("10 of 10 tests passed\n", Verdict::Passed),
            ("10/10 passed\n", Verdict::Passed),
            ("0 of 0 tests passed\n", Verdict::Silent),
            ("Test 3 of 10 passed\n", Verdict::Passed),
            // Names of tests, folders and signals are no verdict.
            ("VCD info: dumpfile /tmp/error/frame_error_tb/waves.vcd opened for output.\nPASS\n", Verdict::Passed),
            ("VCD info: dumpfile /tmp/pass_through_tb/waves.vcd opened for output.\n", Verdict::Silent),
            ("/home/me/fail/pass_tb.v:9: $finish called at 100 (1s)\n", Verdict::Silent),
            ("WARNING: /home/me/error/tb.v:9: nothing is wrong\n", Verdict::Silent),
            ("pass_through_tb is done\n", Verdict::Silent),
            ("t=5 frame_error=0\n", Verdict::Silent),
            ("t=5 frame_error=1\n", Verdict::Silent),
            ("t=5 error=0\n", Verdict::Silent),
            ("low pass filter output 12\n", Verdict::Silent),
            ("the token was passed through the second stage of the pipe at 40 ns\n", Verdict::Silent),
            ("bit error rate 0.01\n", Verdict::Silent),
            ("error count: 0\n", Verdict::Passed),
            ("TEST_PASSED\n", Verdict::Passed),
            ("ALL TESTS PASSED!\n", Verdict::Passed),
            ("simulation finished successfully\n", Verdict::Passed),
            ("TEST_FAILED\nPASS\n", Verdict::Failed),
            ("expected 4, got 5: wrong\n", Verdict::Failed),
        ] {
            assert_eq!(verdict(s, true), v, "{s}");
        }
        assert_eq!(verdict("PASS", false), Verdict::Failed);
    }
}
