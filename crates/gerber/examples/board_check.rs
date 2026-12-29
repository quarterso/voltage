//! `board_check FOLDER [--track MM] [--gap MM] [--drill MM] [--drill-max MM] [--wall MM] [--layers N] [--half-holes N] [--look MM]`
//!
//! Reads the Gerber and Excellon files of one folder and says what it found. The limits are the ones of the board
//! house the order goes to, in millimetres; without them the sizes are only measured.
//!
//! Ends with 0 when nothing says stop, 3 when something does, and 2 when the folder could not be read or the
//! command was wrong.

use std::path::Path;
use std::process::ExitCode;

use quarter_gerber::{Limits, Rules, check, folder};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut rules = Rules::default();
    let mut dir = None;
    while let Some(a) = args.next() {
        if !a.starts_with("--") {
            dir = Some(a);
            continue;
        }
        let value = args.next().and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0);
        let Some(v) = value else {
            eprintln!("{a} needs a number");
            return ExitCode::from(2);
        };
        match a.as_str() {
            "--track" => rules.track_mm = Some(v),
            "--gap" => rules.gap_mm = Some(v),
            "--drill" => rules.drill_mm = Some(v),
            "--drill-max" => rules.drill_max_mm = Some(v),
            "--wall" => rules.hole_wall_mm = Some(v),
            "--layers" => rules.copper_layers = Some(v as u16),
            "--half-holes" => rules.half_holes = Some(v as usize),
            "--look" => rules.look_mm = v,
            _ => {
                eprintln!("{a} is not known");
                return ExitCode::from(2);
            }
        }
    }
    let Some(dir) = dir else {
        eprintln!("board_check FOLDER [--track MM] [--gap MM] [--drill MM] [--drill-max MM] [--wall MM] [--layers N] [--half-holes N] [--look MM]");
        return ExitCode::from(2);
    };
    // A gap is looked for at least as far as the limit, or a gap just under the limit could not be seen.
    if let Some(g) = rules.gap_mm {
        rules.look_mm = rules.look_mm.max(g * 1.5);
    }
    let board = match folder::read_folder(Path::new(&dir), &Limits::default()) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{dir}: {e}");
            return ExitCode::from(2);
        }
    };
    for (name, role, layer) in &board.layers {
        println!("read      {name}: {}, {} objects", role.words(), layer.objects.len());
    }
    for (name, d) in &board.drills {
        println!("read      {name}: drill file, {} holes", d.hits.len());
    }
    for name in &board.skipped {
        println!("skipped   {name}: neither Gerber nor Excellon");
    }
    let report = check(&board, &rules);
    for l in report.lines() {
        println!("{l}");
    }
    if report.may_order() { ExitCode::SUCCESS } else { ExitCode::from(3) }
}
