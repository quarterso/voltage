//! `voltage memmap MAP.csv` (row 158): the memory map of a processor, and the bus of each memory or device on it.
//!
//! Regions may not overlap or leave the address space, and a region that is decoded by the upper address lines has a size of a
//! power of two and starts at a multiple of it. With the design, the address lines of each chip are followed to the
//! processor: a chip of 2^n words has n lines, each on the line of the processor that counts its words, and every data line
//! goes to a data line of its own.

use std::collections::{BTreeMap, BTreeSet};

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::verdict;
use crate::netlist::{Netlist, Pin};

pub const USAGE: &str = "usage: voltage memmap MAP.csv --bits BITS [--design BOARD.kicad_pcb|SCHEMATIC.kicad_sch --cpu U1] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         checks the memory map of a processor. MAP.csv: Region,Base,Size,Width,Part,Decoded. Base is hex, such as 0x20000000; Size is bytes, such as 64K, 1M or 0x400; Width is the data width in bits (8, 16, 32 or 64); Part is the chip, for a region outside the processor; Decoded is yes when the upper address lines select it, else empty. --bits is the number of address bits of the processor. With --design and --cpu the pins A0, A1 and D0, D1 and so on of each Part are followed to the pins of the same names on the processor, whose address counts bytes; exit codes: 0 fine, 2 could not run, 3 regions overlap or a line is wrong, 5 something could not be followed";

struct Region {
    name: String,
    base: u64,
    size: u64,
    width: u32,
    part: String,
    decoded: bool,
}

impl Region {
    /// The last address in it.
    fn last(&self) -> u64 {
        self.base + (self.size - 1)
    }
}

/// "0x2000_0000", "4096", "64K" or "1M": bytes.
pub fn bytes(s: &str) -> Option<u64> {
    let s = s.trim().replace('_', "");
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    let (digits, times) = match s.chars().last()? {
        'K' | 'k' => (&s[..s.len() - 1], 1 << 10),
        'M' => (&s[..s.len() - 1], 1 << 20),
        'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s.as_str(), 1),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()?.checked_mul(times)
}

/// The nets of the lines A0, A1 and so on of a part, by their number. An error names a line that is on two nets.
fn lines(list: &Netlist, part: &str, letter: char) -> Result<BTreeMap<u32, String>, String> {
    let mut out = BTreeMap::new();
    for n in 0..64 {
        let name = format!("{letter}{n}");
        // By the name of the pin only: the ball A1 of a BGA is no address line.
        let called = |p: &Pin| {
            let own = p.function.strip_suffix(&format!("_{}", p.pin)).unwrap_or(&p.function);
            p.part == part && own.split('/').any(|x| x.eq_ignore_ascii_case(&name))
        };
        let found: Vec<&String> = list.nets.iter().filter(|(_, all)| all.iter().any(|p| called(p))).map(|x| x.0).collect();
        match found.as_slice() {
            [] => {}
            [net] => _ = out.insert(n, net.to_string()),
            _ => return Err(format!("{part} has {name} on more than one net")),
        }
    }
    Ok(out)
}

/// The address and data lines of one chip, held against the processor.
fn bus(list: &Netlist, cpu: &str, r: &Region) -> Vec<(String, String, Answer)> {
    let mut out = vec![];
    let get = |part: &str, letter: char| lines(list, part, letter);
    let (ca, cd, a, d) = match (get(cpu, 'A'), get(cpu, 'D'), get(&r.part, 'A'), get(&r.part, 'D')) {
        (Ok(ca), Ok(cd), Ok(a), Ok(d)) => (ca, cd, a, d),
        (x, y, z, w) => {
            let why = [x.err(), y.err(), z.err(), w.err()].into_iter().flatten().collect::<Vec<_>>().join("; ");
            return vec![("address and data lines".into(), String::new(), Answer::NotChecked(format!("{why}.")))];
        }
    };
    let bytes_wide = u64::from(r.width / 8);
    let words = r.size / bytes_wide;
    if ca.is_empty() || cd.is_empty() || a.is_empty() || d.is_empty() {
        return vec![("address and data lines".into(), String::new(), Answer::NotChecked(format!("{cpu} or {} has no pins named A0, A1 and D0, D1 and so on, so the bus cannot be followed.", r.part)))];
    }
    // n lines count 2^n words. A chip that is larger than its region has lines that are tied.
    let need = 64 - (words - 1).leading_zeros();
    let shift = bytes_wide.trailing_zeros();
    let what = format!("{need} address lines for {words} words of {} bits", r.width);
    let mut bad = vec![];
    for n in 0..need {
        match (a.get(&n), ca.get(&(n + shift))) {
            (None, _) => bad.push(format!("{} has no A{n}", r.part)),
            (_, None) => bad.push(format!("{cpu} has no A{}", n + shift)),
            (Some(x), Some(y)) if x != y => bad.push(format!("{} A{n} is on {x}, and {cpu} A{} on {y}", r.part, n + shift)),
            _ => {}
        }
    }
    // A line above those selects nothing in the region, and has to stay at one level.
    let loose: Vec<String> = a.iter().filter(|(n, net)| **n >= need && !crate::bring::ground(net) && !crate::circuit::supply(net)).map(|(n, net)| format!("{} A{n} on {net}", r.part)).collect();
    let answer = if !bad.is_empty() {
        Answer::Crossed
    } else if !loose.is_empty() {
        Answer::NotChecked(format!("The region does not need {}, and it is not tied to a rail or ground: the chip is larger than its region, or the region is too small.", loose.join(", ")))
    } else {
        Answer::Held
    };
    out.push((what, bad.join("; "), answer));
    let (mut bad, mut swapped, mut used) = (vec![], vec![], BTreeSet::new());
    for n in 0..r.width {
        let Some(net) = d.get(&n) else {
            bad.push(format!("{} has no D{n}", r.part));
            continue;
        };
        match cd.iter().find(|x| x.1 == net) {
            None => bad.push(format!("{} D{n} is on {net}, which is no data line of {cpu}", r.part)),
            Some((m, _)) if !used.insert(*m) => bad.push(format!("{cpu} D{m} has two data lines of {}", r.part)),
            Some((m, _)) if *m >= r.width => bad.push(format!("{} D{n} is on {cpu} D{m}, outside its {} bits", r.part, r.width)),
            Some((m, _)) if *m != n => swapped.push(format!("D{n} on D{m}")),
            _ => {}
        }
    }
    let answer = if !bad.is_empty() {
        Answer::Crossed
    } else if !swapped.is_empty() {
        Answer::NotChecked(format!("Data lines are swapped: {}. A RAM may stand that inside one byte; a flash, a device with registers and a bus of bytes do not.", swapped.join(", ")))
    } else {
        Answer::Held
    };
    out.push((format!("{} data lines, each on its own", r.width), bad.join("; "), answer));
    out
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--bits", "--design", "--cpu"])?;
    let [file] = files.as_slice() else { return Err(USAGE.into()) };
    let bits = own.get("--bits").and_then(|v| v.parse::<u32>().ok()).filter(|v| (1..=63).contains(v)).ok_or("--bits is needed: the address bits of the processor, 1 to 63")?;
    let circuit = match (own.get("--design"), own.get("--cpu")) {
        (Some(d), Some(cpu)) => {
            let c = crate::circuit::read(d.as_ref())?;
            if !c.list.parts.iter().any(|p| p.name == *cpu) {
                return Err(format!("{d} has no component {cpu}"));
            }
            Some((c, cpu.clone()))
        }
        (None, None) => None,
        _ => return Err("--design and --cpu go together".into()),
    };
    let table = crate::table::read(file, &["region", "base", "size", "width", "part", "decoded"], &["region", "base", "size", "width"])?;
    let mut regions: Vec<Region> = vec![];
    for row in &table.rows {
        let get = |c: &str| table.get(row, c);
        let name = get("region").to_string();
        if name.is_empty() || regions.iter().any(|r| r.name == name) {
            return Err(format!("{file}: a row has no Region, or {name} has two rows"));
        }
        // A base without 0x can be meant as hex, so it is not guessed.
        let base = Some(get("base")).filter(|b| b.to_lowercase().starts_with("0x")).and_then(bytes).ok_or_else(|| format!("{file}: {name}: Base is \"{}\", and has to be hex, such as 0x20000000", get("base")))?;
        let size = bytes(get("size")).filter(|s| *s > 0).ok_or_else(|| format!("{file}: {name}: Size is \"{}\", and has to be bytes above 0, such as 64K", get("size")))?;
        let width = get("width").parse::<u32>().ok().filter(|w| [8, 16, 32, 64].contains(w)).ok_or_else(|| format!("{file}: {name}: Width is 8, 16, 32 or 64"))?;
        if size % u64::from(width / 8) != 0 {
            return Err(format!("{file}: {name}: Size is no whole number of words of {width} bits"));
        }
        if base.checked_add(size - 1).is_none() {
            return Err(format!("{file}: {name} goes beyond 64 bits"));
        }
        let decoded = match get("decoded").to_lowercase().as_str() {
            "yes" => true,
            "" | "no" => false,
            s => return Err(format!("{file}: {name}: Decoded is yes or empty, not \"{s}\"")),
        };
        regions.push(Region { base, size, width, part: get("part").into(), decoded, name });
    }
    regions.sort_by_key(|r| (r.base, r.size));
    let top = (1u64 << bits) - 1;
    let mut verdicts = vec![];
    for (i, r) in regions.iter().enumerate() {
        let place = r.name.as_str();
        verdicts.push(verdict(place, format!("inside {bits} address bits"), format!("0x{:08X} to 0x{:08X}", r.base, r.last()), if r.last() <= top { Answer::Held } else { Answer::Crossed }));
        let over: Vec<&str> = regions.iter().enumerate().filter(|(k, o)| *k != i && o.base <= r.last() && r.base <= o.last()).map(|x| x.1.name.as_str()).collect();
        verdicts.push(verdict(place, "overlaps no other region", if over.is_empty() { String::new() } else { format!("it overlaps {}", over.join(", ")) }, if over.is_empty() { Answer::Held } else { Answer::Crossed }));
        let word = u64::from(r.width / 8);
        verdicts.push(verdict(place, format!("starts at a whole word of {} bits", r.width), "", if r.base % word == 0 { Answer::Held } else { Answer::Crossed }));
        if r.decoded {
            let (power, aligned) = (r.size.is_power_of_two(), r.base % r.size == 0);
            let found = match (power, aligned) {
                (true, true) => format!("selected by the address bits from {} up", r.size.trailing_zeros()),
                (false, _) => format!("{} bytes is no power of two", r.size),
                (true, false) => format!("0x{:X} is no multiple of 0x{:X}", r.base, r.size),
            };
            verdicts.push(verdict(place, "can be selected by upper address lines alone", found, if power && aligned { Answer::Held } else { Answer::Crossed }));
        }
        if let Some((c, cpu)) = circuit.as_ref().filter(|_| !r.part.is_empty()) {
            if !c.list.parts.iter().any(|p| p.name == r.part) {
                verdicts.push(verdict(place, "address and data lines", "", Answer::NotChecked(format!("The design has no component {}.", r.part))));
            } else {
                verdicts.extend(bus(&c.list, cpu, r).into_iter().map(|(what, found, answer)| verdict(place, what, found, answer)));
            }
        } else if !r.part.is_empty() {
            verdicts.push(verdict(place, "address and data lines", "", Answer::NotChecked("Name the design with --design and the processor with --cpu.".into())));
        }
    }
    let mut more = String::new();
    // The region that reaches furthest so far: a small one can lie inside it.
    let mut far = &regions[0];
    for r in &regions[1..] {
        if r.base > far.last() && r.base - far.last() > 1 {
            more += &format!("Free: 0x{:08X} to 0x{:08X}, between {} and {}.\n", far.last() + 1, r.base - 1, far.name, r.name);
        }
        if r.last() > far.last() {
            far = r;
        }
    }
    let mut sources = vec![crate::cmd::source(file, &table.bytes)];
    sources.extend(circuit.iter().flat_map(|c| c.0.sources()));
    let r = Report {
        title: "Memory map".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} regions in {bits} address bits.", regions.len()),
        places: vec!["Region".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "The map".into(), head: ["Region", "First", "Last", "Bytes", "Width", "Part"].map(String::from).into(), rows: regions.iter().map(|r| vec![r.name.as_str().into(), format!("0x{:08X}", r.base).into(), format!("0x{:08X}", r.last()).into(), r.size.to_string().into(), r.width.to_string().into(), r.part.as_str().into()]).collect() })],
        sources,
        last_word: "Chip selects, strobes, byte lanes, wait states and the timing of the bus are not checked here, and neither is a map that the firmware changes while it runs.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
