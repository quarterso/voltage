//! Captures that oscilloscopes wrote themselves. The files are not ours, so they are not here: SCOPE_FILES names a folder
//! with them, and `tools/check/scopes.py` says which ones, gets them, and holds the numbers against the instruments' own
//! binary files.
//!
//! SCOPE_FILES=folder cargo test -p voltage --test scopes -- --ignored --nocapture

use std::path::Path;

use voltage::{csv, scope};

#[test]
#[ignore = "needs SCOPE_FILES, see tools/check/scopes.py"]
fn captures_of_real_scopes() {
    let folder = std::env::var("SCOPE_FILES").expect("SCOPE_FILES names a folder with captures");
    let mut files: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "csv")).collect();
    files.sort();
    assert!(!files.is_empty());
    for f in files {
        let c = csv::read_file(Path::new(&f)).and_then(|r| scope::read(&r, None).map_err(|e| e.message)).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        assert!(c.time.windows(2).all(|w| w[1] > w[0]), "{}: time goes back", f.display());
        assert_eq!(c.time_unit.as_deref(), Some("s"), "{}", f.display());
        let n = c.time.len();
        println!("{}\t{n}\t{:e}\t{:e}", f.file_name().unwrap().to_string_lossy(), c.time[0], (c.time[n - 1] - c.time[0]) / (n - 1) as f64);
        for ch in &c.channels {
            let s = scope::stats(&ch.samples);
            println!("\t{}\t{}\t{:e}\t{:e}\t{:e}\t{:e}", ch.name, ch.unit.as_deref().unwrap_or("?"), s.min, s.max, s.mean, s.rms);
        }
    }
}
