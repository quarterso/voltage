//! What a second reader found: each test failed, or took minutes and gigabytes, before the fix beside it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use quarter_gerber::copper::measure;
use quarter_gerber::{Board, Error, Limits, Role, Rules, Side, check, excellon, gerber};

const HEAD: &str = "%FSLAX46Y46*%%MOMM*%";

fn read(body: &str) -> gerber::Layer {
    gerber::read(format!("{HEAD}{body}M02*").as_bytes(), &Limits::default()).unwrap()
}

fn rectangle(x: i64, w: i64, h: i64) -> String {
    let (x0, x1, y1) = (x * 1_000_000, (x + w) * 1_000_000, h * 1_000_000);
    format!("X{x0}Y0D02*X{x1}Y0D01*X{x1}Y{y1}D01*X{x0}Y{y1}D01*X{x0}Y0D01*")
}

#[test]
fn a_size_exactly_on_the_limit_is_allowed() {
    // 6 mil is 0.006 * 25.4 = 0.1524 mm. Lines 12 mil apart leave 12 - 6 = 6 mil. Binary fractions put both a
    // hair under 0.1524, and that hair is not a reason to stop an order.
    let mut body = String::from("%FSLAX26Y26*%%MOIN*%%ADD10C,0.006*%D10*");
    for i in 0..40 {
        body.push_str(&format!("X0Y{0}D02*X1000000Y{0}D01*", 12_000 * i));
    }
    let mut b = Board::default();
    b.add("a.gtl", format!("{body}M02*").as_bytes());
    let on = check(&b, &Rules { track_mm: Some(0.1524), gap_mm: Some(0.1524), ..Rules::default() });
    assert!(on.of("track-narrow").is_empty() && on.of("gap-narrow").is_empty(), "{:?}", on.findings);
    // A tenth of a micrometre more is asked for: both are too narrow.
    let over = check(&b, &Rules { track_mm: Some(0.1525), gap_mm: Some(0.1525), ..Rules::default() });
    assert_eq!((over.of("track-narrow").len(), over.of("gap-narrow").len()), (1, 1));
}

#[test]
fn drill_codes_that_are_no_holes_make_no_holes() {
    // M02X..Y.. repeats a pattern at an offset, G93X..Y.. moves zero, G84 cuts a circle. The numbers beside them
    // are no place of a hole, and what they would do is said to be left out.
    for line in ["M02X5.0Y0.0", "G93X5.0Y5.0", "X5.0Y5.0G84X2.0", "X5.0Y5.0R3"] {
        let d = excellon::read(format!("M48\nMETRIC\nT1C0.3\n%\nT1\nX1.0Y1.0\n{line}\nM30\n").as_bytes(), &Limits::default()).unwrap();
        assert_eq!(d.hits.len(), 1, "{line}: {:?}", d.hits);
        assert!(d.notes.iter().any(|n| n.not_read), "{line}");
    }
}

#[test]
fn a_drill_file_with_both_kinds_of_holes_is_neither() {
    let d = excellon::read(b"M48\n;TYPE=PLATED\nMETRIC\nT1C0.3\n;TYPE=NON_PLATED\nT2C3.0\n%\nT1\nX1.0Y1.0\nT2\nX9.0Y9.0\nM30\n", &Limits::default()).unwrap();
    assert_eq!(d.plated, None);
    assert_eq!(d.tool_plated, BTreeMap::from([(1, true), (2, false)]));
}

/// The file that KiCad writes when plated and unplated holes go into one: a via of 0.3 mm, half holes of 0.9 mm, a hole of
/// 3.2 mm for a screw, and small holes of 0.5 mm that are not plated.
fn merged(body: &str) -> String {
    let tool = |of: &str, n: u32, mm: &str| format!("; #@! TA.AperFunction,{of}\nT{n}C{mm}\n");
    let tools = [tool("Plated,PTH,ViaDrill", 1, "0.300"), tool("Plated,PTH,ComponentDrill", 2, "0.900"), tool("NonPlated,NPTH,ComponentDrill", 3, "3.200"), tool("NonPlated,NPTH,ComponentDrill", 4, "0.500")].concat();
    format!("M48\n; #@! TF.FileFunction,MixedPlating,1,2\nFMAT,2\nMETRIC\n{tools}%\nG90\nG05\n{body}M30\n")
}

#[test]
fn plated_or_not_is_known_for_each_tool_of_a_merged_file() {
    let d = excellon::read(merged("T1\nX5.0Y5.0\n").as_bytes(), &Limits::default()).unwrap();
    assert!(d.notes.is_empty() && d.plated.is_none(), "{d:?}");
    assert_eq!(d.tool_plated, BTreeMap::from([(1, true), (2, true), (3, false), (4, false)]));
    // On a board of 10 mm two half holes of 0.9 mm lie on the right edge, and the hole for the screw in the middle.
    let on = |body: &str, half_holes: Option<usize>| {
        let mut b = Board::default();
        b.add("a.gko", format!("{HEAD}%ADD10C,0.1*%D10*{}M02*", rectangle(0, 10, 10)).as_bytes());
        b.add("a.drl", merged(body).as_bytes());
        check(&b, &Rules { half_holes, ..Rules::default() })
    };
    let r = on("T2\nX10.0Y2.0\nX10.0Y8.0\nT3\nX5.0Y5.0\n", Some(2));
    assert!((r.holes.half, r.holes.over_edge) == (2, 0) && r.of("half-holes-count").is_empty(), "{r:?}");
    assert_eq!(r.holes.tools.iter().map(|t| (t.number, t.plated)).collect::<Vec<_>>(), [(2, Some(true)), (3, Some(false))]);
    // The hole for the screw on the edge is no half hole.
    let r = on("T3\nX10.0Y5.0\n", Some(1));
    assert_eq!((r.holes.half, r.holes.over_edge), (0, 1));
    // Three small holes 0.75 mm apart on the edge: a question when they are not plated, and a stop when they are.
    let row = "X10.0Y3.0\nX10.0Y3.75\nX10.0Y4.5\n";
    let bare = on(&format!("T4\n{row}"), None);
    assert!(bare.of("holes-row-at-edge").len() == 1 && bare.of("holes-over-edge").is_empty(), "{bare:?}");
    let vias = on(&format!("T1\n{row}"), None);
    assert!(vias.of("holes-row-at-edge").is_empty() && vias.of("holes-over-edge")[0].text.contains("--half-holes"), "{vias:?}");
}

#[test]
fn plated_or_not_is_open_where_the_file_does_not_say_it() {
    let of = |text: &str| {
        let d = excellon::read(text.as_bytes(), &Limits::default()).unwrap();
        (d.plated, d.tool_plated.into_iter().collect::<Vec<_>>())
    };
    let end = "%\nT1\nX1.0Y1.0\nT2\nX9.0Y9.0\nM30\n";
    // Both kinds, and no tool says which. Then one tool that says it, before and after one that does not.
    assert_eq!(of(&format!("M48\n; #@! TF.FileFunction,MixedPlating,1,2\nMETRIC\nT1C0.3\nT2C3.0\n{end}")), (None, vec![]));
    assert_eq!(of(&format!("M48\nMETRIC\nT1C0.3\n; #@! TA.AperFunction,NonPlated,NPTH,ComponentDrill\nT2C3.0\n{end}")), (None, vec![(2, false)]));
    assert_eq!(of(&format!("M48\nMETRIC\n; #@! TA.AperFunction,NonPlated,NPTH,ComponentDrill\nT1C0.3\n; #@! TD\nT2C3.0\n{end}")), (None, vec![(1, false)]));
    // One word before all tools is of all of them.
    assert_eq!(of(&format!("M48\n;TYPE=NON_PLATED\nMETRIC\nT1C0.3\nT2C3.0\n{end}")), (Some(false), vec![(1, false), (2, false)]));
    assert_eq!(of(&format!("M48\n;TYPE=PLATED\nMETRIC\nT1C0.3\n;TYPE=NON_PLATED\nT1C0.3\nT2C3.0\n{end}")), (None, vec![(2, false)]));
    // Free text with a line for each tool, and with one word alone.
    assert_eq!(of(&format!("M48\nMETRIC\n;T1 PLATED MILS\n;T2 NON_PLATED MILS\nT1C0.3\nT2C3.0\n{end}")), (None, vec![]));
    assert_eq!(of(&format!("M48\nMETRIC\n; NPTH\nT1C0.3\nT2C3.0\n{end}")), (Some(false), vec![(1, false), (2, false)]));
    // The header calls both plated, and the body says otherwise of some holes.
    assert_eq!(of("M48\n;TYPE=PLATED\nMETRIC\nT1C0.3\nT2C3.0\n%\nT1\nX1.0Y1.0\n;TYPE=NON_PLATED\nT2\nX9.0Y9.0\nM30\n"), (None, vec![]));
}

#[test]
fn a_tool_on_the_line_of_a_hole_drills_it() {
    let read = |body: &str| excellon::read(format!("M48\nMETRIC\nT1C0.3 ; MANY VIAS X\nT2C0.8\n%\n{body}M30\n").as_bytes(), &Limits::default()).unwrap();
    let hits = |body: &str| read(body).hits.iter().map(|h| (h.tool, h.at.x, h.at.y)).collect::<Vec<_>>();
    // Tool 1, then tool 2 before its hole, then tool 1 behind its hole, and it stays.
    let body = "T1\nX1.0Y1.0\nT02X5.0Y5.0\nX10.0Y10.0T01\nX6.0Y7.0\n";
    assert_eq!(hits(body), [(1, 1.0, 1.0), (2, 5.0, 5.0), (1, 10.0, 10.0), (1, 6.0, 7.0)]);
    assert!(read(body).notes.is_empty() && read(body).ended, "{:?}", read(body).notes);
    // A slot, and a tool with a word that moves nothing.
    let d = read("T2X1.0Y1.0G85X4.0Y1.0\nT1M06\nX2.0Y2.0\n");
    assert!(d.notes.is_empty() && d.hits.len() == 2 && d.hits[0].to.is_some_and(|to| to.x == 4.0) && (d.hits[0].tool, d.hits[1].tool) == (2, 1), "{d:?}");
    // No tool, a tool without a number, and a tool that is defined beside its hole: left out, and said.
    for odd in ["T1\nT0X5.0Y5.0\n", "T1\nX5.0Y5.0T\n", "T3C1.0X5.0Y5.0\n"] {
        let d = read(odd);
        assert!(d.hits.is_empty() && d.notes.iter().any(|n| n.not_read), "{odd}: {d:?}");
    }
}

#[test]
fn copper_that_is_past_the_edge_limit_is_not_called_inside() {
    // 1201 flashes with 5000 corners each are 6 005 000 edges, and 6 000 000 are kept. The track 1 m beside the board comes
    // after them, so the box around the copper does not have it.
    let mut b = Board::default();
    b.add("a.gko", format!("{HEAD}%ADD10C,0.1*%D10*{}M02*", rectangle(0, 50, 50)).as_bytes());
    let track = "%ADD11C,0.2*%D11*X1000000000Y0D02*X1001000000Y0D01*";
    b.add("a.gtl", format!("{HEAD}{}%ADD10H*%D10*{}{track}M02*", heavy(1, 5000), "X25000000Y25000000D03*".repeat(1201)).as_bytes());
    b.add("a.gbl", format!("{HEAD}{track}M02*").as_bytes());
    let r = check(&b, &Rules::default());
    let files = |code: &str| r.of(code).iter().map(|f| f.file.clone()).collect::<Vec<_>>();
    assert_eq!((files("copper-not-whole"), files("copper-outside")), (vec!["a.gtl".to_string()], vec!["a.gbl".to_string()]));
    assert!(!r.copper[0].2.whole && r.copper[1].2.whole);
}

#[test]
fn a_macro_piece_that_cannot_be_read_is_said() {
    // The second piece lies 1 m away and has a code that no macro has, so the box around the copper is too small.
    let l = read("%AMQ*1,1,1,0,0*99,1,1,1000,0*%%ADD10Q*%D10*X0Y0D03*");
    assert!(l.notes.iter().any(|n| n.not_read && n.text.contains("macro")), "{:?}", l.notes);
    // A piece that clears takes copper away, and nothing is missing from the box.
    assert!(read("%AMQ*1,1,1,0,0*1,0,0.5,0,0*%%ADD10Q*%D10*X0Y0D03*").notes.is_empty());
}

/// How many numbers each piece has is in the Gerber Layer Format Specification, "Aperture Macro": a piece that is cut short
/// was read with zeros in place of what is missing, and a line from 0, 0 to 0, 0 is no copper at all.
#[test]
fn a_macro_piece_with_a_number_too_few_or_too_many_is_not_read() {
    let of = |piece: &str| read(&format!("%AMQ*1,1,1,0,0*{piece}*%%ADD10Q*%D10*X0Y0D03*"));
    let odd = [
        "20,1,0.2,0,0", "21,1,0.5", "21,1,0.5,0.5", "22,1,0.5,0.5,0,0", "1,1,0.5", "4,1,3,0,0,1,0,1,1,0,0", "4,1,3,0,0,1,0,1,1,5,5,0", "5,1,8,0,0,1", "7,0,0,1,0.8,0.2",
        "6,0,0,1,0.1,0.1,2,0.1,1", "1.5,1,0.5,0,0", "99,0,1,1", "21,1,-1,1,0,0,0", "1,2,0.5,0,0", "21,1,0,5,0,5,0,0,0",
    ];
    for piece in odd {
        let l = of(piece);
        assert!(l.notes.iter().any(|n| n.not_read && n.text.contains("a piece that cannot be read")), "{piece}: {:?}", l.notes);
        assert!(!measure(&l, 0.5).gap.exact, "{piece}");
    }
    // Each kind of piece whole, and one that clears.
    for piece in ["20,1,0.2,0,0,1,0,0", "21,1,0.5,0.5,0,0,0", "22,1,0.5,0.5,0,0,0", "1,1,0.5,0,0", "1,1,0.5,0,0,30", "4,1,3,0,0,1,0,1,1,0,0,0", "5,1,8,0,0,1,0", "7,0,0,1,0.8,0.2,0", "6,0,0,1,0.1,0.1,2,0.1,1,0", "20,0,0.2,0,0,1,0,0"] {
        assert!(of(piece).notes.is_empty(), "{piece}: {:?}", of(piece).notes);
    }
}

#[test]
fn an_aperture_defined_twice_is_said() {
    let l = read("%ADD10C,0.1*%D10*X0Y0D02*X1000000Y0D01*%ADD10C,0.5*%D10*X0Y5000000D02*X1000000Y5000000D01*");
    assert!(l.notes.iter().any(|n| n.not_read), "{:?}", l.notes);
    assert!(!measure(&l, 0.5).gap.exact);
    // The same again changes nothing.
    assert!(read("%ADD10C,0.1*%%ADD10C,0.1*%").notes.is_empty());
}

#[test]
fn clear_shapes_may_also_hide_a_narrower_gap() {
    // A filled square, a clear ring of 1.1 mm, a pad of 1 mm in it: the real gap is (1.1 - 1) / 2 = 0.05 mm, and it
    // is not seen. So the words must not say that real gaps can only be wider.
    let l = read("%ADD10C,1.1*%%ADD11C,1*%G36*X-5000000Y-5000000D02*X5000000Y-5000000D01*X5000000Y5000000D01*X-5000000Y5000000D01*G37*%LPC*%D10*X0Y0D03*%LPD*%D11*X0Y0D03*");
    let m = measure(&l, 0.5);
    assert!(!m.gap.exact);
    assert!(m.gap.why.iter().any(|w| w.contains("wider or narrower")), "{:?}", m.gap.why);
}

#[test]
fn inner_layers_counted_from_one() {
    // Altium's G1 is the first inner layer, which is copper layer 2.
    let mut b = Board::default();
    for name in ["a.gtl", "a.g1", "a.g2", "a.gbl"] {
        b.add(name, format!("{HEAD}%ADD10C,0.2*%D10*X0Y0D02*X1000000Y0D01*M02*").as_bytes());
    }
    let r = check(&b, &Rules { copper_layers: Some(4), ..Rules::default() });
    assert!(!r.missing.iter().any(|m| matches!(m, Role::Copper(_))), "{:?}", r.missing);
    b.layers.retain(|l| l.0 != "a.g2");
    let r = check(&b, &Rules { copper_layers: Some(4), ..Rules::default() });
    assert!(r.missing.contains(&Role::Copper(Side::Inner(3))));
}

#[test]
fn holes_of_a_second_board_are_not_outside() {
    let mut b = Board::default();
    b.add("a.gko", format!("{HEAD}%ADD10C,0.1*%D10*{}{}M02*", rectangle(0, 10, 10), rectangle(20, 9, 9)).as_bytes());
    b.add("a.drl", b"M48\nMETRIC\nT1C0.3\n%\nT1\nX5.0Y5.0\nX25.0Y5.0\nX15.0Y5.0\nM30\n");
    let r = check(&b, &Rules::default());
    assert_eq!(r.outline.unwrap().loops, 2);
    assert_eq!(r.holes.outside_outline, 1);
}

/// A macro of `pieces` outlines with `corners` corners each.
fn heavy(pieces: usize, corners: usize) -> String {
    format!("%AMH*{}%", format!("4,1,{corners}{},0*", ",1,2".repeat(corners + 1)).repeat(pieces))
}

#[test]
fn a_small_file_cannot_ask_for_gigabytes_by_macros() {
    let defs = |n: usize| (0..n).map(|i| format!("%ADD{}H*%", 10 + i)).collect::<String>();
    // 3 apertures of 50 corners are 150 points.
    let lim = Limits { points: 120, ..Limits::default() };
    let text = format!("{HEAD}{}{}M02*", heavy(1, 50), defs(3));
    assert!(matches!(gerber::read(text.as_bytes(), &lim), Err(Error::TooMany(_))));
    // 400 kB that would be 19 000 * 100 000 points: refused, and soon.
    let start = Instant::now();
    let text = format!("{HEAD}{}{}M02*", heavy(20, 5000), defs(19_000));
    assert!(matches!(gerber::read(text.as_bytes(), &Limits::default()), Err(Error::TooMany(_))));
    // Pieces that leave nothing behind still cost their reading.
    let text = format!("{HEAD}{}{}M02*", heavy(20, 5000).replace("4,1,", "4,0,"), defs(19_000));
    assert!(matches!(gerber::read(text.as_bytes(), &Limits::default()), Err(Error::TooMany(_))));
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

#[test]
fn many_flashes_of_a_heavy_macro_end() {
    // 20 000 flashes and 20 000 lines with 50 000 corners each would be 2 thousand million edges.
    let start = Instant::now();
    let l = read(&format!("{}%ADD10H*%D10*{}{}", heavy(10, 5000), "X1Y1D03*".repeat(20_000), "X1Y1D01*X9Y9D01*".repeat(10_000)));
    let m = measure(&l, 0.5);
    assert!(!m.gap.complete && m.gap.smallest_mm.is_none());
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
}

#[test]
fn a_region_with_all_its_corners_in_one_place_ends() {
    // 300 000 corners inside 0.3 mm: comparing each with each is 4.5 * 10^10 steps, twice.
    let mut body = String::from("%ADD10C,0.1*%G36*X0Y0D02*");
    for i in 0..300_000 {
        body.push_str(&format!("X{i}Y{}D01*", (i % 2) * 300_000));
    }
    body.push_str("G37*D10*X600000Y0D03*");
    let l = read(&body);
    let start = Instant::now();
    let m = measure(&l, 0.5);
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    // The last corner is at x 0.299999, the pad's edge at 0.6 - 0.05.
    if m.gap.complete {
        assert!((m.gap.smallest_mm.unwrap() - 0.25).abs() < 0.001, "{:?}", m.gap);
    }
}

#[test]
fn many_holes_against_an_outline_of_many_corners_end() {
    // 100 000 holes against 100 000 corners are 10^10 steps. Past the limit the report says it did not look.
    let mut edge = format!("{HEAD}%ADD10C,0.1*%D10*X0Y0D02*");
    for i in 1..100_000 {
        edge.push_str(&format!("X{}Y{}D01*", i * 20_000, (i % 2) * 20_000));
    }
    edge.push_str("X1999980000Y9000000D01*X0Y9000000D01*X0Y0D01*M02*");
    let mut b = Board::default();
    b.add("a.gko", edge.as_bytes());
    b.add("a.drl", format!("M48\nMETRIC\nT1C0.3\n%\nT1\n{}M30\n", (0..100_000).map(|i| format!("X{:.3}Y5.0\n", 1.0 + f64::from(i) * 0.015)).collect::<String>()).as_bytes());
    let start = Instant::now();
    let r = check(&b, &Rules::default());
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    assert_eq!(r.holes.outside_outline, 0);
    assert_eq!(r.of("outside-not-measured").len(), 1);
}

#[test]
fn many_small_files_cannot_fill_the_memory_together() {
    // Each file is inside its limits: 10 objects. The folder may hold 4 * 10 objects and 10 points.
    let mut b = Board { limits: Limits { objects: 10, points: 10, ..Limits::default() }, ..Board::default() };
    for i in 0..8 {
        b.add(&format!("{i}.gbr"), format!("{HEAD}%ADD10C,1*%D10*{}M02*", "X1Y1D03*".repeat(10)).as_bytes());
    }
    assert_eq!((b.layers.len(), b.unread.len()), (5, 3));
    assert!(matches!(b.unread[0].1, Error::TooMany(_)));
}
