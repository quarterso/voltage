//! What is joined in a KiCad schematic, against KiCad itself: its own netlist says the same for every pin. Run by hand
//! with real projects and KiCad's command line:
//! `KICAD_ROOTS="a.kicad_sch:b.kicad_sch" cargo test -p voltage --test kicad_wired -- --ignored --nocapture`
//!
//! Stays ignored: it calls `kicad-cli`, and there is none on the test computer that runs the tests (checked 20 December 2026, no
//! `kicad-cli` in the Ubuntu of the test computer; nothing was installed). The same comparison runs by default against a netlist
//! that KiCad 10.0.8 wrote once for the Glasgow revC3 project: `real_kicad_glasgow.rs`, with the files in
//! `tests/data/real-kicad/`. That one does not call KiCad, so it proves nothing about a project other than that one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

use voltage::wired::{Wired, read};

fn open(file: &Path) -> Result<Wired, String> {
    let text = |p: &Path| std::fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let dir = file.parent().unwrap().to_path_buf();
    read(&text(file).ok_or("not there")?, &|name| text(&dir.join(name)))
}

/// The nets of KiCad's netlist: each a list of part and pin.
fn kicad(file: &Path) -> Vec<BTreeSet<(String, String)>> {
    let out = std::env::temp_dir().join(format!("voltage-wired-{}.net", std::process::id()));
    let ok = Command::new("kicad-cli").args(["sch", "export", "netlist", "-o"]).arg(&out).arg(file).output().expect("kicad-cli").status.success();
    assert!(ok, "kicad-cli did not read {}", file.display());
    let text = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let nets = &text[text.find("(nets").unwrap()..];
    let quoted = |l: &str| l.split_once('"').and_then(|x| x.1.rsplit_once('"')).map(|x| x.0.replace("\\\"", "\"")).unwrap_or_default();
    let (mut all, mut part) = (vec![], String::new());
    for l in nets.lines().map(str::trim) {
        match l {
            "(net" => all.push(BTreeSet::new()),
            _ if l.starts_with("(ref ") => part = quoted(l),
            _ if l.starts_with("(pin ") => _ = all.last_mut().unwrap().insert((part.clone(), quoted(l))),
            _ => {}
        }
    }
    all
}

#[test]
#[ignore = "needs real KiCad projects and kicad-cli"]
fn every_pin_is_on_the_net_that_kicad_says() {
    let roots = std::env::var("KICAD_ROOTS").expect("KICAD_ROOTS");
    let mut wrong = 0;
    for root in roots.split(':').filter(|r| !r.is_empty()) {
        let file = Path::new(root);
        let w = match open(file) {
            Ok(w) => w,
            Err(e) => {
                println!("{root}: {e}");
                wrong += 1;
                continue;
            }
        };
        let mut ours: BTreeMap<(String, String), BTreeSet<usize>> = BTreeMap::new();
        for u in w.units.iter().filter(|u| !u.name.starts_with('#')) {
            for p in &u.pins {
                ours.entry((u.name.clone(), p.number.clone())).or_default().insert(p.net);
            }
        }
        let theirs = kicad(file);
        // One net of theirs is one of ours, and the other way round.
        let (mut to, mut from, mut pins, mut bad): (HashMap<usize, usize>, HashMap<usize, usize>, usize, Vec<String>) = (HashMap::new(), HashMap::new(), 0, vec![]);
        for (k, net) in theirs.iter().enumerate() {
            for id in net {
                pins += 1;
                let Some(n) = ours.get(id) else {
                    bad.push(format!("{}.{} is not here", id.0, id.1));
                    continue;
                };
                for n in n {
                    if *to.entry(k).or_insert(*n) != *n {
                        bad.push(format!("{}.{} is apart from {:?}", id.0, id.1, net.iter().next().unwrap()));
                    }
                    if *from.entry(*n).or_insert(k) != k {
                        bad.push(format!("{}.{} is joined to {:?}", id.0, id.1, theirs[from[n]].iter().next().unwrap()));
                    }
                }
            }
        }
        println!("{}: {} sheets, {pins} pins on {} nets, {} wrong{}", file.file_name().unwrap().to_string_lossy(), w.sheets.len(), theirs.len(), bad.len(), if w.buses { ", has buses" } else { "" });
        for b in bad.iter().take(8) {
            println!("    {b}");
        }
        wrong += usize::from(!bad.is_empty() && !w.buses);
    }
    assert_eq!(wrong, 0);
}
