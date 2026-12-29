//! The page and the workbook of Voltage say what was not checked, at the top, with the reasons.

use voltage::bench::{bench, limits};
use voltage::{bench_out, proof};

/// The time only in the head, as a DHO800 was posted.
const DHO: &str = "CH1V,t0 =-5.0e-04, tInc = 2.0e-06,\n1,,\n2,,\n3,,\n";
const PICO: &str = "Time,Channel A\n(ms),(V)\n\n0,1\n1,2\n2,3\n";

#[test]
fn the_page_says_what_was_not_checked_and_which_readers_of_its_files_no_real_file_has_proven() {
    let dir = std::env::temp_dir().join(format!("voltage-not-checked-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // No unit in the file, so a limit in volts cannot be held.
    std::fs::write(dir.join("a.csv"), "Time (s),CH 1\n0,1\n1,2\n2,3\n").unwrap();
    std::fs::write(dir.join("dho.csv"), DHO).unwrap();
    std::fs::write(dir.join("pico.csv"), PICO).unwrap();
    let b = bench(&dir, limits("* max <= 5 V\n").unwrap()).unwrap();
    let r = bench_out::report(&b, "");
    let page = quarter_report::page::page(&r);
    let at = page.find("<h2>Not checked</h2>").expect("the section stands on the page");
    assert!(at < page.find("<h2>Limits</h2>").unwrap_or(usize::MAX));
    assert!(page[at..].contains("Rigol DHO800") && page[at..].contains("PicoScope"), "{page}");
    assert!(r.not_checked().iter().any(|o| o.kind == "Limit"), "{:?}", r.not_checked());
    std::fs::remove_dir_all(&dir).ok();
}

/// The readers that the page names: the titles only.
fn named(files: &[(&str, Vec<u8>)]) -> Vec<String> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("voltage-readers-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    files.iter().for_each(|(name, bytes)| std::fs::write(dir.join(name), bytes).unwrap());
    let b = bench(&dir, limits("").unwrap()).unwrap();
    let r = bench_out::report(&b, "");
    let page = quarter_report::page::page(&r);
    assert_eq!(page.contains("Readers not proven on real files"), !r.unproven.is_empty(), "{page}");
    std::fs::remove_dir_all(&dir).ok();
    r.unproven.into_iter().map(|u| u.0).collect()
}

/// The page of a plain CSV listed Rigol, Tektronix, Keysight and PicoScope files, which had no part in it.
#[test]
fn a_page_names_only_the_unproven_readers_that_its_files_went_through() {
    let square: Vec<f32> = (0..200u16).map(|i| if i % 50 < 25 { 0. } else { 3.3 }).collect();
    let bin = |f| voltage::binwave::write(f, 1e-6, 0., &[("CH1", &square)]);
    let raw: Vec<i32> = (0..200).map(|i| if i % 50 < 25 { -100 } else { 100 }).collect();
    let isf = voltage::isf::write("CH1", 1e-6, 0., 1e-3, 0., 0., 2, true, &raw);
    // Plain tables: with a unit in the head, with a unit row, with the settings of a Tektronix beside the data, and cut at semicolons.
    for plain in ["Time (s),CH 1 (V)\n0,1\n1,2\n2,3\n", "x-axis,1\nsecond,Volt\n0,1\n1,2\n2,3\n", "Time (s);Channel 1 (V)\n0;1\n1;2\n2;3\n"] {
        assert!(named(&[("a.csv", plain.into())]).is_empty(), "{plain}");
    }
    assert_eq!(named(&[("a.csv", DHO.into())]), ["Rigol DHO800 and DHO900 files"]);
    assert_eq!(named(&[("a.csv", PICO.into())]), ["PicoScope files"]);
    assert_eq!(named(&[("a.csv", "Time;Channel A;Channel B\n(us);(mV);(V)\n\n0,5;1;1\n1,5;2;1\n2,5;3;1\n".into())]), ["PicoScope files"]);
    assert_eq!(named(&[("a.csv", "Time,Supply\n(ms),(V)\n\n0,1\n1,2\n2,3\n".into())]), ["PicoScope files"], "a channel that was given a name");
    assert_eq!(named(&[("a.bin", bin(voltage::binwave::Flavor::Rigol))]), ["Rigol .bin files"]);
    assert_eq!(named(&[("a.bin", bin(voltage::binwave::Flavor::Keysight))]), ["Keysight .bin files"]);
    // Each once, however many there are of it, and nothing of a file that was not read.
    assert_eq!(named(&[("a.isf", isf.clone()), ("b.isf", isf), ("c.csv", DHO.into()), ("d.csv", b"Time (s),CH 1 (V)\n0,1\n1,2\n2,3\n".to_vec())]), ["Tektronix .isf files", "Rigol DHO800 and DHO900 files"]);
    assert!(named(&[("a.bin", b"RG01 nothing of it".to_vec())]).is_empty(), "it was not read, and the page says so");
}

/// Whatever is read by the layout of a DHO is called one, also where the head is written a little otherwise.
#[test]
fn a_time_in_the_head_is_always_named() {
    for head in ["CH1V,t0 =-5.0e-04, tInc = 2.0e-06,", "CH1V,CH2V,T0=0,TINC=1e-6", "\u{feff}CH1V,\"t0 = 0\",\"tInc = 1e-6\""] {
        let text = format!("{head}\n1,2\n2,3\n3,4\n");
        assert_eq!(proof::unproven("a.csv", text.as_bytes()).map(|u| u.0).as_deref(), Some("Rigol DHO800 and DHO900 files"), "{head}");
    }
}
