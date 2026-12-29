//! Induction: a coil of 200 turns and 1.2566e-3 m² (radius 20 mm) in a field B = 2.0 mT · sin(2π f t). The EMF is
//! −N A dB/dt, so its peak is 2π f N A B0 = 3.158 mV per hertz, and peak to peak 6.317 mV per hertz. Eight captures
//! from 100 to 800 Hz are written at test time and measured as a student's folder would be.

use voltage::bench::{read, value, What};

fn capture(f: f64) -> String {
    let peak = std::f64::consts::TAU * f * 200. * 1.2566e-3 * 2.0e-3;
    // 100 kS/s for 50 ms: five periods at the lowest frequency.
    (0..5000).fold("Time (s),EMF (V)\n".into(), |a, i| {
        let t = f64::from(i) * 1e-5;
        a + &format!("{t:e},{:e}\n", -peak * (std::f64::consts::TAU * f * t).cos())
    })
}

#[test]
fn eight_coil_captures_give_their_frequency_and_peak_to_peak() {
    let dir = std::env::temp_dir().join(format!("voltage-induction-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fs: Vec<f64> = (1..=8).map(|k| 100. * f64::from(k)).collect();
    for f in &fs {
        std::fs::write(dir.join(format!("f{f:.0}.csv")), capture(*f)).unwrap();
    }
    let b = read(&dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(b.rows.len(), 8);
    for r in &b.rows {
        let file = &b.files[r.file];
        let f: f64 = file.name.trim_start_matches('f').trim_end_matches(".csv").parse().unwrap();
        let freq = value(What::Frequency, r, file).unwrap_or_else(|e| panic!("{}: {e}", file.name));
        let pp = value(What::PeakToPeak, r, file).unwrap();
        assert!((freq - f).abs() <= 0.005 * f, "{}: {freq} Hz", file.name);
        assert!((pp - 6.317e-3 * f).abs() <= 0.01 * 6.317e-3 * f, "{}: {pp} V", file.name);
    }
}

/// The folder measured, its table written as bench writes it, and the slope of its peak to peak against frequency held
/// against 2π N A B0 (6.317 mV per hertz for B0 = 2.0 mT).
#[test]
fn the_slope_of_emf_against_frequency_is_held_against_theory() {
    let dir = std::env::temp_dir().join(format!("voltage-induction-fit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for k in 1..=8 {
        std::fs::write(dir.join(format!("f{}.csv", k * 100)), capture(100. * f64::from(k))).unwrap();
    }
    let b = read(&dir).unwrap();
    let table = dir.join("m.csv");
    std::fs::write(&table, quarter_report::book::csv(&voltage::bench_out::measurements(&b))).unwrap();
    let run = |expect: &str| {
        let o = std::process::Command::new(env!("CARGO_BIN_EXE_voltage")).args(["fit", table.to_str().unwrap(), "--x", "Frequency (Hz)", "--y", "Peak to peak", "--y-unit", "V", "--model", "line", "--expect", expect]).output().unwrap();
        (o.status.code().unwrap(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let (code, out, err) = run("slope=6.317 mV/Hz ± 5 %");
    assert_eq!(code, 0, "{out}{err}");
    // A field of 1.5 mT gives 4.74 mV per hertz, and the slope of 2.0 mT crosses it.
    let (code, out, err) = run("slope=4.738 mV/Hz ± 5 %");
    assert_eq!(code, 3, "{out}{err}");
    std::fs::remove_dir_all(&dir).ok();
}
