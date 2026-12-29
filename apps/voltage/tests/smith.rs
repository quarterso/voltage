//! The Smith chart (row 175) and the signed report of a converter (row 168), through the commands.

use std::path::PathBuf;
use voltage::smith::{impedance, reflection};

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Folder {
        let d = std::env::temp_dir().join(format!("voltage-smith-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Folder(d)
    }
    fn at(&self, n: &str) -> String {
        self.0.join(n).display().to_string()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn calc(words: &[&str]) -> (String, i32) {
    voltage::calc::cli::cli(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

fn rf(words: &[&str]) -> i32 {
    voltage::rf::cli(words.iter().map(|s| s.to_string()))
}

/// The points of the lines of a picture, as reflections again: the chart has its middle at 350, 350 and the radius 300.
fn lines(svg: &str) -> Vec<Vec<(f64, f64)>> {
    svg.split("<polyline points=\"").skip(1).map(|s| s.split('"').next().unwrap().split(' ').map(|p| { let (x, y) = p.split_once(',').unwrap(); ((x.parse::<f64>().unwrap() - 350.) / 300., (350. - y.parse::<f64>().unwrap()) / 300.) }).collect()).collect()
}

fn near(a: (f64, f64), b: (f64, f64)) {
    // Two digits behind the point of a pixel.
    assert!((a.0 - b.0).hypot(a.1 - b.1) < 5e-5, "{a:?} is not {b:?}");
}

#[test]
fn an_impedance_and_its_reflection() {
    near(reflection((50., 0.), 50.), (0., 0.));
    near(reflection((0., 0.), 50.), (-1., 0.));
    near(reflection((0., 50.), 50.), (0., 1.));
    // (100 + j50 - 50) / (100 + j50 + 50) = (50 + j50) / (150 + j50) = 0.4 + j0.2
    near(reflection((100., 50.), 50.), (0.4, 0.2));
    let z = impedance((0.4, 0.2), 50.).unwrap();
    assert!((z.0 - 100.).abs() < 1e-9 && (z.1 - 50.).abs() < 1e-9);
    assert_eq!(impedance((1., 0.), 50.), None);
}

/// Both ways of a match start at the load and end where the source wants them: at the conjugate of its own impedance.
#[test]
fn a_match_goes_from_the_load_to_the_source() {
    let d = Folder::new("match");
    for (i, (rs, xs, rl, xl)) in [(50., 0., 20., -30.), (50., 0., 200., 75.), (50., 10., 20., -30.), (25., -5., 300., 0.)].into_iter().enumerate() {
        let f = d.at(&format!("{i}.svg"));
        let (text, code) = calc(&["lmatch", "frequency=915MHz", &format!("resistance-of-the-source={rs}"), &format!("reactance-of-the-source={xs}"), &format!("resistance-of-the-load={rl}"), &format!("reactance-of-the-load={xl}"), "--smith", &f]);
        assert_eq!(code, 0, "{text}");
        let l = lines(&std::fs::read_to_string(&f).unwrap());
        assert_eq!(l.len(), 2);
        for way in &l {
            near(way[0], reflection((rl, xl), rs));
            near(*way.last().unwrap(), reflection((rs, -xs), rs));
            assert!(way.iter().all(|g| g.0.hypot(g.1) < 1.), "parts that lose nothing stay within the circle");
        }
    }
}

#[test]
fn the_reflections_of_a_file() {
    let d = Folder::new("file");
    std::fs::write(d.at("a.s1p"), "# GHz S RI R 50\n1 0.5 0\n2 0.1 0.1\n3 0 -0.5\n").unwrap();
    let (s1p, svg) = (d.at("a.s1p"), d.at("a.svg"));
    assert_eq!(rf(&[&s1p, "--smith", &svg]), 0);
    let text = std::fs::read_to_string(&svg).unwrap();
    let l = lines(&text);
    assert_eq!(l.len(), 1);
    for (a, b) in l[0].iter().zip([(0.5, 0.), (0.1, 0.1), (0., -0.5)]) {
        near(*a, b);
    }
    // 50 (1 - 0.02) / (0.81 + 0.01) = 59.76, 50 x 0.2 / 0.82 = 12.2
    assert!(text.contains("Least at 2.00 GHz: 59.8 + j12.2 Ω"), "{text}");
    // It is not written over, and what has no chart says so.
    assert_eq!(rf(&[&s1p, "--smith", &svg]), 2);
    assert_eq!(rf(&[&s1p, "--smith", &svg, "--force"]), 0);
    assert_eq!(rf(&[&s1p, "--smith", &d.at("a.png")]), 2);
    let noise = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/rf/oscillator.csv");
    assert_eq!(rf(&[noise, "--smith", &d.at("n.svg")]), 2);
    assert_eq!(calc(&["divider", "--smith", &d.at("d.svg")]).1, 2);
    assert_eq!(calc(&["lmatch", "--smith"]).1, 2);
}

/// The names and the statement stand on the page and in the workbook, and change no result.
#[test]
fn a_converter_report_that_is_signed() {
    let d = Folder::new("signed");
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/converter");
    let run = |a: &[&str]| voltage::converter::cli(a.iter().map(|s| s.to_string()));
    std::fs::write(d.at("signoff.txt"), "Prepared by: Ana Made-Up | 2026-12-22\nChecked by: Ben Made-Up\nStatement: Measured on bench 2 with the meters of the list.\n").unwrap();
    let (sign, page) = (d.at("signoff.txt"), d.at("p.html"));
    // One limit of the example fails, signed or not.
    assert_eq!(run(&[example, "--sign", &sign, "--to", &page, "--to", &d.at("b.xlsx")]), 3);
    let text = std::fs::read_to_string(&page).unwrap();
    for w in ["Ana Made-Up", "2026-12-22", "Ben Made-Up", "Approved by", "Measured on bench 2 with the meters of the list.", "Voltage does not know who typed them"] {
        assert!(text.contains(w), "{w}");
    }
    // A wrong date, a name that may be cut, or a file that is not there: no page at all.
    let bad = d.at("bad.txt");
    for t in ["Prepared by: Ana | 2026-02-30\n", "Prepared by: An", "Owner: Ana\n", ""] {
        std::fs::write(&bad, t).unwrap();
        assert_eq!(run(&[example, "--sign", &bad, "--to", &d.at("none.html")]), 2, "{t}");
    }
    assert_eq!(run(&[example, "--sign", &d.at("no.txt"), "--to", &d.at("none.html")]), 2);
    assert!(!d.0.join("none.html").exists());
}
