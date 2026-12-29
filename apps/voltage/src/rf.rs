//! What an RF engineer does every day with the file of a network analyser: hold it against a mask.
//!
//! `voltage rf FILE.s2p --mask rf.txt` reads a Touchstone file ([`touchstone`]) and judges return loss, VSWR, gain,
//! flatness, isolation, the bands of a filter and stability ([`judge`]) against the lines of a mask ([`mask`]). With
//! `--against` it compares two files, measured and simulated. A CSV of an analyser's phase noise is held against the same
//! kind of mask, with its integrated noise and jitter ([`noise`]). [`out`] writes the page, the workbook, words and JSON.

pub mod judge;
pub mod mask;
pub mod noise;
pub mod out;
pub mod touchstone;

use std::io::Write;
use std::path::{Path, PathBuf};

use mask::Mask;
use touchstone::Network;

pub enum Content {
    Network(Network),
    Noise(noise::PhaseNoise),
}

/// One file with its mask, judged.
pub struct Run {
    pub name: String,
    pub content: Content,
    /// The second file of a comparison.
    pub other: Option<(String, Network)>,
    pub mask: Mask,
    pub found: Vec<judge::Found>,
    /// Every file that the result is made of, with its SHA-256.
    pub sources: Vec<(String, String)>,
}

/// A file that was read: its name, and what is in it.
pub type Read<'a> = (&'a str, &'a [u8]);

/// Reads and judges. Nothing is written.
pub fn run(file: Read, other: Option<Read>, mask_file: Option<Read>, carrier: Option<f64>) -> Result<Run, String> {
    let sum = |f: Read| (f.0.to_string(), quarter_report::sha256(f.1));
    let mut sources = vec![sum(file)];
    let mut mask = match mask_file {
        Some(m) => {
            let text = std::str::from_utf8(m.1).map_err(|_| format!("{} is not a UTF-8 file, so nothing was checked. Save it as UTF-8", m.0))?;
            mask::read(text).map_err(|e| format!("{} has errors, so nothing was checked:\n{e}", m.0))?
        }
        None => Mask::default(),
    };
    let bad = |name: &str, e: String| format!("{name} was not read: {e}");
    let network = touchstone::is_one(file.0);
    let content = if network {
        Content::Network(touchstone::read(file.0, file.1).map_err(|e| bad(file.0, e))?)
    } else {
        Content::Noise(noise::read(file.1).map_err(|e| bad(file.0, e))?)
    };
    if carrier.is_some() && network {
        return Err("--carrier belongs to a phase noise file, and this is a Touchstone file".into());
    }
    mask.carrier = carrier.or(mask.carrier);
    let other = match other {
        Some(_) if !network => return Err("--against compares two Touchstone files, and the first one is none".into()),
        Some(o) if !touchstone::is_one(o.0) => return Err(format!("{} is no Touchstone file by its name, such as filter.s2p", o.0)),
        Some(o) => {
            sources.push(sum(o));
            Some((o.0.to_string(), touchstone::read(o.0, o.1).map_err(|e| bad(o.0, e))?))
        }
        None => None,
    };
    sources.extend(mask_file.map(sum));
    let mut found = match &content {
        Content::Network(n) => judge::judge(n, other.as_ref().map(|o| &o.1), &mask),
        Content::Noise(p) => noise::judge(p, &mask),
    };
    // A file is always within any limit of itself: the name was typed twice, or the export was copied.
    if other.is_some() && sources[0].1 == sources[1].1 {
        for f in found.iter_mut().filter(|f| matches!(mask.lines[f.line].what, mask::What::Within(..) | mask::What::WithinPhase(..))) {
            f.answer = quarter_report::Answer::NotChecked(format!("{} and {} hold the same bytes, so a file was compared with itself.", sources[0].0, sources[1].0));
        }
    }
    Ok(Run { name: file.0.into(), content, other, mask, found, sources })
}

pub const USAGE: &str = "voltage rf FILE.s2p [--mask rf.txt] [--against OTHER.s2p] [--smith NEW.svg] [--to PAGE.html|TABLE.xlsx]... [--company NAME] [--json] [--force]\n         reads a Touchstone file (.s1p to .sNp) and holds it against a mask, one limit per line: S11 <= -10 dB 2.4..2.5 GHz, VSWR1 <= 2 2.4..2.5 GHz, flatness S21 <= 1 dB 2.4..2.5 GHz, stop band S21 <= -40 dB 3..6 GHz, isolation S31 >= 20 dB all, mu > 1 all; with --against, S21 within 0.5 dB 1..2 GHz compares two files\n       voltage rf PHASE-NOISE.csv [--mask pn.txt] [--carrier \"100 MHz\"] ...\n         the same for a phase noise curve (Offset (Hz), dBc/Hz, and spurs in dBc): L <= -120 dBc/Hz 10 kHz..1 MHz, spur <= -80 dBc all, jitter <= 1 ps 12 kHz..20 MHz; exit codes: 0 all passed, 2 could not run, 3 a limit failed, 5 something not checked";

/// Larger than any sweep. A file this long is a mistake, and would fill the memory.
const LARGEST: u64 = 512 << 20;

fn load(path: &Path) -> Result<(String, Vec<u8>), String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let about = std::fs::metadata(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?;
    if !about.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if about.len() > LARGEST {
        return Err(format!("{} is larger than {} MB", path.display(), LARGEST >> 20));
    }
    Ok((name, std::fs::read(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?))
}

/// `voltage rf`. Gives the exit code.
pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    match command(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{}.", e.trim_end_matches('.'));
            2
        }
    }
}

fn command(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut list, mut against, mut carrier) = (None::<PathBuf>, None::<PathBuf>, None::<PathBuf>, None);
    let mut smith = None::<PathBuf>;
    let (mut to, mut company, mut json, mut force) = (Vec::<PathBuf>::new(), String::new(), false, false);
    while let Some(a) = args.next() {
        let mut next = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--mask" => list = Some(next()?.into()),
            "--against" => against = Some(next()?.into()),
            "--carrier" => carrier = Some(mask::frequency(&next()?).ok().filter(|f| *f > 0.).ok_or("--carrier is a frequency with its unit, such as \"100 MHz\"")?),
            "--smith" => smith = Some(next()?.into()),
            "--company" => company = next()?,
            "--json" => json = true,
            "--force" => force = true,
            "--to" => {
                let f = PathBuf::from(next()?);
                let kind = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if !["html", "htm", "xlsx"].contains(&kind.as_str()) {
                    return Err(format!("{} ends with none of .html, .xlsx", f.display()));
                }
                to.push(f);
            }
            x if x.starts_with("--") || file.is_some() => return Err(format!("\"{x}\" is not known here. usage: {USAGE}")),
            _ => file = Some(a.into()),
        }
    }
    let file = file.ok_or_else(|| format!("usage: {USAGE}"))?;
    let main = load(&file)?;
    let (against, list) = (against.as_deref().map(load).transpose()?, list.as_deref().map(load).transpose()?);
    let r = run((&main.0, &main.1), against.as_ref().map(|f| (f.0.as_str(), f.1.as_slice())), list.as_ref().map(|f| (f.0.as_str(), f.1.as_slice())), carrier)?;
    let report = out::report(&r, &company);
    let picture = smith.as_ref().map(|_| chart(&r)).transpose()?;
    let mut pages = vec![];
    for f in &to {
        let xlsx = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
        pages.push((f, if xlsx { quarter_report::book::book(&report).map_err(|e| format!("{} was not written: {e}", f.display()))? } else { quarter_report::page::page(&report).into_bytes() }));
    }
    // The verdict first: a file that cannot be written must not hide it.
    if json {
        println!("{:#}", out::json(&r, &report));
    } else {
        print!("{}", out::words(&r, &report));
    }
    let mut written = true;
    for (f, bytes) in pages {
        let mut open = std::fs::OpenOptions::new();
        // A file that is there already may have been handed in.
        if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        if let Err(e) = open.open(f).and_then(|mut o| o.write_all(&bytes)) {
            let there = e.kind() == std::io::ErrorKind::AlreadyExists;
            eprintln!("{} was not written: {}.", f.display(), if there { "it is there already, and may have been handed in. Use --force to replace it, or name another file".into() } else { e.to_string() });
            written = false;
        }
    }
    if let (Some(f), Some(p)) = (&smith, &picture) {
        if let Err(e) = crate::smith::write(f, p, force) {
            eprintln!("{e}.");
            written = false;
        }
    }
    Ok(if written { report.exit_code() } else { 2 })
}

/// The reflection of each port on a Smith chart, up to four of them, with the point of the least reflection and its impedance.
fn chart(r: &Run) -> Result<String, String> {
    use crate::smith::{impedance, ohms, svg, Line};
    let Content::Network(n) = &r.content else { return Err("--smith is for a Touchstone file: a phase noise curve has no reflection".into()) };
    let z0 = n.reference.first().copied().unwrap_or(50.);
    if n.reference.iter().any(|z| (z / z0 - 1.).abs() > 1e-9) {
        return Err("the ports have different reference resistances, and one Smith chart is around one of them".into());
    }
    let hz = |k: usize| quarter_report::text(n.freq[k], "Hz");
    let mut lines = vec![];
    let mut empty = vec![];
    for p in 1..=n.ports.min(4) {
        if n.is_empty_at(p, p) {
            empty.push(format!("S{p}{p}"));
            continue;
        }
        let points: Vec<(f64, f64)> = (0..n.freq.len()).map(|k| { let s = n.at(k, p, p); (s.re, s.im) }).collect();
        let Some(best) = (0..points.len()).min_by(|a, b| points[*a].0.hypot(points[*a].1).total_cmp(&points[*b].0.hypot(points[*b].1))) else { continue };
        let z = impedance(points[best], z0).map_or("open".into(), ohms);
        lines.push(Line { name: format!("S{p}{p}, {} to {}. Least at {}: {z}", hz(0), hz(points.len() - 1), hz(best)), points, marks: vec![(0, hz(0)), (best, format!("S{p}{p} {}", hz(best)))] });
    }
    if lines.is_empty() {
        return Err("no port has a reflection in this file, so there is nothing to draw".into());
    }
    let mut notes = vec![format!("Around {}, the reference of the file.", quarter_report::text(z0, "Ω"))];
    if n.ports > 4 {
        notes.push(format!("The first 4 of {} ports are drawn.", n.ports));
    }
    if !empty.is_empty() {
        notes.push(format!("Not drawn, since the analyser did not measure it: {}.", empty.join(", ")));
    }
    Ok(svg(&r.name, z0, &lines, &notes))
}
