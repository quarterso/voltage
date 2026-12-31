//! A netlist that came as a file (`.cir`, `.net`, `.sp`): which curves to show first, since there is no drawing to click on.
//! The netlist itself is a [`quarter_schematic::Sheet`] of one text, so that runs, limits, tolerances and reports take it as a
//! drawing.

use quarter_spice::meas;

use crate::spread::curves_for;

/// How many curves are on at first.
const MOST: usize = 4;

/// The curves that a netlist is about, the most telling first: what its `.probe`, `.plot`, `.print` and `.save` lines name,
/// then what its `.meas` lines and its limits read, then a net called out. Those that no run has are left to the caller.
pub fn shown(netlist: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut add = |names: Vec<String>| {
        for n in names {
            if !n.contains('*') && !out.iter().any(|o| o.eq_ignore_ascii_case(&n)) {
                out.push(n);
            }
        }
    };
    for l in netlist.lines().skip(1) {
        let mut w = l.splitn(2, char::is_whitespace);
        let key = w.next().unwrap_or_default().to_ascii_lowercase();
        if matches!(key.as_str(), ".probe" | ".probe64" | ".plot" | ".print" | ".save") {
            // PSpice writes V([out]).
            let rest = w.next().unwrap_or_default().replace(['[', ']'], "");
            if rest.contains('(') {
                add(curves_for(netlist, &rest));
            }
        }
    }
    for m in meas::read(netlist).0 {
        add(curves_for(netlist, &m.name));
    }
    for l in crate::sim_check::in_drawing(netlist).0 {
        if l.of.contains('(') {
            add(curves_for(netlist, &l.of));
        }
    }
    add(["V(out)", "V(vout)", "V(output)"].map(String::from).to_vec());
    out
}

/// The first of [`shown`] that a run has, `has` says which.
pub fn first_shown(netlist: &str, has: impl Fn(&str) -> bool) -> Vec<String> {
    shown(netlist).into_iter().filter(|n| has(n)).take(MOST).collect()
}

/// The example for the start page: the filter of `examples/netlist` with its op amp in the same text, so that it needs no file
/// beside it.
pub fn example() -> quarter_schematic::Sheet {
    let lib = include_str!("../examples/netlist/opx1.lib").replace("\r\n", "\n");
    let text = include_str!("../examples/netlist/low-pass.cir").replace("\r\n", "\n");
    let own: String = text.lines().filter(|l| !l.starts_with(".lib") && !l.starts_with("* The .lib") && *l != ".end").map(|l| format!("{l}\n")).collect();
    quarter_schematic::Sheet::deck(&format!("{own}*\n{lib}.end\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_that_a_netlist_names_come_first() {
        let t = "t\nV1 in 0 1\n.probe V([mid]) V(*)\n.meas tran a MAX V(x,y)\n.meas tran b WHEN V(out)=2\n* limit I(R1) max <= 1 A\n.end\n";
        assert_eq!(shown(t), ["V(mid)", "V(x)", "V(y)", "V(out)", "I(R1)", "V(vout)", "V(output)"]);
        assert_eq!(first_shown(t, |n| n == "V(out)" || n == "I(R1)"), ["V(out)", "I(R1)"]);
        assert_eq!(shown("t\nR1 a 0 1\n")[0], "V(out)");
        // A formula with an equals sign or an open bracket does no harm.
        let _ = shown("t\n.plot tran V(a V((b))\n.probe\n.meas\n.save (\n");
    }

    #[test]
    fn the_example_is_a_netlist_with_its_model_inside() {
        let s = example();
        let t = s.deck_text().unwrap();
        assert!(t.contains(".SUBCKT OPX1") && !t.contains(".lib") && t.ends_with(".end\n") && t.matches(".end\n").count() == 1, "{t}");
    }
}
