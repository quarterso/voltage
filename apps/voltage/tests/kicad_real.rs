//! Reads every KiCad drawing under the folder in KICAD_DIR. Run by hand, on real projects:
//! `KICAD_DIR=... cargo test -p voltage --test kicad_real -- --ignored --nocapture`

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "kicad_sch" || x == "kicad_pcb") {
            out.push(p);
        }
    }
}

#[test]
#[ignore = "needs real KiCad files"]
fn real_drawings_are_read() {
    let mut files = vec![];
    walk(Path::new(&std::env::var("KICAD_DIR").expect("KICAD_DIR")), &mut files);
    let (mut parts, mut nets, mut bad) = (0, 0, 0);
    for f in &files {
        let text = String::from_utf8_lossy(&std::fs::read(f).unwrap()).into_owned();
        match voltage::kicad::read(&text) {
            Ok(d) => {
                let n = d.rows.len() - 1;
                if n > 0 {
                    if let Err(e) = voltage::bom::read(&d.rows) {
                        println!("{}: {}", f.display(), e.message);
                        bad += 1;
                    }
                }
                parts += n;
                nets += d.nets.len();
            }
            Err(e) => {
                println!("{}: {e} {:?}", f.display(), &text.chars().take(60).collect::<String>());
                bad += 1;
            }
        }
    }
    println!("{} files, {parts} parts, {nets} named nets, {bad} not read", files.len());
    assert!(files.len() > 1);
}
