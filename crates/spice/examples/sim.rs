//! `sim FILE`: works a netlist out and prints its curves as CSV, one block for each analysis. Over frequency, V(out) is
//! the size and P(out) the angle in degrees.

use std::sync::atomic::AtomicBool;

fn main() {
    let file = std::env::args().nth(1).expect("usage: sim FILE");
    let text = std::fs::read_to_string(&file).expect("the file can be read");
    let beside = std::path::Path::new(&file).parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
    let found = quarter_spice::Circuit::parse(&text, &|n| std::fs::read_to_string(beside.join(n)).ok()).and_then(|c| quarter_spice::run(&c, &AtomicBool::new(false)));
    let angle = |s: &quarter_spice::Series| !s.imag.is_empty() && s.name.starts_with('V');
    match found {
        Ok(plots) => {
            for p in plots {
                println!("# {}", p.title);
                println!("{}", std::iter::once(p.axis.clone()).chain(p.series.iter().map(|s| s.name.clone())).chain(p.series.iter().filter(|s| angle(s)).map(|s| s.name.replacen('V', "P", 1))).collect::<Vec<_>>().join(","));
                for i in 0..p.x.len() {
                    let one = |s: &quarter_spice::Series| if s.imag.is_empty() { format!("{:e}", s.values[i]) } else { format!("{:e}", s.values[i].hypot(s.imag[i])) };
                    let turn = p.series.iter().filter(|s| angle(s)).map(|s| format!("{:e}", s.imag[i].atan2(s.values[i]).to_degrees()));
                    println!("{:e},{}", p.x[i], p.series.iter().map(one).chain(turn).collect::<Vec<_>>().join(","));
                }
            }
        }
        Err(f) => {
            for f in f {
                eprintln!("line {}: {}", f.line, f.message);
            }
            std::process::exit(1);
        }
    }
}
