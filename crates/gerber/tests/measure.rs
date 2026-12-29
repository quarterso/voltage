//! Every number against a formula. The files are written here by hand, so each expected value can be worked out
//! from what the file says and nothing else.

use quarter_gerber::copper::measure;
use quarter_gerber::excellon;
use quarter_gerber::gerber::{self, Aperture, Shape};
use quarter_gerber::{Board, Level, Limits, MM_PER_INCH, P, Role, Rules, Side, Unit, check, geom};

/// A Gerber file in millimetres with six decimals, so 1 mm is written 1000000.
fn g(body: &str) -> Vec<u8> {
    format!("%FSLAX46Y46*%\n%MOMM*%\n{body}\nM02*\n").into_bytes()
}

/// A coordinate in that format.
fn c(mm: f64) -> i64 {
    (mm * 1e6).round() as i64
}

fn layer(body: &str) -> gerber::Layer {
    gerber::read(&g(body), &Limits::default()).expect("reads")
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn an_inch_is_25_4_mm() {
    // NIST SP 811, appendix B.8: 1 inch = 2.54 cm exactly.
    assert_eq!(MM_PER_INCH, 25.4);
    // 2 digits before the point and 4 after: 10000 is 1.0000 inch. The aperture is 10 mil, 0.010 inch.
    let l = gerber::read(b"%FSLAX24Y24*%%MOIN*%%ADD10C,0.010*%D10*X0Y0D02*X10000Y-5000D01*M02*", &Limits::default()).unwrap();
    assert_eq!(l.unit, Some(Unit::Inch));
    assert_eq!(l.apertures[&10], Aperture::Circle { d_mm: 0.010 * 25.4 });
    assert_eq!(l.objects[0].shape, Shape::Draw { from: P::new(0.0, 0.0), to: P::new(25.4, -0.5 * 25.4), aperture: 10 });
    assert!(l.ended);
}

#[test]
fn the_number_format_places_the_decimal_point() {
    // 3 and 4: 15000 is 1.5000 mm when the zeros at the front are dropped.
    let l = gerber::read(b"%FSLAX34Y34*%%MOMM*%%ADD10C,0.1*%D10*X15000Y20D03*M02*", &Limits::default()).unwrap();
    assert_eq!(l.objects[0].shape, Shape::Flash { at: P::new(1.5, 0.002), aperture: 10 });
    // With the zeros at the END dropped, the digits stand at the left of seven: 0015 is 001.5000 mm.
    let l = gerber::read(b"%FSTAX34Y34*%%MOMM*%%ADD10C,0.1*%D10*X0015Y0000002D03*M02*", &Limits::default()).unwrap();
    assert_eq!(l.objects[0].shape, Shape::Flash { at: P::new(1.5, 0.0002), aperture: 10 });
}

#[test]
fn two_tracks_side_by_side() {
    // Two lines 0.2 mm wide whose middles are 0.5 mm apart leave 0.5 - 0.2 = 0.3 mm, and its middle is at y 0.25.
    let l = layer(&format!("%ADD10C,0.2*%D10*X0Y0D02*X{}Y0D01*X0Y{}D02*X{}Y{}D01*", c(10.0), c(0.5), c(10.0), c(0.5)));
    let m = measure(&l, 0.5);
    assert_eq!(m.smallest_track_mm, Some(0.2));
    assert!(close(m.gap.smallest_mm.unwrap(), 0.3), "{:?}", m.gap);
    assert!(close(m.gap.at_mm.unwrap().y, 0.25));
    assert!(m.gap.complete && m.gap.exact);
    assert_eq!(m.draws, 2);
}

#[test]
fn the_narrowest_track_is_the_thinnest_line_drawn() {
    let l = layer(&format!("%ADD10C,0.25*%%ADD11C,0.127*%%ADD12C,2*%D10*X0Y0D02*X{0}Y0D01*D11*X0Y{0}D02*X{0}Y{0}D01*D12*X{1}Y{1}D03*", c(5.0), c(9.0)));
    let m = measure(&l, 0.5);
    // The flash of 2 mm is no track, and 0.127 is under 0.25.
    assert_eq!(m.smallest_track_mm, Some(0.127));
    assert_eq!(m.smallest_track_at_mm, Some(P::new(2.5, 5.0)));
    assert_eq!((m.draws, m.flashes), (2, 1));
}

#[test]
fn two_round_pads() {
    // Circles of 1.0 and 0.6 mm whose centres are 2 mm apart: 2 - 0.5 - 0.3 = 1.2 mm.
    let l = layer(&format!("%ADD10C,1.0*%%ADD11C,0.6*%D10*X0Y0D03*D11*X{}Y0D03*", c(2.0)));
    assert!(close(measure(&l, 2.0).gap.smallest_mm.unwrap(), 1.2));
    // Looking only half a millimetre far, nothing is found, and that is said, not a number.
    let m = measure(&l, 0.5);
    assert_eq!((m.gap.smallest_mm, m.gap.complete, m.gap.looked_mm), (None, true, 0.5));
}

#[test]
fn a_corner_of_a_rectangle_to_a_circle() {
    // A 1 x 1 mm rectangle about zero has a corner at (0.5, 0.5). A circle of 0.4 mm at (1.5, 1.5) is
    // sqrt(1 + 1) from that corner with its centre, so 1.41421... - 0.2 from it with its edge.
    let l = layer(&format!("%ADD10R,1X1*%%ADD11C,0.4*%D10*X0Y0D03*D11*X{0}Y{0}D03*", c(1.5)));
    assert!(close(measure(&l, 2.0).gap.smallest_mm.unwrap(), 2f64.sqrt() - 0.2));
}

#[test]
fn a_slanted_track_to_a_pad() {
    // The line y = x, 0.2 mm wide. The point (2, 0) is |2 - 0| / sqrt(2) from it. A pad of 0.3 mm there leaves
    // sqrt(2) - 0.1 - 0.15.
    let l = layer(&format!("%ADD10C,0.2*%%ADD11C,0.3*%D10*X0Y0D02*X{0}Y{0}D01*D11*X{1}Y0D03*", c(5.0), c(2.0)));
    assert!(close(measure(&l, 3.0).gap.smallest_mm.unwrap(), 2f64.sqrt() - 0.1 - 0.15));
}

#[test]
fn an_obround_and_a_polygon() {
    // An obround 2 x 1 mm is a line of 1 mm with half circles of radius 0.5: its right end is at x = 1.
    // A circle of 0.2 mm at x = 1.5 leaves 1.5 - 1 - 0.1 = 0.4.
    let l = layer(&format!("%ADD10O,2X1*%%ADD11C,0.2*%D10*X0Y0D03*D11*X{}Y0D03*", c(1.5)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.4));
    // A square as a polygon of four corners in a circle of 2 mm has a corner at (1, 0).
    let l = layer(&format!("%ADD10P,2X4*%%ADD11C,0.2*%D10*X0Y0D03*D11*X{}Y0D03*", c(1.5)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.4));
    // Turned by 45 degrees its side is at x = cos(45 degrees) = 0.70710..., so the gap is 1.5 - 0.7071 - 0.1.
    let l = layer(&format!("%ADD10P,2X4X45*%%ADD11C,0.2*%D10*X0Y0D03*D11*X{}Y0D03*", c(1.5)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 1.5 - 0.5f64.sqrt() - 0.1));
}

#[test]
fn a_line_drawn_with_a_rectangle() {
    // A 0.2 x 0.2 square pushed along y = 0 covers y from -0.1 to 0.1. A circle of 0.2 mm at y = 0.6 leaves
    // 0.6 - 0.1 - 0.1 = 0.4.
    let l = layer(&format!("%ADD10R,0.2X0.2*%%ADD11C,0.2*%D10*X0Y0D02*X{}Y0D01*D11*X{}Y{}D03*", c(5.0), c(2.5), c(0.6)));
    let m = measure(&l, 1.0);
    assert!(close(m.gap.smallest_mm.unwrap(), 0.4));
    assert_eq!(m.smallest_track_mm, Some(0.2));
}

#[test]
fn what_touches_is_one_piece() {
    // A track that ends in a pad, and a second track 1 mm above. The pad is 1 mm wide, so it reaches up to 0.5 and
    // the second track (0.2 wide) down to 0.9: the gap is 0.4, and track to pad is no gap at all.
    let l = layer(&format!("%ADD10C,0.2*%%ADD11C,1.0*%D10*X0Y0D02*X{0}Y0D01*D11*X{0}Y0D03*D10*X0Y{1}D02*X{0}Y{1}D01*", c(5.0), c(1.0)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.4));
}

#[test]
fn a_pad_inside_a_filled_area_touches_it() {
    // A filled square from 0 to 2 mm and a pad of 0.2 mm at (1.7, 1), whose edge is 0.2 mm from the square's edge
    // on the inside. That is no gap: the pad lies in the copper.
    let square = format!("G36*X0Y0D02*X{0}Y0D01*X{0}Y{0}D01*X0Y{0}D01*X0Y0D01*G37*", c(2.0));
    let l = layer(&format!("%ADD10C,0.2*%{square}D10*X{}Y{}D03*", c(1.7), c(1.0)));
    let m = measure(&l, 1.0);
    assert_eq!((m.gap.smallest_mm, m.regions, m.flashes), (None, 1, 1));
    // The same pad outside, at x = 2.3: its edge is 2.3 - 0.1 - 2 = 0.2 from the square.
    let l = layer(&format!("%ADD10C,0.2*%{square}D10*X{}Y{}D03*", c(2.3), c(1.0)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.2));
}

#[test]
fn a_rounded_pad_as_kicad_writes_it() {
    // KiCad's macro for a rectangle with round corners: a box through four corner points, a circle of radius $1 on
    // each and a bar of width 2 x $1 between them. With corners at (+-0.5, +-0.25) and radius 0.25 the pad reaches
    // 0.75 to the right. A circle of 0.2 mm at x = 1.5 leaves 1.5 - 0.75 - 0.1 = 0.65.
    let am = "%AMRoundRect*\n0 Rectangle with rounded corners*\n0 $1 Rounding radius*\n4,1,4,$2,$3,$4,$5,$6,$7,$8,$9,$2,$3,0*\n1,1,$1+$1,$2,$3*\n1,1,$1+$1,$4,$5*\n1,1,$1+$1,$6,$7*\n1,1,$1+$1,$8,$9*\n20,1,$1+$1,$2,$3,$4,$5,0*\n20,1,$1+$1,$4,$5,$6,$7,0*\n20,1,$1+$1,$6,$7,$8,$9,0*\n20,1,$1+$1,$8,$9,$2,$3,0*%";
    let ad = "%ADD10RoundRect,0.25X-0.5X0.25X-0.5X-0.25X0.5X-0.25X0.5X0.25X0*%%ADD11C,0.2*%";
    let l = layer(&format!("{am}{ad}D10*X0Y0D03*D11*X{}Y0D03*", c(1.5)));
    let Aperture::Macro { parts, exact, .. } = &l.apertures[&10] else { panic!("no macro") };
    assert!(*exact);
    assert_eq!(parts.len(), 9);
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.65));
    // Past the corner: the corner circle has its centre at (0.5, 0.25). A circle at (1.25, 1.0) is
    // hypot(0.75, 0.75) from it, less 0.25 and 0.1.
    let l = layer(&format!("{am}{ad}D10*X0Y0D03*D11*X{}Y{}D03*", c(1.25), c(1.0)));
    assert!(close(measure(&l, 1.0).gap.smallest_mm.unwrap(), 0.75f64.hypot(0.75) - 0.35));
}

#[test]
fn macro_arithmetic() {
    // $3 = $1 x 2 + $2 / 4 = 0.5 x 2 + 1 / 4 = 1.25 is the diameter of the circle; brackets: (1 + 1) x 0.5 = 1 its x.
    let l = layer("%AMM*$3=$1x2+$2/4*1,1,$3,(1+1)x0.5,-$2*%%ADD10M,0.5X1*%D10*X0Y0D03*");
    assert_eq!(l.apertures[&10], Aperture::Macro { name: "M".into(), parts: vec![gerber::Part::Circle { at: P::new(1.0, -1.0), d_mm: 1.25 }], exact: true });
    // A piece that clears, and a division by zero, make the macro inexact instead of wrong.
    let l = layer("%AMN*1,1,1,0,0*1,0,0.5,0,0*%%AMZ*1,1,1/0,0,0*%%ADD10N*%%ADD11Z*%D10*X0Y0D03*");
    assert!(matches!(&l.apertures[&10], Aperture::Macro { exact: false, parts, .. } if parts.len() == 1));
    assert!(matches!(&l.apertures[&11], Aperture::Macro { exact: false, parts, .. } if parts.is_empty()));
    assert!(!measure(&l, 0.5).gap.exact);
}

#[test]
fn a_full_circle_keeps_its_area() {
    // One arc all the way round, radius 5 mm, as an outline. The short lines are chords, so the area is at most
    // pi r^2; and no chord leaves the arc by more than the tolerance t, so it is at least pi (r - t)^2.
    let mut b = Board::default();
    b.add("b-Edge_Cuts.gbr", &g(&format!("%ADD10C,0.1*%G75*D10*X{0}Y0D02*G03*X{0}Y0I-{0}J0D01*", c(5.0))));
    let r = check(&b, &Rules::default());
    let o = r.outline.unwrap();
    let (pi, t) = (std::f64::consts::PI, geom::ARC_TOLERANCE_MM);
    let a = o.area_mm2.unwrap();
    assert!(a <= pi * 25.0 && a >= pi * (5.0 - t) * (5.0 - t), "{a}");
    assert!(o.closed && o.loops == 1);
    assert!((o.width_mm - 10.0).abs() <= 2.0 * t && (o.height_mm - 10.0).abs() <= 2.0 * t);
}

#[test]
fn arcs_stay_on_their_circle() {
    // A quarter turn counterclockwise from (1, 0) to (0, 1) about zero, in both ways of writing the centre.
    for (mode, offsets) in [("G75*", format!("I-{}J0", c(1.0))), ("G74*", format!("I{}J0", c(1.0)))] {
        let l = layer(&format!("%ADD10C,0.1*%{mode}D10*X{}Y0D02*G03*X0Y{}{offsets}D01*", c(1.0), c(1.0)));
        assert_eq!(l.arcs, 1);
        assert!(l.objects.len() > 8, "{mode}");
        let mut length = 0.0;
        for o in &l.objects {
            let Shape::Draw { from, to, .. } = o.shape else { panic!() };
            assert!((to.to(P::new(0.0, 0.0)) - 1.0).abs() < 1e-9 && to.x >= -1e-9 && to.y >= -1e-9, "{mode} {to:?}");
            length += from.to(to);
        }
        // The chords together are a little shorter than the arc, pi / 2, and never longer.
        assert!(length <= std::f64::consts::FRAC_PI_2 && length > std::f64::consts::FRAC_PI_2 - 0.001, "{mode} {length}");
    }
    // Clockwise the same ends go the long way round: three quarters, 3 pi / 2.
    let l = layer(&format!("%ADD10C,0.1*%G75*D10*X{0}Y0D02*G02*X0Y{0}I-{0}J0D01*", c(1.0)));
    let length: f64 = l.objects.iter().map(|o| if let Shape::Draw { from, to, .. } = o.shape { from.to(to) } else { 0.0 }).sum();
    assert!((length - 1.5 * std::f64::consts::PI).abs() < 0.002, "{length}");
}

#[test]
fn geometry_by_hand() {
    // Crossing lines are zero apart; parallel ones their offset; a point and a line the perpendicular.
    let p = P::new;
    assert_eq!(geom::seg_dist(p(0., 0.), p(2., 2.), p(0., 2.), p(2., 0.)).0, 0.0);
    assert_eq!(geom::seg_dist(p(0., 0.), p(4., 0.), p(1., 3.), p(2., 3.)).0, 3.0);
    assert_eq!(geom::seg_dist(p(0., 0.), p(4., 0.), p(7., 4.), p(7., 4.)).0, 5.0); // 3-4-5
    // Shoelace: a 3 x 2 rectangle has 6 mm2, and turned the other way round minus 6.
    let r = [p(0., 0.), p(3., 0.), p(3., 2.), p(0., 2.)];
    assert_eq!(geom::area_mm2(&r), 6.0);
    assert!(geom::inside(p(1., 1.), &r) && !geom::inside(p(4., 1.), &r) && !geom::inside(p(1., -1.), &r));
}

fn rectangle(w: f64, h: f64) -> String {
    format!("%ADD10C,0.1*%D10*X0Y0D02*X{0}Y0D01*X{0}Y{1}D01*X0Y{1}D01*X0Y0D01*", c(w), c(h))
}

#[test]
fn the_outline_of_a_board() {
    let mut b = Board::default();
    b.add("b.gko", &g(&rectangle(20.0, 10.0)));
    let r = check(&b, &Rules::default());
    let o = r.outline.as_ref().unwrap();
    assert!(o.closed);
    assert_eq!((o.width_mm, o.height_mm, o.area_mm2, o.loops), (20.0, 10.0, Some(200.0), 1));
    assert!(r.of("outline-open").is_empty());

    // The same without its last side: two ends meet nothing, and that stops the order.
    let mut b = Board::default();
    b.add("b.gko", &g(&format!("%ADD10C,0.1*%D10*X0Y0D02*X{0}Y0D01*X{0}Y{1}D01*X0Y{1}D01*", c(20.0), c(10.0))));
    let r = check(&b, &Rules::default());
    let o = r.outline.as_ref().unwrap();
    assert!(!o.closed);
    assert_eq!((o.open_count, o.area_mm2), (2, None));
    assert_eq!(r.of("outline-open")[0].level, Level::Stop);
    assert!(!r.may_order());

    // Ends 5 micrometres apart are one point (JOIN_MM is 10); ends 50 micrometres apart are not.
    for (off, closed) in [(0.005, true), (0.05, false)] {
        let mut b = Board::default();
        b.add("b.gko", &g(&format!("%ADD10C,0.1*%D10*X0Y0D02*X{0}Y0D01*X{0}Y{1}D01*X0Y{1}D01*X0Y{2}D01*", c(20.0), c(10.0), c(off))));
        assert_eq!(check(&b, &Rules::default()).outline.unwrap().closed, closed, "{off}");
    }

    // A cutout is a second loop; the area is that of the larger one.
    let mut b = Board::default();
    let hole = format!("X{0}Y{0}D02*X{1}Y{0}D01*X{1}Y{1}D01*X{0}Y{1}D01*X{0}Y{0}D01*", c(2.0), c(4.0));
    b.add("b.gko", &g(&format!("{}{hole}", rectangle(20.0, 10.0))));
    let o = check(&b, &Rules::default()).outline.unwrap();
    assert_eq!((o.loops, o.area_mm2, o.closed), (2, Some(200.0), true));
}

#[test]
fn excellon_numbers() {
    let lim = Limits::default();
    // Millimetres with decimal points.
    let d = excellon::read(b"M48\nMETRIC\nT1C0.300\nT2C1.000\n%\nG90\nG05\nT1\nX1.5Y2.25\nX-3.0Y0.0\nT2\nX10.0Y10.0\nM30\n", &lim).unwrap();
    assert_eq!(d.unit, Some(Unit::Mm));
    assert_eq!(d.tools[&1], 0.3);
    assert_eq!(d.hits.len(), 3);
    assert_eq!((d.hits[0].tool, d.hits[0].at), (1, P::new(1.5, 2.25)));
    assert_eq!((d.hits[2].tool, d.hits[2].at), (2, P::new(10.0, 10.0)));
    assert!(d.ended && !d.format_assumed);

    // Inches, zeros at the FRONT written (LZ), 2 and 4 digits: 0125 is 01.25 inch, so 31.75 mm.
    // The tool is 0.0135 inch: 0.3429 mm.
    let d = excellon::read(b"M48\nINCH,LZ\nT01C0.0135\n%\nT01\nX0125Y01\nM30\n", &lim).unwrap();
    assert!((d.tools[&1] - 0.0135 * 25.4).abs() < 1e-12);
    assert_eq!(d.hits[0].at, P::new(1.25 * 25.4, 1.0 * 25.4));
    assert!(d.format_assumed);

    // Zeros at the END written (TZ): 0125 is 0.0125 inch, so 0.3175 mm.
    let d = excellon::read(b"M48\nINCH,TZ\nT01C0.0135\n%\nT01\nX0125Y-10000\nM30\n", &lim).unwrap();
    assert!((d.hits[0].at.x - 0.0125 * 25.4).abs() < 1e-12 && (d.hits[0].at.y + 25.4).abs() < 1e-12);

    // The digits said in the file, as Altium and KiCad do it: 4 and 4 in a comment, 3 and 3 as a picture.
    let d = excellon::read(b";FILE_FORMAT=4:4\nM48\nMETRIC,TZ\n;TYPE=PLATED\nT1C0.5\n%\nT1\nX00125000Y00010000\nM30\n", &lim).unwrap();
    assert_eq!((d.hits[0].at, d.plated, d.format_assumed), (P::new(12.5, 1.0), Some(true), false));
    let d = excellon::read(b"M48\n; #@! TF.FileFunction,NonPlated,1,2,NPTH\nMETRIC,TZ,000.000\nT1C3.2\n%\nT1\nX012500Y001000\nM30\n", &lim).unwrap();
    assert_eq!((d.hits[0].at, d.plated, d.format_assumed), (P::new(12.5, 1.0), Some(false), false));

    // A coordinate keeps its last value when it is left out.
    let d = excellon::read(b"M48\nMETRIC\nT1C0.3\n%\nT1\nX1.0Y2.0\nX3.0\nY5.0\nM30\n", &lim).unwrap();
    assert_eq!(d.hits.iter().map(|h| h.at).collect::<Vec<_>>(), vec![P::new(1.0, 2.0), P::new(3.0, 2.0), P::new(3.0, 5.0)]);
}

#[test]
fn slots() {
    let lim = Limits::default();
    let d = excellon::read(b"M48\nMETRIC\nT1C0.8\n%\nT1\nX1.0Y1.0G85X4.0Y1.0\nG00X10.0Y10.0\nM15\nG01X12.0Y10.0\nG01X12.0Y13.0\nM16\nG05\nX20.0Y20.0\nM30\n", &lim).unwrap();
    assert_eq!(d.hits.len(), 4);
    assert_eq!((d.hits[0].at, d.hits[0].to), (P::new(1.0, 1.0), Some(P::new(4.0, 1.0))));
    assert_eq!((d.hits[1].at, d.hits[1].to), (P::new(10.0, 10.0), Some(P::new(12.0, 10.0))));
    assert_eq!((d.hits[2].at, d.hits[2].to), (P::new(12.0, 10.0), Some(P::new(12.0, 13.0))));
    assert_eq!((d.hits[3].at, d.hits[3].to), (P::new(20.0, 20.0), None));
}

fn two_layer_board() -> Board {
    let mut b = Board::default();
    b.add("b-Edge_Cuts.gbr", &g(&rectangle(20.0, 10.0)));
    // Two tracks 0.2 mm wide, 0.5 mm apart, and a pad of 1.6 mm at (15, 5).
    let copper = format!("%ADD10C,0.2*%%ADD11C,1.6*%D10*X{0}Y{1}D02*X{2}Y{1}D01*X{0}Y{3}D02*X{2}Y{3}D01*D11*X{4}Y{5}D03*", c(2.0), c(2.0), c(10.0), c(2.5), c(15.0), c(5.0));
    b.add("b-F_Cu.gbr", &g(&format!("%TF.FileFunction,Copper,L1,Top*%{copper}")));
    b.add("b-B_Cu.gbr", &g(&format!("%TF.FileFunction,Copper,L2,Bot*%{copper}")));
    b.add("b-F_Mask.gbr", &g(&format!("%ADD11C,1.7*%D11*X{}Y{}D03*", c(15.0), c(5.0))));
    b.add("b-B_Mask.gbr", &g(&format!("%ADD11C,1.7*%D11*X{}Y{}D03*", c(15.0), c(5.0))));
    b.add("b-F_Silkscreen.gbr", &g(&format!("%ADD10C,0.15*%D10*X{0}Y{0}D02*X{1}Y{0}D01*", c(1.0), c(3.0))));
    b.add("b-PTH.drl", b"M48\nMETRIC\nT1C0.300\nT2C0.800\n%\nT1\nX5.0Y7.0\nX6.0Y7.0\nT2\nX15.0Y5.0\nM30\n");
    b.add("readme.txt", b"Hello, this is the order.");
    b
}

#[test]
fn a_whole_board_with_nothing_wrong() {
    let b = two_layer_board();
    assert_eq!(b.layers.iter().map(|l| l.1).collect::<Vec<_>>(), vec![Role::Outline, Role::Copper(Side::Top), Role::Copper(Side::Bottom), Role::Mask(Side::Top), Role::Mask(Side::Bottom), Role::Silk(Side::Top)]);
    assert_eq!((b.drills.len(), b.skipped.clone(), b.unread.len()), (1, vec!["readme.txt".to_string()], 0));
    let r = check(&b, &Rules { track_mm: Some(0.15), gap_mm: Some(0.15), drill_mm: Some(0.3), hole_wall_mm: Some(0.5), ..Rules::default() });
    assert!(r.findings.is_empty(), "{:#?}", r.findings);
    assert!(r.may_order() && r.missing.is_empty());
    assert_eq!(r.copper.len(), 2);
    for (_, _, cu) in &r.copper {
        assert_eq!(cu.smallest_track_mm, Some(0.2));
        assert!(close(cu.gap.smallest_mm.unwrap(), 0.3));
    }
    // Drills 0.3 and 0.8 mm. The two small holes are 1 mm apart: 1 - 0.15 - 0.15 = 0.7 mm of board between them.
    assert_eq!((r.holes.smallest_mm, r.holes.largest_mm, r.holes.holes, r.holes.slots), (Some(0.3), Some(0.8), 3, 0));
    assert!(close(r.holes.least_wall_mm.unwrap(), 0.7));
    assert_eq!(r.holes.tools.iter().map(|t| (t.number, t.diameter_mm, t.holes)).collect::<Vec<_>>(), vec![(1, 0.3, 2), (2, 0.8, 1)]);
    assert!(r.lines().iter().any(|l| l.starts_with("outline   20.000 x 10.000 mm, closed")));
}

#[test]
fn limits_of_the_board_house_stop_the_order() {
    let b = two_layer_board();
    let r = check(&b, &Rules { track_mm: Some(0.25), gap_mm: Some(0.35), drill_mm: Some(0.4), drill_max_mm: Some(0.7), hole_wall_mm: Some(0.75), ..Rules::default() });
    assert_eq!(r.of("track-narrow").len(), 2);
    assert_eq!(r.of("gap-narrow").len(), 2);
    assert_eq!(r.of("gap-narrow")[0].at_mm.map(|p| (p.y * 1e6).round() / 1e6), Some(2.25));
    assert_eq!(r.of("drill-small").len(), 1);
    assert_eq!(r.of("drill-large").len(), 1);
    assert_eq!(r.of("hole-wall").len(), 1);
    assert!(!r.may_order());
    assert!(r.findings.windows(2).all(|w| w[0].level <= w[1].level));
    // A limit wider than the search says so, and proves nothing by silence.
    let r = check(&b, &Rules { gap_mm: Some(0.8), ..Rules::default() });
    assert_eq!(r.of("gap-look").len(), 2);
}

#[test]
fn layers_that_are_missing() {
    // Top copper alone: no outline (stop), no mask (look), no drill file (look), one side only (note).
    let mut b = Board::default();
    b.add("x.gtl", &g(&format!("%ADD10C,0.2*%D10*X0Y0D02*X{}Y0D01*", c(5.0))));
    let r = check(&b, &Rules::default());
    assert_eq!(r.missing, vec![Role::Outline, Role::Mask(Side::Top)]);
    assert_eq!((r.of("no-drill").len(), r.of("one-sided").len(), r.of("no-print").len()), (1, 1, 1));
    assert!(!r.may_order());
    // The same when the order says two layers: the bottom is missing.
    let r = check(&b, &Rules { copper_layers: Some(2), ..Rules::default() });
    assert!(r.missing.contains(&Role::Copper(Side::Bottom)));

    // Four layers by the bottom's own word, and layer 3 is not there.
    let line = format!("%ADD10C,0.2*%D10*X0Y0D02*X{}Y0D01*", c(5.0));
    let mut b = Board::default();
    for (name, f) in [("a", "Copper,L1,Top"), ("b", "Copper,L2,Inr"), ("d", "Copper,L4,Bot"), ("e", "Profile,NP")] {
        b.add(name, &g(&format!("%TF.FileFunction,{f}*%{line}")));
    }
    let r = check(&b, &Rules::default());
    assert!(r.missing.contains(&Role::Copper(Side::Inner(3))), "{:?}", r.missing);
    assert!(!r.missing.contains(&Role::Copper(Side::Inner(2))));

    // Nothing at all.
    let r = check(&Board::default(), &Rules::default());
    assert_eq!(r.missing, vec![Role::Outline, Role::Copper(Side::Top)]);
    // Two files for one layer.
    let mut b = Board::default();
    b.add("a.gtl", &g(&line));
    b.add("b.gtl", &g(&line));
    assert_eq!(check(&b, &Rules::default()).of("twice").len(), 1);
}

#[test]
fn what_a_file_is_for() {
    assert_eq!(Role::from_function("Copper,L1,Top"), Role::Copper(Side::Top));
    assert_eq!(Role::from_function("Copper,L3,Inr,Plane"), Role::Copper(Side::Inner(3)));
    assert_eq!(Role::from_function("Soldermask,Bot"), Role::Mask(Side::Bottom));
    assert_eq!(Role::from_function("Legend,Top"), Role::Silk(Side::Top));
    assert_eq!(Role::from_function("Profile,NP"), Role::Outline);
    assert_eq!(Role::from_function("Drawing"), Role::Other);
    for (name, role) in [
        ("board-F_Cu.gbr", Role::Copper(Side::Top)),
        ("board-B.Cu.gbr", Role::Copper(Side::Bottom)),
        ("board-In1_Cu.gbr", Role::Copper(Side::Inner(2))),
        ("board-In2.Cu.g3", Role::Copper(Side::Inner(3))),
        ("board-F_Silkscreen.gbr", Role::Silk(Side::Top)),
        ("board-B_SilkS.gbr", Role::Silk(Side::Bottom)),
        ("board-Edge_Cuts.gm1", Role::Outline),
        ("BOARD.GTL", Role::Copper(Side::Top)),
        ("board.gbs", Role::Mask(Side::Bottom)),
        ("board.gtp", Role::Paste(Side::Top)),
        ("board.GKO", Role::Outline),
        ("board.g2", Role::Copper(Side::Inner(2))),
    ] {
        assert_eq!(Role::from_name(name), Some(role), "{name}");
    }
    assert_eq!(Role::from_name("board.gbr"), None);
    assert_eq!(Role::from_name("notes.txt"), None);
    // KiCad's comment form of the attribute, and the file's own word before its name.
    let mut b = Board::default();
    b.add("something.gbl", b"G04 #@! TF.GenerationSoftware,KiCad,Pcbnew,8.0*\nG04 #@! TF.FileFunction,Copper,L1,Top*\n%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\nX0Y0D03*\nM02*\n");
    assert_eq!(b.layers[0].1, Role::Copper(Side::Top));
    assert_eq!(b.layers[0].2.software.as_deref(), Some("KiCad,Pcbnew,8.0"));
}

#[test]
fn a_drill_file_read_in_the_wrong_unit_shows() {
    // The board is 20 x 10 mm. The drill file says inches where millimetres were meant, so its holes at "5.0, 7.0"
    // land at 127 mm: outside the outline, and the order stops.
    let mut b = Board::default();
    b.add("b.gko", &g(&rectangle(20.0, 10.0)));
    b.add("b.gtl", &g(&format!("%ADD10C,0.2*%D10*X{0}Y{0}D02*X{1}Y{0}D01*", c(1.0), c(5.0))));
    b.add("b.drl", b"M48\nINCH\nT1C0.012\n%\nT1\nX5.0Y7.0\nX1.0Y1.0\nM30\n");
    let r = check(&b, &Rules::default());
    assert_eq!(r.holes.outside_outline, 2);
    assert_eq!(r.of("holes-outside")[0].level, Level::Stop);
    // Copper past the edge is seen as well: a track to x = 25 on a board 20 wide reaches 5.1 mm beyond.
    let mut b = Board::default();
    b.add("b.gko", &g(&rectangle(20.0, 10.0)));
    b.add("b.gtl", &g(&format!("%ADD10C,0.2*%D10*X{0}Y{0}D02*X{1}Y{0}D01*", c(1.0), c(25.0))));
    let r = check(&b, &Rules::default());
    assert!(r.of("copper-outside")[0].text.contains("5.100 mm"), "{:?}", r.of("copper-outside"));
}

#[test]
fn holes_that_overlap_and_tools_without_a_size() {
    let mut b = Board::default();
    // Two holes of 1 mm, 0.6 mm apart: they overlap by 0.4. T3 is used and never given a diameter.
    b.add("b.drl", b"M48\nMETRIC\nT1C1.0\nT2C0.5\n%\nT1\nX0.0Y0.0\nX0.6Y0.0\nT3\nX9.0Y9.0\nM30\n");
    let r = check(&b, &Rules::default());
    assert!(close(r.holes.least_wall_mm.unwrap(), -0.4));
    assert_eq!((r.of("holes-overlap").len(), r.of("tool-undefined").len(), r.of("tool-unused").len()), (1, 1, 1));
}

#[test]
fn old_ways_of_writing_are_read() {
    // G54 before the aperture, G71 for millimetres, and coordinates that repeat the last operation.
    let l = gerber::read(b"%FSLAX33Y33*%G71*%ADD10C,0.2*%G54D10*G01X0Y0D02*X1000Y0D01*X1000Y1000*X0Y1000*M02*", &Limits::default()).unwrap();
    assert_eq!(l.objects.len(), 3);
    assert_eq!(l.objects[2].shape, Shape::Draw { from: P::new(1.0, 1.0), to: P::new(0.0, 1.0), aperture: 10 });
    assert!(l.notes.is_empty(), "{:?}", l.notes);
}

#[test]
fn what_is_not_read_is_said() {
    // Clear shapes, step and repeat, a negative image, an include: each is named, and the gap is marked not exact.
    let l = layer(&format!("%ADD10C,0.2*%%IPNEG*%%SRX3Y2I5.0J4.0*%%IFother.gbr*%D10*X0Y0D02*X{}Y0D01*%LPC*%X0Y0D03*%SR*%", c(5.0)));
    let texts: Vec<&str> = l.notes.iter().filter(|n| n.not_read).map(|n| n.text.as_str()).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("include")) && texts.iter().any(|t| t.contains("step and repeat")) && texts.iter().any(|t| t.contains("negative")));
    let m = measure(&l, 0.5);
    assert!(!m.gap.exact);
    assert!(m.gap.why.iter().any(|w| w.contains("clear shapes")));
    let mut b = Board::default();
    b.add("b.gtl", &g(&format!("%ADD10C,0.2*%%LPC*%D10*X0Y0D02*X{}Y0D01*", c(5.0))));
    assert_eq!(check(&b, &Rules::default()).of("not-exact").len(), 1);
    // A negative image is usual for a solder mask and says nothing there. On copper the measures are not exact.
    let mut b = Board::default();
    let negative = g(&format!("%TF.FilePolarity,Negative*%%ADD10C,0.2*%D10*X0Y0D02*X{}Y0D01*", c(5.0)));
    b.add("b.gts", &negative);
    assert!(b.layers[0].2.negative);
    assert!(check(&b, &Rules::default()).of("not-exact").is_empty());
    b.add("b.gtl", &negative);
    assert_eq!(check(&b, &Rules::default()).of("not-exact").len(), 1);
    // One copy each way is no repeat, and nothing is said.
    let l = layer("%ADD10C,0.2*%%SRX1Y1I0J0*%D10*X0Y0D03*");
    assert!(l.notes.is_empty(), "{:?}", l.notes);
    // A file without its end is said too.
    let mut b = Board::default();
    b.add("b.gtl", b"%FSLAX46Y46*%%MOMM*%%ADD10C,0.2*%D10*X0Y0D03*");
    assert_eq!(check(&b, &Rules::default()).of("no-end").len(), 1);
}
