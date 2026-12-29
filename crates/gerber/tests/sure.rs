//! What must never be called sure. Each case is a small file whose right answer can be seen by hand.

use quarter_gerber::areas::areas;
use quarter_gerber::copper::measure;
use quarter_gerber::{Board, Level, Limits, Report, Role, Rules, Side, check, excellon, gerber};

const HEAD: &str = "%FSLAX46Y46*%%MOMM*%%ADD10C,0.2*%D10*";

fn c(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn line(y: f64) -> String {
    format!("X0Y{0}D02*X{1}Y{0}D01*", c(y), c(5.0))
}

fn of(files: &[(&str, String)], rules: &Rules) -> Report {
    let mut b = Board::default();
    files.iter().for_each(|(n, t)| b.add(n, t.as_bytes()));
    check(&b, rules)
}

fn level(r: &Report, code: &str) -> Option<Level> {
    r.of(code).first().map(|f| f.level)
}

#[test]
fn words_that_are_not_known_leave_a_layer_not_exact() {
    // A letter that is no word of the format, a knockout, a wrong polarity, an arc before anybody said how its centre is
    // written, an arc that does not end on its circle (centre 1 mm from the start and 2 mm from the end).
    for odd in ["Q5X1Y1D03*", "%KOCX1Y1*%", "%LPX*%", "G60*", "G02*X1000000Y1000000I0J1000000D01*G01*", "G75*G02*X3000000Y0I1000000J0D01*G01*"] {
        let l = gerber::read(format!("{HEAD}{odd}{}M02*", line(0.0)).as_bytes(), &Limits::default()).unwrap();
        assert!(!measure(&l, 0.5).gap.exact, "{odd}: {:?}", l.notes);
    }
    // Without them it is.
    let l = gerber::read(format!("{HEAD}{}M02*", line(0.0)).as_bytes(), &Limits::default()).unwrap();
    assert!(l.notes.is_empty() && measure(&l, 0.5).gap.exact);
}

#[test]
fn an_aperture_with_a_hole_is_no_solid_one() {
    // A ring of 3 mm with a hole of 2 mm, and a pad of 1.9 mm in the hole: (2.0 - 1.9) / 2 = 0.05 mm all around it.
    let read = |ring: &str, use_it: &str| gerber::read(format!("{HEAD}%ADD20{ring}*%%ADD21C,1.9*%{use_it}D21*X{0}Y{0}D03*M02*", c(10.0)).as_bytes(), &Limits::default()).unwrap();
    let flash = format!("D20*X{0}Y{0}D03*", c(10.0));
    for ring in ["C,3.0X2.0", "R,3.0X3.0X2.0", "O,3.0X3.0X2.0", "P,3.0X8X0.0X2.0", "C,3.0X2.0X2.0"] {
        let m = measure(&read(ring, &flash), 0.5);
        assert!(!m.gap.exact && m.gap.why[0].contains("a hole in it"), "{ring}: {:?}", m.gap);
        // One that is defined and not used says nothing of the copper.
        assert!(measure(&read(ring, ""), 0.5).gap.exact, "{ring}");
    }
    for solid in ["C,3.0", "C,3.0X0", "R,3.0X3.0", "P,3.0X8X22.5"] {
        assert!(measure(&read(solid, &flash), 0.5).gap.exact, "{solid}");
    }
    // The hole is not forgotten when the same number comes again without it.
    assert!(!measure(&read("C,3.0X2.0", &format!("{flash}%ADD20C,3.0*%")), 0.5).gap.exact);
}

#[test]
fn a_macro_with_more_variables_than_are_kept_is_not_exact() {
    // $2000 is the diameter. It is set after 1100 others.
    let many = |n: usize| format!("%AMV*{}$2000=0.5*1,1,$2000,0,0*%%ADD20V,1*%D20*X0Y0D03*", (2..n + 2).map(|i| format!("${i}=1*")).collect::<String>());
    let exact = |n: usize| measure(&gerber::read(format!("{HEAD}{}M02*", many(n)).as_bytes(), &Limits::default()).unwrap(), 0.5).gap.exact;
    assert!(exact(100) && !exact(1100));
}

#[test]
fn a_gap_beside_an_arc_says_how_far_it_may_be_off() {
    // A half circle of 5 mm radius about zero, 0.2 mm wide, and a pad of 0.2 mm at (5.4, 0) outside of it: the true gap is
    // 5.4 - 5 - 0.1 - 0.1 = 0.2 mm. The chords lie inside the circle by up to 0.001 mm, so the measured gap may be wider.
    let l = gerber::read(format!("{HEAD}G75*X0Y-{0}D02*G03*X0Y{0}I0J{0}D01*G01*X{1}Y0D03*M02*", c(5.0), c(5.4)).as_bytes(), &Limits::default()).unwrap();
    let g = measure(&l, 0.5).gap;
    let (wide, least) = (g.smallest_mm.unwrap(), g.least_mm.unwrap());
    assert_eq!(g.doubt_mm, 0.001);
    assert!((0.2 - 1e-9..=0.201).contains(&wide) && least <= 0.2 + 1e-9 && least >= 0.199 - 1e-9, "{g:?}");
    // Two straight lines have no doubt.
    let l = gerber::read(format!("{HEAD}{}{}M02*", line(0.0), line(0.5)).as_bytes(), &Limits::default()).unwrap();
    let g = measure(&l, 0.5).gap;
    assert_eq!((g.doubt_mm, g.least_mm), (0.0, g.smallest_mm));
}

#[test]
fn a_narrow_gap_on_a_layer_that_is_not_exact_is_a_question() {
    let two = format!("{}{}", line(0.0), line(0.3));
    let rules = Rules { gap_mm: Some(0.15), track_mm: Some(0.25), ..Rules::default() };
    let r = of(&[("a.gtl", format!("{HEAD}{two}M02*"))], &rules);
    assert_eq!((level(&r, "gap-narrow"), level(&r, "track-narrow")), (Some(Level::Stop), Some(Level::Stop)));
    let r = of(&[("a.gtl", format!("{HEAD}{two}%LPC*%X0Y0D03*M02*"))], &rules);
    assert_eq!((level(&r, "gap-narrow"), level(&r, "track-narrow"), level(&r, "not-exact")), (Some(Level::Warn), Some(Level::Warn), Some(Level::Warn)));
}

#[test]
fn the_border_of_a_filled_area_is_no_track() {
    // A square of 2 mm with a border of 0.05 mm, as round corners are written, and one track of 0.2 mm.
    let corners = format!("X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*", c(2.0));
    let l = gerber::read(format!("{HEAD}%ADD11C,0.05*%G36*{corners}G37*D11*{corners}D10*X0Y{0}D02*X{1}Y{0}D01*M02*", c(5.0), c(2.0)).as_bytes(), &Limits::default()).unwrap();
    let m = measure(&l, 0.5);
    assert_eq!((m.draws, m.border_draws, m.smallest_track_mm), (5, 4, Some(0.2)));
}

/// A filled area through these corners, in mm.
fn area(pts: &[(f64, f64)]) -> String {
    let rest: String = pts.iter().skip(1).chain(pts.first()).map(|p| format!("X{}Y{}D01*", c(p.0), c(p.1))).collect();
    format!("G36*X{}Y{}D02*{rest}G37*", c(pts[0].0), c(pts[0].1))
}

fn narrow(body: &str, width: f64) -> usize {
    let a = areas(&gerber::read(format!("{HEAD}{body}M02*").as_bytes(), &Limits::default()).unwrap(), width);
    assert!(a.complete && a.at_mm.is_some() == (a.narrow > 0), "{a:?}");
    a.narrow
}

/// Two squares of 2 mm with a bridge of this width and length between them, as one area.
fn bridge(w: f64, l: f64) -> Vec<(f64, f64)> {
    let (lo, hi, x) = (1.0 - w / 2.0, 1.0 + w / 2.0, 2.0 + l);
    vec![(0.0, 0.0), (2.0, 0.0), (2.0, lo), (x, lo), (x, 0.0), (x + 2.0, 0.0), (x + 2.0, 2.0), (x, 2.0), (x, hi), (2.0, hi), (2.0, 2.0), (0.0, 2.0)]
}

#[test]
fn a_filled_area_that_is_narrow_somewhere_is_found() {
    let backwards = |mut v: Vec<(f64, f64)>| { v.reverse(); v };
    // A track of 0.05 mm as an area: straight, and round a corner. A patch of 0.1 mm. Necks, long and short, drawn both ways round.
    // A cut whose end comes to 0.05 mm from the other side. A spike of 10 degrees.
    for (name, a) in [
        ("track", vec![(0.0, 0.0), (5.0, 0.0), (5.0, 0.05), (0.0, 0.05)]),
        ("corner", vec![(0.0, 0.0), (5.0, 0.0), (5.0, 5.0), (4.95, 5.0), (4.95, 0.05), (0.0, 0.05)]),
        ("patch", vec![(0.0, 0.0), (0.1, 0.0), (0.1, 0.1), (0.0, 0.1)]),
        ("neck", bridge(0.05, 1.0)),
        ("backwards", backwards(bridge(0.05, 1.0))),
        ("short neck", bridge(0.05, 0.05)),
        ("cut", vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.001, 2.0), (2.0005, 0.05), (2.0, 2.0), (0.0, 2.0)]),
        ("spike", vec![(0.0, 0.0), (10.0, 0.0), (10.0, 1.7632)]),
    ] {
        assert_eq!(narrow(&area(&a), 0.15), 1, "{name}");
    }
    // Ordinary areas: a square, a track of just the width, a triangle of 45 degrees, a neck that is wide enough.
    for (name, a) in [
        ("square", vec![(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)]),
        ("track", vec![(0.0, 0.0), (5.0, 0.0), (5.0, 0.15), (0.0, 0.15)]),
        ("triangle", vec![(0.0, 0.0), (3.0, 0.0), (3.0, 3.0)]),
        ("neck", bridge(0.2, 1.0)),
        ("backwards", backwards(bridge(0.2, 1.0))),
    ] {
        assert_eq!(narrow(&area(&a), 0.15), 0, "{name}");
    }
    // A border drawn all around it with a line of 0.2 mm makes the thin one wide.
    let thin = "X0Y0D02*X5000000Y0D01*X5000000Y50000D01*X0Y50000D01*X0Y0D01*";
    assert_eq!((narrow(&format!("G36*{thin}G37*{thin}"), 0.15), narrow(&format!("G36*{thin}G37*%ADD11C,0.1*%D11*{thin}"), 0.15)), (0, 1));
}

#[test]
fn a_hole_in_a_filled_area_is_reached_by_a_cut() {
    // A square of 4 mm with a square hole of 1 mm whose left side is at x. The edge runs from the left side to the hole at y 2 and
    // back over the same two points. That cut is no edge; what is left beside the hole is x mm wide.
    let holed = |x: f64| area(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0), (0.0, 2.0), (x, 2.0), (x, 2.5), (x + 1.0, 2.5), (x + 1.0, 1.5), (x, 1.5), (x, 2.0), (0.0, 2.0)]);
    assert_eq!((narrow(&holed(1.5), 0.15), narrow(&holed(0.2), 0.15), narrow(&holed(0.1), 0.15)), (0, 0, 1));
}

#[test]
fn a_narrow_area_is_a_question_and_only_with_a_limit() {
    let files = [("a.gtl", format!("{HEAD}{}{}M02*", line(9.0), area(&[(0.0, 0.0), (5.0, 0.0), (5.0, 0.05), (0.0, 0.05)])))];
    let with = |track_mm: Option<f64>| level(&of(&files, &Rules { track_mm, ..Rules::default() }), "area-narrow");
    assert_eq!((with(Some(0.15)), with(Some(0.04)), with(None)), (Some(Level::Warn), None, None));
}

#[test]
fn drill_files_that_leave_something_open() {
    let read = |t: &str| excellon::read(t.as_bytes(), &Limits::default()).unwrap();
    let open = |t: &str| read(t).notes.iter().any(|n| n.not_read);
    // 3 and 3 digits are told, and not which zeros are dropped: 1500 is 1.5 mm or 150 mm.
    assert!(open("M48\n;FILE_FORMAT=3:3\nMETRIC\nT1C0.3\n%\nT1\nX1500Y2000\nM30\n"));
    // Zero is zero, however it is written.
    let d = read("M48\nMETRIC\nT1C0.3\n%\nT1\nX0Y0\nX1.5Y0\nM30\n");
    assert!(d.notes.is_empty() && !d.format_assumed && d.hits.len() == 2);
    // A line with a number before it is not read as a hole, and that is said.
    assert!(open("M48\nMETRIC\nT1C0.3\n%\nT1\nN10X1.0Y1.0\nM30\n"));
    // One tool with two sizes.
    assert!(open("M48\nMETRIC\nT1C0.3\nT1C0.8\n%\nT1\nX1.0Y1.0\nM30\n"));
    // Cut off.
    let r = of(&[("a.drl", "M48\nMETRIC\nT1C0.3\n%\nT1\nX1.0Y1.0\n".into())], &Rules::default());
    assert_eq!(level(&r, "no-end"), Some(Level::Warn));
}

#[test]
fn a_slot_counts_from_end_to_end() {
    let wall = |body: &str| of(&[("a.drl", format!("M48\nMETRIC\nT1C1.0\nT2C0.4\n%\nG05\n{body}M30\n"))], &Rules { hole_wall_mm: Some(0.3), ..Rules::default() });
    // A slot of 1 mm from (0, 0) to (6, 0) and a hole of 0.4 mm at (3, 1): 1 - 0.5 - 0.2 = 0.3 mm. From the ends of the slot
    // it would be 3.16 - 0.7.
    let r = wall("T1\nX0.0Y0.0G85X6.0Y0.0\nT2\nX3.0Y1.0\n");
    assert!((r.holes.least_wall_mm.unwrap() - 0.3).abs() < 1e-9 && r.of("hole-wall").is_empty(), "{r:?}");
    assert_eq!(level(&wall("T1\nX0.0Y0.0G85X6.0Y0.0\nT2\nX3.0Y0.99\n"), "hole-wall"), Some(Level::Stop));
    // The three pieces of one routed slot touch each other, and are one cut.
    let r = wall("T1\nG00X0.0Y0.0\nM15\nG01X5.0Y0.0\nG01X5.0Y5.0\nG01X0.0Y5.0\nM16\nG05\nT2\nX9.0Y0.0\n");
    assert_eq!(r.holes.slots, 3);
    assert!((r.holes.least_wall_mm.unwrap() - (4.0 - 0.7)).abs() < 1e-9 && r.of("holes-overlap").is_empty(), "{r:?}");
    // Two holes that overlap are under every limit.
    assert_eq!(level(&wall("T1\nX0.0Y0.0\nX0.6Y0.0\n"), "holes-overlap"), Some(Level::Stop));
}

#[test]
fn both_ends_of_a_slot_lie_on_the_board() {
    let edge = format!("{HEAD}X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*M02*", c(10.0));
    let slot = |to: &str| of(&[("a.gko", edge.clone()), ("a.drl", format!("M48\nMETRIC\nT1C1.0\n%\nG05\nT1\nX5.0Y5.0G85X{to}Y5.0\nM30\n"))], &Rules::default()).holes.outside_outline;
    assert_eq!((slot("8.0"), slot("12.0")), (0, 1));
}

/// A board of 10 mm with one more loop when asked, a drill of 1 mm, and what was found of its holes.
fn edge(more: &str, plated: &str, body: &str, half_holes: Option<usize>) -> Report {
    let side = format!("X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*", c(10.0));
    of(&[("a.gko", format!("{HEAD}{side}{more}M02*")), ("a.drl", format!("M48\n{plated}METRIC\nT1C1.0\n%\nG05\nT1\n{body}M30\n"))], &Rules { half_holes, ..Rules::default() })
}

#[test]
fn the_whole_drill_lies_on_the_board() {
    // The drill reaches 0.5 mm from its middle. At x 9.6 it is 0.1 mm over the edge at x 10, at 9.4 it is 0.1 mm inside.
    let one = |x: &str, plated: &str| edge("", plated, &format!("X{x}Y5.0\n"), None);
    let r = one("9.6", ";TYPE=NON_PLATED\n");
    let f = r.of("holes-over-edge");
    assert!((r.holes.over_edge, r.holes.outside_outline) == (1, 0) && f[0].level == Level::Stop && f[0].text.contains("by 0.100 mm") && !f[0].text.contains("half"), "{r:?}");
    assert!((f[0].at_mm.unwrap().x - 10.0).abs() < 1e-9);
    // Its middle is 0.1 mm beside the board: it reaches over by 0.6 mm.
    assert!(one("10.1", "").of("holes-over-edge")[0].text.contains("by 0.600 mm"));
    let r = one("9.4", "");
    assert!(!r.findings.iter().any(|f| f.code.starts_with("holes-") || f.code.starts_with("outside")), "{r:?}");
    // It ends on the edge itself: nobody can tell.
    assert_eq!(level(&one("9.5", ""), "holes-at-edge"), Some(Level::Warn));
    // A slot along the edge, 0.4 mm from it.
    assert_eq!(edge("", "", "X2.0Y0.4G85X8.0Y0.4\n", None).holes.over_edge, 1);
    assert_eq!(edge("", "", "X2.0Y0.6G85X8.0Y0.6\n", None).holes.over_edge, 0);
}

#[test]
fn half_holes_are_allowed_when_they_are_plated_and_counted() {
    let (yes, no, two) = (";TYPE=PLATED\n", ";TYPE=NON_PLATED\n", "X10.0Y3.0\nX10.0Y5.0\nX5.0Y5.0\n");
    let r = edge("", yes, two, Some(2));
    assert!(r.holes.half == 2 && r.holes.over_edge == 0 && level(&r, "half-holes") == Some(Level::Note), "{r:?}");
    // One more or one less than was said, holes that are not plated, and nothing said.
    assert_eq!(level(&edge("", yes, two, Some(3)), "half-holes-count"), Some(Level::Stop));
    assert_eq!(level(&edge("", yes, two, Some(1)), "half-holes-count"), Some(Level::Stop));
    assert_eq!(edge("", no, two, Some(2)).holes.over_edge, 2);
    let r = edge("", yes, two, None);
    assert!(r.of("holes-over-edge")[0].text.contains("--half-holes"), "{r:?}");
    // A slot that runs 2 mm off the board is no half hole.
    let r = edge("", yes, "X8.0Y5.0G85X12.0Y5.0\n", Some(1));
    assert_eq!((r.holes.outside_outline, level(&r, "half-holes-count")), (1, Some(Level::Stop)));
}

/// Holes of 0.5 mm with their middles on the edge of a board of 10 mm, 0.75 mm apart, as they are drilled where a board is broken off.
#[test]
fn small_holes_in_a_row_on_the_edge_are_a_question() {
    let side = format!("X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*", c(10.0));
    let r = |plated: &str, dia: &str, body: &str| of(&[("a.gko", format!("{HEAD}{side}M02*")), ("a.drl", format!("M48\n{plated}METRIC\nT1C{dia}\n%\nG05\nT1\n{body}M30\n"))], &Rules::default());
    let (no, row) = (";TYPE=NON_PLATED\n", "X10.0Y3.0\nX10.0Y3.75\nX10.0Y4.5\nX10.0Y5.25\n");
    let four = r(no, "0.5", row);
    assert!(level(&four, "holes-row-at-edge") == Some(Level::Warn) && four.of("holes-row-at-edge")[0].text.contains("has 4 small holes") && four.of("holes-over-edge").is_empty() && four.holes.over_edge == 4, "{four:?}");
    // One more far from them is a fault of its own.
    let more = r(no, "0.5", &format!("{row}X10.0Y8.0\n"));
    assert!(level(&more, "holes-row-at-edge") == Some(Level::Warn) && level(&more, "holes-over-edge") == Some(Level::Stop) && more.of("holes-over-edge")[0].text.contains("has 1 holes"), "{more:?}");
    // One, two, three that are far apart, three round a corner, large ones, plated ones, and ones that nobody calls not plated.
    for (plated, dia, body) in [
        (no, "0.5", "X10.0Y3.0\n"),
        (no, "0.5", "X10.0Y3.0\nX10.0Y3.75\n"),
        (no, "0.5", "X10.0Y3.0\nX10.0Y5.5\nX10.0Y8.0\n"),
        (no, "0.5", "X10.0Y1.0\nX10.0Y0.0\nX9.0Y0.0\n"),
        (no, "1.2", "X10.0Y3.0\nX10.0Y4.5\nX10.0Y6.0\n"),
        (";TYPE=PLATED\n", "0.5", row),
        ("", "0.5", row),
    ] {
        let r = r(plated, dia, body);
        assert!(level(&r, "holes-over-edge") == Some(Level::Stop) && r.of("holes-row-at-edge").is_empty(), "{plated}{dia} {body}: {r:?}");
    }
}

/// Half holes of 1 mm at (10, 3) and (10, 5) on a board of 10 mm, with pads of 1.6 mm that reach 0.8 mm past the edge, and more copper.
#[test]
fn the_pads_of_half_holes_are_cut_with_the_board() {
    let side = format!("X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*", c(10.0));
    let r = |more: &str, n: Option<usize>| {
        let copper = format!("{HEAD}%ADD11C,1.6*%%ADD12C,1.2*%D11*X{0}Y{1}D03*X{0}Y{2}D03*{more}M02*", c(10.0), c(3.0), c(5.0));
        let drill = "M48\n;TYPE=PLATED\nMETRIC\nT1C1.0\n%\nG05\nT1\nX10.0Y3.0\nX10.0Y5.0\nM30\n".to_string();
        of(&[("a.gko", format!("{HEAD}{side}M02*")), ("a.gtl", copper), ("a.drl", drill)], &Rules { half_holes: n, ..Rules::default() })
    };
    let past = |more: &str, n: Option<usize>| r(more, n).of("copper-outside").first().map(|f| f.text.clone());
    let by = |mm: &str| Some(format!("copper reaches {mm} mm beyond the box around the outline"));
    let to_pad = |tool: &str, x: f64, y: f64| format!("{tool}*X{}Y{}D02*X{}Y{}D01*", c(x), c(y), c(10.0), c(3.0));
    assert_eq!(past("", Some(2)), None);
    // A track of 0.2 mm that ends in the middle of the hole: its round end is drilled away.
    assert_eq!(past(&to_pad("D10", 5.0, 3.0), Some(2)), None);
    // Not said, or another number: nobody knows whether they are meant.
    assert_eq!((past("", None), past("", Some(3))), (by("0.800"), by("0.800")));
    // Other copper past the edge: a pad beside them, a line wider than the drill, and a track along the edge.
    assert_eq!(past(&format!("X{}Y{}D03*", c(10.0), c(8.0)), Some(2)), by("0.800"));
    assert_eq!(past(&to_pad("D12", 5.0, 3.0), Some(2)), by("0.600"));
    assert_eq!(past(&to_pad("D10", 10.0, 1.0), Some(2)), by("0.100"));
}

#[test]
fn a_hole_in_a_loop_inside_the_outline_is_a_question() {
    let square = |a: f64, b: f64| format!("X{0}Y{0}D02*X{1}Y{0}D01*X{1}Y{1}D01*X{0}Y{1}D01*X{0}Y{0}D01*", c(a), c(b));
    // A cutout from 2 to 6 mm: a hole at (4, 4) lies in it, one at (8, 8) beside it, and one at (6.2, 4) is cut by it.
    let r = edge(&square(2.0, 6.0), "", "X4.0Y4.0\nX8.0Y8.0\n", None);
    assert!(r.holes.in_inner_loop == 1 && level(&r, "holes-inner-loop") == Some(Level::Warn), "{r:?}");
    assert_eq!(edge(&square(2.0, 6.0), "", "X6.2Y4.0\n", None).holes.over_edge, 1);
    // A square of 0.6 mm around the middle of the hole: the drill of 1 mm takes it away whole, and it is no edge.
    let r = edge(&square(3.7, 4.3), "", "X4.0Y4.0\n", None);
    assert!(r.holes.in_inner_loop == 0 && r.holes.over_edge == 0, "{r:?}");
}

#[test]
fn layers_too_few_and_too_many() {
    let copper = |f: &str| format!("%TF.FileFunction,{f}*%{HEAD}{}M02*", line(0.0));
    let told = |files: &[(&str, &str)], n: Option<u16>| of(&files.iter().map(|(n, f)| (*n, copper(f))).collect::<Vec<_>>(), &Rules { copper_layers: n, ..Rules::default() });
    let (top, second, bottom2, bottom4) = (("t.gbr", "Copper,L1,Top"), ("i.gbr", "Copper,L2,Inr"), ("b.gbr", "Copper,L2,Bot"), ("b.gbr", "Copper,L4,Bot"));
    let r = told(&[top, bottom2], Some(2));
    assert!(r.of("layer-extra").is_empty() && r.of("layer-count").is_empty() && r.layers_told == Some(2));
    // Two are ordered and three are here. Two are ordered, and the bottom is the fourth.
    assert_eq!(level(&told(&[top, second, bottom2], Some(2)), "layer-extra"), Some(Level::Stop));
    assert_eq!(level(&told(&[top, bottom4], Some(2)), "layer-count"), Some(Level::Stop));
    // One side only, by its own word layer 2 of 2.
    let r = told(&[bottom2], Some(1));
    assert!(r.of("layer-count").is_empty() && !r.missing.contains(&Role::Copper(Side::Top)), "{r:?}");
    // Nobody says how many.
    assert_eq!(told(&[top], None).layers_told, None);
}

#[test]
fn files_that_are_not_what_their_name_says() {
    let mut b = Board::default();
    b.add("a.gbl", b"");
    b.add("a.drl", b"\x89PNG");
    b.add("letter.txt", b"Hello");
    b.not_entered = vec!["b.g2".into(), "old".into()];
    let r = check(&b, &Rules::default());
    assert_eq!((r.of("not-a-board-file").len(), r.of("not-entered").len()), (2, 1));
    // Holes as Gerber, and a layer that nobody named.
    let r = of(&[("x.gbr", format!("%TF.FileFunction,Plated,1,2,PTH*%{HEAD}M02*")), ("y.gbr", format!("{HEAD}M02*")), ("z.gbr", format!("%TF.FileFunction,AssemblyDrawing,Top*%{HEAD}M02*"))], &Rules::default());
    assert_eq!((level(&r, "drill-as-gerber"), level(&r, "unknown-layer"), level(&r, "other-layer")), (Some(Level::Warn), Some(Level::Warn), Some(Level::Note)));
}

#[test]
fn what_altium_writes_beside_the_layers_is_a_note() {
    let side = format!("{HEAD}X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*M02*", c(10.0));
    let copper = format!("{HEAD}X{0}Y{0}D02*X{1}Y{0}D01*X{0}Y{0}D03*M02*", c(2.0), c(8.0));
    let mut files: Vec<(&str, String)> = ["b.GTL", "b.GBL", "b.GTS", "b.GBS", "b.GTO", "b.GBO", "b.GD1", "b.GG1", "b.GM2", "b.GPT", "b.GPB"].iter().map(|n| (*n, copper.clone())).collect();
    files.push(("b.GKO", side.clone()));
    files.push(("b.TXT", "M48\nMETRIC\nT1C0.3\n%\nT1\nX2.0Y2.0\nM30\n".into()));
    let r = of(&files, &Rules::default());
    assert!(r.findings.iter().all(|f| f.level == Level::Note) && r.of("other-layer").len() == 5, "{:?}", r.findings);
    // Without the outline it may be on GM2: a question. Without GM2 as well nobody knows it.
    files.retain(|f| f.0 != "b.GKO");
    let r = of(&files, &Rules::default());
    assert!(level(&r, "layer-missing") == Some(Level::Warn) && r.of("layer-missing")[0].text.contains("b.GM2") && r.missing == vec![Role::Outline], "{:?}", r.findings);
    files.retain(|f| f.0 != "b.GM2");
    assert_eq!(level(&of(&files, &Rules::default()), "layer-missing"), Some(Level::Stop));
    // A name that says nothing is still a question, and a drawing that is no Gerber at all is no board file.
    files.push(("b.gbr", copper.clone()));
    assert_eq!(level(&of(&files, &Rules::default()), "unknown-layer"), Some(Level::Warn));
    assert!(of(&[("b.gd1", "hello".into())], &Rules::default()).of("not-a-board-file").is_empty());
    assert_eq!((Role::from_name("b.gm1"), Role::from_name("b.gp1"), Role::from_name("b.gx1")), (Some(Role::Outline), Some(Role::Copper(Side::Inner(1))), None));
}

#[test]
fn an_empty_mask_is_odd_only_over_pads() {
    let r = |copper: &str| of(&[("a.gtl", format!("{HEAD}{copper}M02*")), ("a.gts", format!("{HEAD}M02*"))], &Rules::default());
    assert_eq!(level(&r("X0Y0D03*"), "empty"), Some(Level::Warn));
    assert_eq!(level(&r(&line(0.0)), "empty"), Some(Level::Note));
}
