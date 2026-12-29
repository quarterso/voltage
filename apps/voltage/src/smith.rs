//! The Smith chart, as a picture in SVG: reflections of a measured file, or the way that a matching network goes.
//!
//! A point of the chart is the reflection G = (z - 1) / (z + 1) of an impedance z = Z / Z0, so that a match is the middle and
//! everything that loses power lies within the circle. The lines of one resistance r are circles around r / (r + 1) with the
//! radius 1 / (r + 1); those of one reactance x are circles around 1 + j / x with the radius 1 / x.

use quarter_report::text;

/// The middle of the picture and the radius of the chart.
const MID: f64 = 350.;
const R: f64 = 300.;
const COLOURS: [&str; 4] = ["#1a5fd0", "#c8372d", "#1d8348", "#8e44ad"];

pub struct Line {
    pub name: String,
    /// Reflections, real and imaginary.
    pub points: Vec<(f64, f64)>,
    /// Points with a word beside them: which one, and the word.
    pub marks: Vec<(usize, String)>,
}

/// The reflection of an impedance against `z0`.
pub fn reflection(z: (f64, f64), z0: f64) -> (f64, f64) {
    let (a, b, c) = (z.0 - z0, z.0 + z0, z.1);
    let d = b * b + c * c;
    ((a * b + c * c) / d, (c * b - a * c) / d)
}

/// The impedance behind a reflection. None at an open end.
pub fn impedance(g: (f64, f64), z0: f64) -> Option<(f64, f64)> {
    let d = (1. - g.0).powi(2) + g.1 * g.1;
    (d > 1e-12).then(|| (z0 * (1. - g.0 * g.0 - g.1 * g.1) / d, z0 * 2. * g.1 / d))
}

/// "48.2 + j3.1 Ω".
pub fn ohms(z: (f64, f64)) -> String {
    format!("{} {} j{}", text(z.0, "").trim(), if z.1 < 0. { "-" } else { "+" }, text(z.1.abs(), "Ω"))
}

fn safe(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn at(g: (f64, f64)) -> (f64, f64) {
    (MID + R * g.0, MID - R * g.1)
}

/// The picture. `notes` stand under the chart, one line each.
pub fn svg(title: &str, z0: f64, lines: &[Line], notes: &[String]) -> String {
    let high = 740 + 22 * (lines.len() + notes.len());
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 700 {high}\" font-family=\"sans-serif\" font-size=\"13\"><title>{0}</title><rect width=\"700\" height=\"{high}\" fill=\"#fff\"/><clipPath id=\"c\"><circle cx=\"{MID}\" cy=\"{MID}\" r=\"{R}\"/></clipPath><text x=\"24\" y=\"28\" font-size=\"16\">{0}</text><g fill=\"none\" stroke=\"#c4c8ce\" clip-path=\"url(#c)\">", safe(title));
    for r in [0.2, 0.5, 1., 2., 5.] {
        o += &format!("<circle cx=\"{:.2}\" cy=\"{MID}\" r=\"{:.2}\"/>", MID + R * r / (r + 1.), R / (r + 1.));
        o += &format!("<circle cx=\"{0}\" cy=\"{1:.2}\" r=\"{2:.2}\"/><circle cx=\"{0}\" cy=\"{3:.2}\" r=\"{2:.2}\"/>", MID + R, MID - R / r, R / r, MID + R / r);
    }
    o += &format!("<path d=\"M{} {MID}H{}\"/></g><circle cx=\"{MID}\" cy=\"{MID}\" r=\"{R}\" fill=\"none\" stroke=\"#5b6068\"/><g fill=\"#5b6068\" font-size=\"11\">", MID - R, MID + R);
    for r in [0.2, 0.5, 1., 2., 5.] {
        let (x, y) = at(reflection((r, 0.), 1.));
        o += &format!("<text x=\"{:.2}\" y=\"{:.2}\">{}</text>", x + 3., y - 4., text(r * z0, "Ω"));
        for s in [1., -1.] {
            let g = reflection((0., s * r), 1.);
            let (x, y) = at((g.0 * 1.08, g.1 * 1.05));
            o += &format!("<text x=\"{x:.2}\" y=\"{y:.2}\" text-anchor=\"middle\">{}j{}</text>", if s < 0. { "-" } else { "" }, text(r * z0, "Ω"));
        }
    }
    o += "</g>";
    for (i, l) in lines.iter().enumerate() {
        let c = COLOURS[i % COLOURS.len()];
        let way: Vec<String> = l.points.iter().map(|g| at(*g)).map(|(x, y)| format!("{x:.2},{y:.2}")).collect();
        o += &format!("<polyline points=\"{}\" fill=\"none\" stroke=\"{c}\" stroke-width=\"2\"/>", way.join(" "));
        for (k, word) in &l.marks {
            let Some(g) = l.points.get(*k) else { continue };
            let (x, y) = at(*g);
            // On the right side the word stands to the left of its point, so that it stays in the picture.
            let (dx, anchor) = if g.0 > 0.35 { (-8., "end") } else { (8., "start") };
            o += &format!("<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"4\" fill=\"{c}\"/><text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"{anchor}\" stroke=\"#fff\" stroke-width=\"3\" paint-order=\"stroke\">{}</text>", x + dx, y - 7., safe(word));
        }
        let y = 706 + 22 * i;
        o += &format!("<path d=\"M24 {}h22\" stroke=\"{c}\" stroke-width=\"2\"/><text x=\"54\" y=\"{y}\">{}</text>", y - 4, safe(&l.name));
    }
    for (i, n) in notes.iter().enumerate() {
        o += &format!("<text x=\"24\" y=\"{}\">{}</text>", 706 + 22 * (lines.len() + i), safe(n));
    }
    o + "</svg>\n"
}

/// Writes a picture that is not there yet, or any with `force`.
pub fn write(file: &std::path::Path, picture: &str, force: bool) -> Result<(), String> {
    use std::io::Write;
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return Err(format!("{} does not end with .svg", file.display()));
    }
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(file).and_then(|mut f| f.write_all(picture.as_bytes())).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} was not written: it is there already. Use --force to replace it, or name another file", file.display()),
        _ => format!("{} was not written: {e}", file.display()),
    })
}
