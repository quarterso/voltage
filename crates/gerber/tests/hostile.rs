//! Damaged and hostile files. Nothing here may panic, hang, eat memory or open a file outside its folder.

use quarter_gerber::copper::measure;
use quarter_gerber::{Board, Error, Limits, Rules, check, excellon, folder, gerber};

const GERBER: &str = "G04 #@! TF.FileFunction,Copper,L1,Top*\n%FSLAX46Y46*%\n%MOMM*%\n%AMRoundRect*\n0 comment*\n4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*\n1,1,$1+$1,$2,$3*\n20,1,$1+$1,$2,$3,$4,$5,0*%\n%ADD10C,0.2*%\n%ADD11R,1X0.5*%\n%ADD12O,1X0.5*%\n%ADD13P,1X6X30*%\n%ADD14RoundRect,0.25X-0.5X0.25X-0.5X-0.25X0.5X-0.25X0.5X0.25X0*%\nG75*\n%LPD*%\nD10*\nX0Y0D02*\nG01*\nX5000000Y0D01*\nG03*\nX5000000Y2000000I0J1000000D01*\nG01*\nD11*\nX1000000Y4000000D03*\nD12*\nX3000000Y4000000D03*\nD13*\nX5000000Y4000000D03*\nD14*\nX7000000Y4000000D03*\nG36*\nX0Y6000000D02*\nX2000000Y6000000D01*\nG02*\nX2000000Y8000000I0J1000000D01*\nG01*\nX0Y8000000D01*\nX0Y6000000D01*\nG37*\n%LPC*%\nD10*\nX1000000Y7000000D03*\nM02*\n";
const DRILL: &str = "M48\n; DRILL file {KiCad} date 2026\n; FORMAT={-:-/ absolute / metric / decimal}\n; #@! TF.FileFunction,Plated,1,2,PTH\nFMAT,2\nMETRIC\nT1C0.300\nT2C0.800\n%\nG90\nG05\nT1\nX1.5Y2.25\nX-3.0Y0.0\nT2\nX10.0Y10.0\nX1.0Y1.0G85X4.0Y1.0\nG00X10.0Y10.0\nM15\nG01X12.0Y10.0\nM16\nT0\nM30\n";

/// Reads bytes as both formats and runs every check on what came out. The test is that it comes back.
fn through(data: &[u8], lim: &Limits) {
    if let Ok(l) = gerber::read(data, lim) {
        let m = measure(&l, 0.5);
        assert!(m.gap.smallest_mm.is_none_or(|g| g > 0.0 && g.is_finite()));
        assert!(m.smallest_track_mm.is_none_or(|t| t > 0.0 && t.is_finite()));
    }
    let _ = excellon::read(data, lim);
    let mut b = Board { limits: lim.clone(), ..Board::default() };
    b.add("a-Edge_Cuts.gbr", data);
    b.add("a.gtl", data);
    b.add("a.drl", data);
    let r = check(&b, &Rules { track_mm: Some(0.1), gap_mm: Some(0.1), drill_mm: Some(0.2), hole_wall_mm: Some(0.2), ..Rules::default() });
    let _ = r.lines();
}

#[test]
fn the_good_files_read() {
    let l = gerber::read(GERBER.as_bytes(), &Limits::default()).unwrap();
    assert_eq!((l.apertures.len(), l.arcs, l.ended), (5, 2, true));
    assert!(l.notes.is_empty(), "{:?}", l.notes);
    let d = excellon::read(DRILL.as_bytes(), &Limits::default()).unwrap();
    assert_eq!((d.tools.len(), d.hits.len(), d.plated, d.ended), (2, 5, Some(true), true));
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn cut_off_at_every_byte() {
    let lim = Limits::default();
    for text in [GERBER, DRILL] {
        for n in 0..=text.len() {
            through(&text.as_bytes()[..n], &lim);
        }
    }
}

#[test]
fn bytes_changed_at_random() {
    // The same changes every run: a small generator with a fixed start (xorshift64).
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let lim = Limits { objects: 20_000, points: 50_000, ..Limits::default() };
    let spice: &[&[u8]] = &[b"%", b"*", b"$", b"-", b"999999999999999", b"X", b"D01*", b"G36*", b"G37*", b"G02*", b"I", b"J", b"\xff\xfe", b"\0", b"(", b")", b"/0", b".", b"%AM", b"%AD", b"D10", b"G85", b"T", b"C", b"\n", b"M15\n", b"G74*", b"%SR", b"%LPC*%", b"1e308", b"nan", b"inf", "\u{e9}".as_bytes()];
    for round in 0..6000 {
        let mut data = if round % 3 == 2 { DRILL.as_bytes().to_vec() } else { GERBER.as_bytes().to_vec() };
        for _ in 0..1 + next() % 6 {
            let at = (next() % (data.len() as u64 + 1)) as usize;
            match next() % 5 {
                0 if at < data.len() => data[at] = next() as u8,
                1 if at < data.len() => {
                    data.remove(at);
                }
                2 => {
                    let piece = spice[(next() % spice.len() as u64) as usize];
                    data.splice(at..at, piece.iter().copied());
                }
                3 => {
                    let end = (at + (next() % 40) as usize).min(data.len());
                    let piece: Vec<u8> = data[at..end].to_vec();
                    data.splice(at..at, piece);
                }
                _ => data.truncate(at.max(1)),
            }
        }
        through(&data, &lim);
    }
}

#[test]
fn limits_are_kept() {
    let head = "%FSLAX46Y46*%%MOMM*%%ADD10C,0.2*%D10*";
    // More bytes than allowed.
    let lim = Limits { bytes: 100, ..Limits::default() };
    assert!(matches!(gerber::read(&[b'*'; 101], &lim), Err(Error::TooBig { bytes: 101, limit: 100 })));
    assert!(matches!(excellon::read(&[b'\n'; 101], &lim), Err(Error::TooBig { .. })));
    // More objects than allowed: 11 flashes with a limit of 10.
    let lim = Limits { objects: 10, ..Limits::default() };
    let many = format!("{head}{}M02*", "X1Y1D03*".repeat(11));
    assert!(matches!(gerber::read(many.as_bytes(), &lim), Err(Error::TooMany("objects"))));
    // One arc is many lines, and they count.
    let arc = format!("{head}G75*X5000000Y0D02*G03*X5000000Y0I-5000000J0D01*M02*");
    assert!(matches!(gerber::read(arc.as_bytes(), &lim), Err(Error::TooMany("objects"))));
    assert!(matches!(excellon::read(format!("M48\nMETRIC\nT1C0.3\n%\nT1\n{}M30\n", "X1.0Y1.0\n".repeat(11)).as_bytes(), &lim), Err(Error::TooMany("holes"))));
    // More apertures, more tools, more region points.
    let lim = Limits { apertures: 2, points: 5, ..Limits::default() };
    assert!(matches!(gerber::read(b"%FSLAX46Y46*%%MOMM*%%ADD10C,1*%%ADD11C,1*%%ADD12C,1*%", &lim), Err(Error::TooMany("apertures"))));
    assert!(matches!(excellon::read(b"M48\nMETRIC\nT1C1.0\nT2C1.0\nT3C1.0\n%\n", &lim), Err(Error::TooMany("tools"))));
    let region = format!("{head}G36*X0Y0D02*{}G37*M02*", "X5Y5D01*X9Y0D01*".repeat(4));
    assert!(matches!(gerber::read(region.as_bytes(), &lim), Err(Error::TooMany("points in regions"))));
}

#[test]
fn numbers_out_of_all_reason() {
    let lim = Limits::default();
    // Eleven metres from zero.
    assert_eq!(gerber::read(b"%FSLAX46Y46*%%MOMM*%%ADD10C,0.2*%D10*X11000000000Y0D03*M02*", &lim).err(), Some(Error::TooFar));
    assert_eq!(excellon::read(b"M48\nMETRIC\nT1C0.3\n%\nT1\nX11000.0Y0\nM30\n", &lim).err(), Some(Error::TooFar));
    // Coordinates before the format or the unit.
    assert_eq!(gerber::read(b"%MOMM*%X1Y1D02*", &lim).err(), Some(Error::NoFormat));
    assert_eq!(gerber::read(b"%FSLAX46Y46*%X1Y1D02*", &lim).err(), Some(Error::NoUnit));
    assert_eq!(gerber::read(b"%FSLAX46Y46*%%ADD10C,1*%", &lim).err(), Some(Error::NoUnit));
    // Counting from the last point is refused, not guessed.
    assert!(matches!(gerber::read(b"%FSLIX46Y46*%%MOMM*%", &lim), Err(Error::NotDone(_))));
    assert!(matches!(gerber::read(b"%FSLAX46Y46*%%MOMM*%G91*", &lim), Err(Error::NotDone(_))));
    assert!(matches!(excellon::read(b"M48\nMETRIC\nICI,ON\n%\n", &lim), Err(Error::NotDone(_))));
    // A number of a hundred digits, an exponent, a tool without sense: said and passed over.
    let l = gerber::read(format!("%FSLAX46Y46*%%MOMM*%%ADD10C,1e9*%%ADD11C,{}*%%ADD12C,-1*%%ADD13C,nan*%D10*X{}Y0D03*M02*", "9".repeat(100), "9".repeat(100)).as_bytes(), &lim).unwrap();
    assert!(l.apertures.is_empty());
    assert!(l.notes.iter().any(|n| n.not_read));
    let d = excellon::read(b"M48\nMETRIC\nT1C1e9\nT2Cnan\nT3C-1.0\nT4C99999999.0\nT99999999999C1.0\n%\nT1\nX1e5Y2\nM30\n", &lim).unwrap();
    assert!(d.tools.is_empty() && d.hits.is_empty(), "{d:?}");
    // Brackets a thousand deep in a macro do not go a thousand calls deep.
    let deep = format!("%FSLAX46Y46*%%MOMM*%%AMD*1,1,{}1{},0,0*%%ADD10D*%D10*X0Y0D03*M02*", "(".repeat(1000), ")".repeat(1000));
    let l = gerber::read(deep.as_bytes(), &lim).unwrap();
    assert!(matches!(&l.apertures[&10], gerber::Aperture::Macro { exact: false, parts, .. } if parts.is_empty()));
    // An outline macro that claims more points than it has.
    let l = gerber::read(b"%FSLAX46Y46*%%MOMM*%%AMOUT*4,1,4000,0,0,1,1,0*%%ADD10OUT*%D10*X0Y0D03*M02*", &lim).unwrap();
    assert!(matches!(&l.apertures[&10], gerber::Aperture::Macro { exact: false, parts, .. } if parts.is_empty()));
}

#[test]
fn not_these_formats() {
    let lim = Limits::default();
    for data in [&b""[..], b"hello", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", b"<html><body>*</body></html>", b"{\"a\": 1}", b"%%%%%%", b"*****"] {
        assert_eq!(gerber::read(data, &lim).err(), Some(Error::NotThis), "{data:?}");
        assert_eq!(excellon::read(data, &lim).err(), Some(Error::NotThis), "{data:?}");
        let mut b = Board::default();
        b.add("x.bin", data);
        assert_eq!((b.layers.len(), b.drills.len(), b.skipped.len()), (0, 0, 1));
    }
}

#[test]
fn a_dense_layer_ends_with_the_right_number_or_none() {
    // A thousand lines of 50 mm, 0.06 mm apart and 0.01 mm wide: 0.05 mm between each two. The search has a work
    // limit. Inside it the answer is 0.05; past it there is no answer, and never a wrong one.
    let mut body = String::from("%ADD10C,0.01*%D10*");
    for i in 0..1000 {
        let at = 60_000 * i;
        body.push_str(&format!("X0Y{at}D02*X50000000Y{at}D01*"));
    }
    let l = gerber::read(format!("%FSLAX46Y46*%%MOMM*%{body}M02*").as_bytes(), &Limits::default()).unwrap();
    let m = measure(&l, 0.5);
    if m.gap.complete {
        assert!((m.gap.smallest_mm.unwrap() - 0.05).abs() < 1e-9, "{:?}", m.gap);
    } else {
        assert_eq!(m.gap.smallest_mm, None);
    }
}

#[test]
fn a_folder_is_read_and_nothing_outside_it() {
    let base = std::env::temp_dir().join(format!("quarter-gerber-{}", std::process::id()));
    let (dir, outside) = (base.join("board"), base.join("outside"));
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let copper = b"%FSLAX46Y46*%%MOMM*%%ADD10C,0.2*%D10*X0Y0D02*X5000000Y0D01*M02*";
    std::fs::write(dir.join("b.gtl"), copper).unwrap();
    std::fs::write(dir.join("b.drl"), b"M48\nMETRIC\nT1C0.3\n%\nT1\nX1.0Y1.0\nM30\n").unwrap();
    std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
    std::fs::write(dir.join(".hidden.gbl"), copper).unwrap();
    // A file in a folder inside, a file outside, and a link to it: none of them is a file of this board.
    std::fs::write(dir.join("inner").join("deep.gbl"), copper).unwrap();
    std::fs::write(outside.join("secret.gbl"), copper).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.join("secret.gbl"), dir.join("link.gbl")).unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("linkdir")).unwrap();
    }
    // An include names the file outside. It is said, and never opened.
    std::fs::write(dir.join("b.gbs"), b"%FSLAX46Y46*%%MOMM*%%IF../outside/secret.gbl*%%ADD10C,0.2*%D10*X0Y0D03*M02*").unwrap();

    let board = folder::read_folder(&dir, &Limits::default()).unwrap();
    let names: Vec<&str> = board.layers.iter().map(|l| l.0.as_str()).collect();
    assert_eq!(names, vec!["b.gbs", "b.gtl"]);
    assert_eq!(board.drills.len(), 1);
    assert_eq!(board.skipped, vec!["notes.txt".to_string()]);
    assert!(board.layers[0].2.notes.iter().any(|n| n.not_read && n.text.contains("never followed")));
    assert_eq!(board.layers[0].2.objects.len(), 1);

    // A file over the limit is named and not read; too many files refuse the folder.
    let small = Limits { bytes: 40, ..Limits::default() };
    let board = folder::read_folder(&dir, &small).unwrap();
    assert!(board.layers.is_empty());
    assert!(board.unread.iter().any(|(n, e)| n == "b.gtl" && matches!(e, Error::TooBig { .. })));
    assert!(!check(&board, &Rules::default()).may_order());
    assert!(matches!(folder::read_folder(&dir, &Limits { files: 2, ..Limits::default() }), Err(Error::TooMany(_))));
    assert!(matches!(folder::read_folder(&base.join("nowhere"), &Limits::default()), Err(Error::Disk(_))));
    std::fs::remove_dir_all(&base).unwrap();
}
