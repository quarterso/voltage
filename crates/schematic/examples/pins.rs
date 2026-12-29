//! `pins FILE...`: for real drawings, how many pins of known parts stand on a wire, by how the part is turned. A
//! wrong turn or a wrong place of a pin shows at once. It also says which parts are not known and what the
//! simulator makes of each file.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use quarter_schematic::{Item, Sheet, netlist, symbol};

fn main() {
    let (mut turns, mut symbols, mut unknown) = (BTreeMap::<String, [usize; 2]>::new(), BTreeMap::<String, [usize; 2]>::new(), BTreeMap::<String, usize>::new());
    for f in std::env::args().skip(1) {
        let s = match std::fs::read(&f).map_err(|e| e.to_string()).and_then(|b| Sheet::read(&b)) {
            Ok(s) => s,
            Err(e) => {
                println!("{f}: {e}");
                continue;
            }
        };
        assert_eq!(Sheet::parse(&s.write()).as_ref(), Ok(&s), "{f}");
        let mut on: Vec<(i32, i32)> = s.items.iter().flat_map(|i| match i { Item::Wire(a, b) => vec![*a, *b], Item::Flag(p, _) => vec![*p], _ => vec![] }).collect();
        on.extend(s.parts().flat_map(|(_, p)| p.pins()));
        for (_, p) in s.parts() {
            let Some(sym) = symbol(&p.symbol) else {
                *unknown.entry(p.symbol.clone()).or_default() += 1;
                continue;
            };
            for q in p.pins() {
                let hit = on.iter().filter(|x| **x == q).count() > 1 || s.wires().any(|(_, a, b)| q != a && q != b && a != b && (a.0 == b.0 && a.0 == q.0 || a.1 == b.1 && a.1 == q.1) && q.0 >= a.0.min(b.0) && q.0 <= a.0.max(b.0) && q.1 >= a.1.min(b.1) && q.1 <= a.1.max(b.1));
                for c in [turns.entry(p.turn.word()).or_default(), symbols.entry(sym.name.into()).or_default()] {
                    c[0] += usize::from(hit);
                    c[1] += 1;
                }
            }
        }
        let (text, left) = netlist(&s, "check");
        let said = if let Some(l) = left.first() { format!("left out: {}", l.1) } else {
            match quarter_spice::Circuit::parse(&text, &|f| quarter_schematic::ours(f).then(String::new)).and_then(|c| quarter_spice::run(&c, &AtomicBool::new(false))) {
                Ok(p) => format!("worked out: {}", p.iter().map(|p| format!("{} {} points", p.title, p.x.len())).collect::<Vec<_>>().join(", ")),
                Err(e) => format!("{} (line {})", e[0].message, e[0].line),
            }
        };
        println!("{}: {said}", f.rsplit('/').next().unwrap_or_default());
    }
    println!("by turn {turns:?}\nby part {symbols:?}\nunknown {unknown:?}");
}
