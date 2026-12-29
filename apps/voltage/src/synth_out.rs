//! The result of a synthesis as the page, the workbook, JSON and the words of the command. Yosys counted; Voltage says what
//! it was counted for and what was not done.

use quarter_chip::{NOT_DONE, SynthResult, Synthesis, Tools};
use quarter_report::{Cell, Part, Report, Source, Table, Worst};
use serde_json::{Value, json};

/// The page and the workbook. `sources` are the files that were synthesized, as they were read.
pub fn report(s: &Synthesis, company: &str, version: &str, sources: &[(String, Vec<u8>)]) -> Report {
    let mut r = Report {
        title: format!("{}: synthesis for {}", s.top, s.target.label()),
        company: company.into(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: s.line(),
        own: Some((match s.result { SynthResult::Synthesized => Worst::NoLimits, SynthResult::Errors => Worst::Crossed, _ => Worst::Open }, s.line())),
        how: vec![
            "Yosys read the files and synthesized the top module. Voltage did not count anything itself: it read the table that Yosys printed at the end.".into(),
            "Flip-flops and LUTs are told apart by the names of the cells of the target. For generic gates there are no LUTs. On ECP5 a carry cell (CCU2C) counts as 2 LUTs and a 16 x 4 RAM (TRELLIS_DPR16X4) as 6.".into(),
        ],
        last_word: format!("Synthesis only. {NOT_DONE} It was not fitted into a device, and nothing here says that it works on a board."),
        sources: sources.iter().map(|(n, b)| Source { name: n.clone(), sha256: quarter_report::sha256(b) }).collect(),
        ..Report::default()
    };
    let mut facts = vec![("Target".to_string(), s.target.label().to_string()), ("Top module".into(), s.top.clone())];
    if !version.is_empty() {
        facts.push(("Tool".into(), version.into()));
    }
    if let Some(c) = &s.counts {
        facts.push(("Cells".into(), c.cells.to_string()));
        if let Some(l) = c.luts {
            facts.push(("LUTs".into(), l.to_string()));
        }
        facts.push(("Flip-flops".into(), c.flip_flops.to_string()));
    }
    facts.push(("Not done".into(), NOT_DONE.into()));
    r.parts.push(Part::Facts(facts));
    if let Some(c) = &s.counts {
        r.parts.push(Part::Table(Table {
            title: format!("Cells by type, synthesized for {}", s.target.label()),
            head: vec!["Cell".into(), "Count".into()],
            rows: c.by_type.iter().map(|(n, k)| vec![Cell::Text(n.clone()), Cell::Shown(*k as f64, k.to_string())]).collect(),
        }));
    }
    if !s.notes.is_empty() {
        r.parts.push(Part::Head("What Yosys said".into()));
        r.parts.push(Part::List(s.notes.iter().map(|n| format!("{}: {}{}", if n.wrong { "Mistake" } else { "Warning" }, n.text, if n.line > 0 { format!(" ({}, line {})", n.file.display(), n.line) } else { String::new() })).collect()));
    }
    r
}

pub fn json(s: &Synthesis, version: &str) -> Value {
    let name = match s.result { SynthResult::Synthesized => "synthesized", SynthResult::Errors => "errors", SynthResult::Missing => "yosys-missing", SynthResult::Endless => "time-limit", SynthResult::Stopped => "stopped", SynthResult::Unread => "unread" };
    let c = s.counts.as_ref();
    json!({
        "result": name,
        "exit": s.exit(),
        "target": s.target.name(),
        "top": s.top,
        "tool": version,
        "line": s.line(),
        "cells": c.map(|c| c.cells),
        "luts": c.and_then(|c| c.luts),
        "flip_flops": c.map(|c| c.flip_flops),
        "by_type": c.map(|c| c.by_type.iter().map(|(n, k)| (n.clone(), json!(k))).collect::<serde_json::Map<_, _>>()),
        "not_done": NOT_DONE,
        "hint": (s.result == SynthResult::Missing).then(Tools::get_yosys),
        "messages": s.notes.iter().map(|n| json!({"file": n.file.display().to_string(), "line": n.line, "error": n.wrong, "text": n.text})).collect::<Vec<_>>(),
    })
}

/// What the command prints.
pub fn words(s: &Synthesis) -> String {
    let mut o = format!("{}\n", s.line());
    for n in &s.notes {
        let at = if n.line > 0 { format!("{}:{}: ", n.file.display(), n.line) } else { String::new() };
        o += &format!("{at}{}: {}\n", if n.wrong { "error" } else { "warning" }, n.text);
    }
    if let Some(c) = &s.counts {
        o += &c.by_type.iter().map(|(n, k)| format!("  {k:>6}  {n}\n")).collect::<String>();
    }
    o
}
