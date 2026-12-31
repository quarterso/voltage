//! Margins of a loop gain whose answer is known.

use voltage::measure::margins;

#[test]
fn an_integrator_with_one_more_pole_has_its_margins() {
    // T = k / (s (1 + s/w)) seen from 1 Hz, with k = 2π 1000 and w = 2π 1000: |T| = 1 where x² (1 + x²) = 1, x = 0.786,
    // so 786 Hz, and the phase margin is 90 − atan(0.786) = 51.8 degrees.
    let f: Vec<f64> = (0..=500).map(|i| 10f64.powf(f64::from(i) / 100.)).collect();
    let db: Vec<f64> = f.iter().map(|f| { let x = f / 1000.; -20. * (x * (1. + x * x).sqrt()).log10() }).collect();
    let ph: Vec<f64> = f.iter().map(|f| -90. - (f / 1000.).atan().to_degrees()).collect();
    let m = margins(&f, &db, &ph).unwrap();
    assert!((m.crossover - 786.).abs() < 5., "{m:?}");
    assert!((m.phase_margin - 52.).abs() < 1.5, "{m:?}");
    assert!(m.gain_margin.is_none(), "{m:?}");
    // A phase that starts at 180 degrees is the loop gain with its sign turned, and is not read.
    let turned: Vec<f64> = ph.iter().map(|p| p + 270.).collect();
    assert!(margins(&f, &db, &turned).is_none());
}
