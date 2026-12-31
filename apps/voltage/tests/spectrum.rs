//! The spectrum of made waveforms whose answer is known.

use std::f64::consts::PI;

use voltage::spectrum::of;

#[test]
fn a_sine_with_a_third_harmonic_has_its_lines_and_its_thd() {
    // 1 V peak at 1 kHz and 0.1 V at 3 kHz on 2 V DC, 20 periods. By hand: 0.7071 V and 0.0707 V RMS, THD 10 %.
    let t: Vec<f64> = (0..=4000).map(|i| f64::from(i) * 5e-6).collect();
    let y: Vec<f64> = t.iter().map(|t| 2. + (2. * PI * 1000. * t).sin() + 0.1 * (2. * PI * 3000. * t).sin()).collect();
    let s = of(&t, &y, 0., 1.).unwrap();
    assert!((s.dc - 2.).abs() < 0.01, "{}", s.dc);
    assert!((s.bin - 50.).abs() < 1e-6, "{}", s.bin);
    assert!((s.peaks[0].hz - 1000.).abs() < 5. && (s.peaks[0].rms - 0.7071).abs() < 0.004, "{:?}", s.peaks);
    assert!((s.peaks[1].hz - 3000.).abs() < 5. && (s.peaks[1].rms - 0.0707).abs() < 0.001, "{:?}", s.peaks);
    let thd = s.thd.clone().unwrap();
    assert!((thd - 10.).abs() < 0.2, "{thd}");
    assert!(s.rows("V").iter().any(|r| r.0 == "THD"));
}

#[test]
fn too_little_is_refused_with_its_reason() {
    assert!(of(&[0., 1.], &[0., 1.], 0., 1.).is_err());
    let t: Vec<f64> = (0..100).map(f64::from).collect();
    let mut y = t.clone();
    y[50] = f64::NAN;
    assert!(of(&t, &y, 0., 99.).is_err());
    // Two periods are too few for a THD.
    let y: Vec<f64> = t.iter().map(|t| (2. * PI * t / 50.).sin()).collect();
    assert!(of(&t, &y, 0., 99.).unwrap().thd.is_err());
}
