//! A reading of a folder of captures that is stopped, and the sums that say whether a folder is still the one that was read.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use quarter_report::door::STOPPED;
use voltage::bench::{prints, prints_on_disk, read, read_with};

fn folder(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("voltage-stopped-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("photos")).unwrap();
    for (name, top) in [("a.csv", 3.3), ("b.csv", 3.2), ("c.csv", 3.1)] {
        let rows: String = (0..200).map(|k| format!("{:.6},{:.3}\n", f64::from(k) * 1e-6, top + f64::from(k % 5) * 0.01)).collect();
        std::fs::write(d.join(name), format!("Time (s),CH1 (V)\n{rows}")).unwrap();
    }
    std::fs::write(d.join("note.md"), "bench 3").unwrap();
    d
}

/// Stopped after the first file: no reading comes back, and not one of the first file alone.
#[test]
fn a_stopped_reading_is_no_reading() {
    let d = folder("stop");
    let stop = AtomicBool::new(false);
    let far = Cell::new((0, 0));
    let out = read_with(&d, &stop, &|n, of| { far.set((n, of)); stop.store(true, Ordering::Relaxed); });
    assert_eq!(out.unwrap_err(), STOPPED);
    assert!(far.get().0 > 0 && far.get().0 < far.get().1, "{:?}", far.get());
    assert_eq!(prints_on_disk(&d, &stop, &|_, _| {}).unwrap_err(), STOPPED);
    let whole = read_with(&d, &AtomicBool::new(false), &|_, _| {}).unwrap();
    assert_eq!((whole.files.len(), whole.rows.len(), prints(&whole)), (3, 3, prints(&read(&d).unwrap())), "one that is not stopped is the same reading");
    std::fs::remove_dir_all(d).unwrap();
}

/// Every way in which a folder can become another one shows in its sums, also with the same size and the same name.
#[test]
fn the_sums_of_a_folder_show_every_change() {
    let d = folder("sums");
    let never = AtomicBool::new(false);
    let now = || prints_on_disk(&d, &never, &|_, _| {}).unwrap();
    let was = prints(&read(&d).unwrap());
    assert_eq!(now(), was);
    // What Voltage itself writes beside the captures is no change.
    for own in ["limits.txt", "setup.txt", "measured.quarter.txt"] {
        std::fs::write(d.join(own), "").unwrap();
    }
    assert_eq!(now(), was);
    let a = std::fs::read_to_string(d.join("a.csv")).unwrap();
    std::fs::write(d.join("a.csv"), a.replacen("3.300", "9.300", 1)).unwrap();
    assert_ne!(now(), was, "one digit, the same length");
    std::fs::write(d.join("a.csv"), &a).unwrap();
    assert_eq!(now(), was, "put back");
    std::fs::copy(d.join("b.csv"), d.join("d.csv")).unwrap();
    assert_ne!(now(), was, "a new capture");
    std::fs::remove_file(d.join("d.csv")).unwrap();
    std::fs::remove_file(d.join("c.csv")).unwrap();
    assert_ne!(now(), was, "one that went");
    std::fs::remove_dir_all(d).unwrap();
}
