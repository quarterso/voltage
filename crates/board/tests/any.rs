//! Commands by lot, in any order, on dense drawings: after each, the nets are those that were asked for, or the command
//! was refused, or it says what it joined. At the end of each drawing KiCad is asked for the same nets.

use std::collections::{BTreeMap, BTreeSet};

use quarter_board::Doc;

mod ask;

/// Numbers by lot that are the same every time.
struct Lot(u64);

impl Lot {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % below
    }

    fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.next(all.len())]
    }
}

/// Each net as the pins of parts on it.
type Nets = BTreeSet<BTreeSet<String>>;

fn nets(d: &Doc) -> Nets {
    let w = d.wired();
    let mut all = vec![BTreeSet::new(); w.nets.len()];
    for u in &w.units {
        u.pins.iter().for_each(|p| _ = all[p.net].insert(format!("{}.{}", u.name, p.number)));
    }
    all.into_iter().filter(|n| !n.is_empty()).collect()
}

/// The nets after two pins were joined.
fn joined(n: &Nets, a: &str, b: &str) -> Nets {
    let (with, rest): (Nets, Nets) = n.iter().cloned().partition(|n| n.contains(a) || n.contains(b));
    rest.into_iter().chain([with.into_iter().flatten().collect()]).collect()
}

#[test]
fn whatever_the_order_no_net_changes_in_silence() {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    let mut bad: Vec<String> = vec![];
    for seed in 1..=40u64 {
        let mut lot = Lot(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut d = Doc::new();
        let mut names: Vec<String> = vec![];
        let mut done: Vec<String> = vec![];
        for _ in 0..70 {
            let before = nets(&d);
            let pins: Vec<String> = before.iter().flatten().cloned().collect();
            let place = format!("{},{}", 50.8 + 1.27 * lot.next(44) as f64, 50.8 + 1.27 * lot.next(44) as f64);
            let turn = lot.of(&["0", "90", "180", "270"]).to_string();
            let what = if names.len() < 6 { 0 } else { lot.next(12) };
            let c = match what {
                0 | 1 => format!("place {} at {place} turn {turn}", lot.of(&["R", "C", "LED", "Conn_3", "Q_NPN", "Regulator", "TestPoint"])),
                2..=4 => format!("wire {} {}", lot.of(&pins), lot.of(&pins)),
                5 => format!("power {} at {}", lot.of(&["GND", "+5V", "+3V3"]), lot.of(&pins)),
                6 | 7 => format!("turn {} {}", lot.of(&names), lot.of(&["90", "180", "270"])),
                8 => format!("mirror {} {}", lot.of(&names), lot.of(&["x", "y"])),
                9 => format!("move {} {} by {},{}", lot.of(&names), lot.of(&names), 1.27 * (lot.next(13) as f64 - 6.), 1.27 * (lot.next(13) as f64 - 6.)),
                10 => format!("move {} by {},{}", lot.of(&names), 1.27 * (lot.next(13) as f64 - 6.), 1.27 * (lot.next(13) as f64 - 6.)),
                _ => format!("delete {}", lot.of(&names)),
            };
            let text = d.text().to_string();
            let verb = c.split(' ').next().unwrap().to_string();
            match d.say(&c) {
                Err(_) => {
                    *count.entry(format!("{verb} refused")).or_default() += 1;
                    if d.text() != text {
                        bad.push(format!("{seed}: {c}: refused, and changed all the same"));
                    }
                    continue;
                }
                Ok(r) => {
                    let now = nets(&d);
                    let words: Vec<&str> = c.split(' ').collect();
                    let cut = r.said.iter().any(|s| s.contains("cut"));
                    // Of the pins that were there before.
                    let old: BTreeSet<&String> = pins.iter().collect();
                    let seen: Nets = now.iter().map(|n| n.iter().filter(|p| old.contains(p)).cloned().collect::<BTreeSet<_>>()).filter(|n| !n.is_empty()).collect();
                    let there: BTreeSet<&String> = now.iter().flatten().collect();
                    let want: Nets = match verb.as_str() {
                        "wire" => joined(&before, words[1], words[2]),
                        // A sign joins everything of its name, so our reader says what is right, and the rest must hold.
                        "power" => seen.clone(),
                        "delete" => before.iter().map(|n| n.iter().filter(|p| there.contains(p)).cloned().collect::<BTreeSet<_>>()).filter(|n| !n.is_empty()).collect(),
                        _ => before.clone(),
                    };
                    *count.entry(if r.wrong.is_empty() { verb.clone() } else { format!("{verb} told") }).or_default() += 1;
                    // Nobody turns a part to short it, so that is refused, and not only told.
                    if matches!(verb.as_str(), "turn" | "mirror") && !r.wrong.is_empty() {
                        bad.push(format!("{seed}: {c}: was done though it changes the nets: {:?}", r.wrong));
                    }
                    if seen != want && r.wrong.is_empty() && !cut {
                        bad.push(format!("{seed}: {c}: other nets and no word. Before it: {}", done.join("; ")));
                        break;
                    }
                    done.push(c);
                    names = d.wired().units.iter().map(|u| u.name.clone()).collect::<BTreeSet<_>>().into_iter().collect();
                }
            }
        }
        ask::ask("nets by lot", &format!("{seed}: {}", done.join("; ")), &[("a.kicad_sch", d.text())], &ask::nets(&nets(&d)));
        // And all of it goes back to the first byte.
        while d.undo() {}
        assert!(things(&d) == 0, "{seed}");
    }
    println!("{count:?}");
    bad.iter().take(6).for_each(|b| println!("  {}", b.chars().take(900).collect::<String>()));
    assert!(bad.is_empty(), "{} are not right", bad.len());
}

fn things(d: &Doc) -> usize {
    quarter_board::look::things(&d.root()).len()
}
