//! Voltage's engine: the BOM and capture readers in Rust, behind the shared
//! [`quarter_engine::Engine`] trait. Anything that is neither a BOM nor a capture
//! goes to a fallback engine (the `quarter` CLI) when one is set.

use std::path::Path;

use quarter_engine::{
    CheckpointRequest, CompareRequest, Engine, EngineError, ExitCode, Report, ReportError, RunsCompareRequest,
};

use crate::bom::{self, BomDiff, BomKey};
use crate::csv;
use crate::scope::{self, ScopeDiff, Tolerance};

/// Which reader a compare used, with its full detail.
#[derive(Debug, Clone, PartialEq)]
pub enum Detail {
    Bom(BomDiff),
    Scope(ScopeDiff),
    /// Refused or handed to the fallback.
    None,
}

/// A compare with its exit code (which can be 5, something not checked) and detail.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub exit: ExitCode,
    pub report: Report,
    pub detail: Detail,
}

/// Force a reader instead of sniffing the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bom,
    Scope,
}

#[derive(Default)]
pub struct VoltageEngine {
    pub tolerance: Tolerance,
    pub kind: Option<Kind>,
    pub fallback: Option<Box<dyn Engine>>,
}

fn refused(req: &CompareRequest, kind: &str, message: String) -> Outcome {
    let report = Report {
        a: req.a.clone(),
        b: req.b.clone(),
        error: Some(ReportError { kind: kind.to_string(), message }),
        ..Report::default()
    };
    Outcome { exit: ExitCode::Error, report, detail: Detail::None }
}

impl VoltageEngine {
    /// Compare, keeping the exit code and the full detail.
    pub fn compare_full(&self, req: &CompareRequest) -> Outcome {
        let (text_a, text_b) = match (read(&req.a), read(&req.b)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => return refused(req, "read_error", e),
        };
        let (rows_a, rows_b) = (csv::read_text(&text_a), csv::read_text(&text_b));
        // A capture is a table of numbers: split as a spreadsheet writes it, with its decimal commas read.
        let (table_a, table_b) = (csv::read_table(&text_a), csv::read_table(&text_b));
        let kind = self.kind.or_else(|| {
            if bom::looks_like_bom(&rows_a) && bom::looks_like_bom(&rows_b) {
                Some(Kind::Bom)
            } else if scope::looks_like_capture(&table_a) && scope::looks_like_capture(&table_b) {
                Some(Kind::Scope)
            } else {
                None
            }
        });
        match kind {
            Some(Kind::Bom) => self.bom(req, &rows_a, &rows_b),
            Some(Kind::Scope) => self.scope(req, (table_a.as_slice(), ends_with_break(&text_a)), (table_b.as_slice(), ends_with_break(&text_b))),
            None => match &self.fallback {
                Some(f) => match f.compare(req) {
                    Ok(report) => Outcome { exit: report.exit_code(), report, detail: Detail::None },
                    Err(e) => refused(req, "internal_error", e.to_string()),
                },
                None => refused(req, "unsupported_format", "neither file pair is a BOM or a scope capture".to_string()),
            },
        }
    }

    fn bom(&self, req: &CompareRequest, ra: &[Vec<String>], rb: &[Vec<String>]) -> Outcome {
        let key = match req.key.first() {
            None => None,
            Some(k) => match BomKey::from_name(k) {
                Some(k) => Some(k),
                None => return refused(req, "missing_key", format!("{k} is not a BOM key (use designator or part_number)")),
            },
        };
        let result = bom::read(ra).and_then(|a| {
            let b = bom::read(rb)?;
            let mut d = bom::compare(&a, &b, key)?;
            if a.lines.is_empty() && b.lines.is_empty() {
                d.not_checked.push("Neither file has a part under its heading, so nothing was compared".into());
            }
            Ok(d)
        });
        match result {
            Ok(d) => {
                let report = d.to_report(&req.a, &req.b, req.show_values);
                // Nothing differs in what was compared, and some of it was not: that is Not checked, never the same.
                let exit = match report.exit_code() {
                    ExitCode::Fine if !d.not_checked.is_empty() => ExitCode::Unchecked,
                    e => e,
                };
                Outcome { exit, report, detail: Detail::Bom(d) }
            }
            Err(e) => Outcome { exit: ExitCode::Error, report: bom::refused(&req.a, &req.b, &e), detail: Detail::None },
        }
    }

    fn scope(&self, req: &CompareRequest, (ra, ea): (&[Vec<String>], bool), (rb, eb): (&[Vec<String>], bool)) -> Outcome {
        let hint = req.key.first().map(String::as_str);
        let take = |rows: &[Vec<String>], ends: bool| {
            scope::read_as_written(rows, hint).map(|mut c| {
                scope::last_row_open(&mut c, rows, ends);
                c
            })
        };
        let result = take(ra, ea).and_then(|a| take(rb, eb).and_then(|b| scope::compare(&a, &b, &self.tolerance)));
        match result {
            Ok(d) => {
                let report = d.to_report(&req.a, &req.b, req.show_values);
                Outcome { exit: d.exit_code(&report), report, detail: Detail::Scope(d) }
            }
            Err(e) => Outcome { exit: ExitCode::Error, report: scope::refused(&req.a, &req.b, &e), detail: Detail::None },
        }
    }
}

/// A file as text, as [`csv::read_file`] reads it.
fn read(path: &str) -> Result<String, String> {
    quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{}: {e}", Path::new(path).display()))
}

fn ends_with_break(text: &str) -> bool {
    quarter_report::ends_its_line(text)
}

impl Engine for VoltageEngine {
    /// The report only. Use [`VoltageEngine::compare_full`] to keep exit code 5.
    fn compare(&self, req: &CompareRequest) -> Result<Report, EngineError> {
        Ok(self.compare_full(req).report)
    }

    fn checkpoint(&self, req: &CheckpointRequest) -> Result<Report, EngineError> {
        match &self.fallback {
            Some(f) => f.checkpoint(req),
            None => Err(EngineError::NotYet("checkpoint")),
        }
    }

    fn runs_compare(&self, req: &RunsCompareRequest) -> Result<Report, EngineError> {
        match &self.fallback {
            Some(f) => f.runs_compare(req),
            None => Err(EngineError::NotYet("runs compare")),
        }
    }
}
