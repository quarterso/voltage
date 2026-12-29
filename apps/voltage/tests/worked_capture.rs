//! The capture that goes with the worked example fits the example once it is fixed, and not before.

use std::sync::atomic::AtomicBool;

use quarter_schematic::Item;
use voltage::against::{self, Tolerance};
use voltage::captures_sample::put_worked;
use voltage::samples::{SAMPLES, WORKED};
use voltage::work::work;

#[test]
fn the_example_capture_is_inside_the_band_of_the_fixed_example_only() {
    let dir = std::env::temp_dir().join(format!("voltage-worked-capture-{}", std::process::id()));
    let capture = against::read_capture(&put_worked(&dir).unwrap()).unwrap();
    assert_eq!(against::untimed(&capture), None);
    let samples = &capture.channels[0].samples;
    // The band that the window starts with.
    let tol: Tolerance = against::tolerance("0.1 V, 50 us").unwrap();
    for (high_for, exit) in [("7m", 0), ("5m", 3)] {
        let mut sheet = SAMPLES.iter().find(|s| s.id == WORKED).unwrap().sheet();
        for i in &mut sheet.items {
            match i {
                Item::Part(p) if p.name() == "V1" => p.set("Value", &format!("PULSE(0 5 0 1u 1u {high_for} 10m)")),
                _ => {}
            }
        }
        let a = work(&sheet, WORKED, None, &AtomicBool::new(false));
        let plot = a.plots.iter().find(|p| p.axis_unit == "s").expect("a run in time");
        let (p, s) = a.curve(plot, "V(out)").expect("V(out)");
        let band = against::band((&capture.time, samples), (&p.x, &s.values), 0., tol);
        assert_eq!(band.exit(), exit, "High for {high_for}: {}", against::band_words(&band, tol, "V"));
    }
    std::fs::remove_dir_all(&dir).ok();
}
