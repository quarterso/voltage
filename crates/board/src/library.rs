//! The symbols of a KiCad that is installed on this computer. They are read where they lie and go into the person's own
//! drawing, one by one, as KiCad does it. None of them is part of this program.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::node::{Node, parse, quoted};
use crate::parts::{EIGHT, Symbol};

/// From here on the files hold what `(hide yes)` says as a list everywhere, and not as a word.
const NINE: u32 = 20250114;
/// The first of KiCad 10.
const TEN: u32 = 20251024;

/// A symbol that a search can find.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// "Device:R".
    pub name: String,
    pub about: String,
    words: String,
}

/// Where the symbols of the installed KiCad lie, the newest first. KICAD_SYMBOLS can name another folder.
pub fn folder() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os("KICAD_SYMBOLS").map(PathBuf::from) {
        return Some(f).filter(|f| f.is_dir());
    }
    let mut all: Vec<PathBuf> = ["/Applications/KiCad/KiCad.app/Contents/SharedSupport/symbols", "/usr/share/kicad/symbols", "/usr/local/share/kicad/symbols"].map(PathBuf::from).to_vec();
    if cfg!(windows) && let Some(p) = std::env::var_os("ProgramFiles") {
        let mut kinds: Vec<PathBuf> = std::fs::read_dir(Path::new(&p).join("KiCad")).into_iter().flatten().flatten().map(|e| e.path().join("share/kicad/symbols")).collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.ancestors().nth(3).and_then(|v| v.file_name()?.to_str()?.split('.').next()?.parse::<u32>().ok()).unwrap_or(0)));
        all.extend(kinds);
    }
    all.into_iter().find(|f| f.is_dir())
}

/// The text in the quotes of `(property "Description" "...")`, from the second one on.
fn second(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line.splitn(5, '"').nth(3).map_or("", |_| line).chars();
    let mut quotes = 0;
    while let Some(c) = rest.next() {
        match c {
            '\\' if quotes == 3 => out.extend(rest.next()),
            '"' => {
                quotes += 1;
                if quotes == 4 {
                    break;
                }
            }
            c if quotes == 3 => out.push(c),
            _ => {}
        }
    }
    out
}

/// All symbols of a folder, by their lines: to read more than 200 MB as trees would take long.
pub fn index(folder: &Path) -> Vec<Found> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "kicad_sym")).collect();
    files.sort();
    let mut out = vec![];
    for f in files {
        let (Ok(text), Some(lib)) = (std::fs::read_to_string(&f), f.file_stem().and_then(|s| s.to_str())) else { continue };
        // How far the symbols themselves are set in. Their pieces are symbols too, and stand deeper.
        let mut deep = None;
        for l in text.lines() {
            let bare = l.trim_start();
            let set_in = l.len() - bare.len();
            if bare.starts_with("(symbol \"") && *deep.get_or_insert(set_in) == set_in {
                let name = bare.split('"').nth(1).unwrap_or_default();
                out.push(Found { name: format!("{lib}:{name}"), about: String::new(), words: format!("{lib}:{name} ").to_lowercase() });
            } else if bare.starts_with("(property \"") && let Some(s) = out.last_mut() {
                match bare.split('"').nth(1).unwrap_or_default() {
                    "Description" | "ki_description" => {
                        s.about = second(bare);
                        s.words += &s.about.to_lowercase();
                    }
                    "ki_keywords" => _ = write!(s.words, " {}", second(bare).to_lowercase()),
                    _ => {}
                }
            }
        }
    }
    out
}

/// Those that hold every word that was typed. A name that is the word itself comes first, then one that begins with it.
pub fn search<'a>(all: &'a [Found], typed: &str, most: usize) -> Vec<&'a Found> {
    let typed = typed.to_lowercase();
    let words: Vec<&str> = typed.split_whitespace().collect();
    let Some(first) = words.first() else { return vec![] };
    let mut out: Vec<(usize, usize, &Found)> = all.iter().filter(|f| words.iter().all(|w| f.words.contains(w))).map(|f| {
        let name = f.name.split_once(':').map_or(f.name.as_str(), |n| n.1).to_lowercase();
        (if name == *first || f.name.to_lowercase() == typed.trim() { 0 } else if name.starts_with(first) { 1 } else if name.contains(first) { 2 } else { 3 }, name.len(), f)
    }).collect();
    out.sort_by_key(|f| (f.0, f.1, &f.2.name));
    out.into_iter().take(most).map(|f| f.2).collect()
}

/// One symbol, whole, as a file of this version can hold it. `name` is "Device:R".
pub fn fetch(folder: &Path, name: &str, version: u32) -> Result<Symbol, String> {
    let (lib, own) = name.split_once(':').ok_or_else(|| format!("{name} is not a library symbol. Use LIBRARY:SYMBOL, such as Device:R"))?;
    if lib.is_empty() || !lib.chars().all(|c| c.is_alphanumeric() || "_-+. ".contains(c)) || lib.contains("..") {
        return Err(format!("{lib} is not a valid library name"));
    }
    let text = std::fs::read_to_string(folder.join(format!("{lib}.kicad_sym"))).map_err(|_| format!("library {lib} not found in {}", folder.display()))?;
    let root = parse(&text).map_err(|e| format!("could not read library {lib}: {e}"))?;
    let find = |n: &str| root.items().iter().find(|s| s.name() == "symbol" && s.at(1) == n);
    let top = find(own).ok_or_else(|| format!("symbol {own} not found in library {lib}"))?;
    // Many symbols only say in what they differ from another one.
    let mut line = vec![top];
    while let Some(up) = line[line.len() - 1].one("extends").map(|e| e.at(1).to_string()) {
        let up = find(&up).ok_or_else(|| format!("{name} is derived from {up}, which is not in the library"))?;
        if line.len() > 20 {
            return Err(format!("{name} is derived from itself"));
        }
        line.push(up);
    }
    let base = line[line.len() - 1];
    let mut out = format!("(symbol {}", quoted(name));
    let mut fields: Vec<(&str, &Node)> = vec![];
    for s in line.iter().rev() {
        for p in s.all("property") {
            match fields.iter_mut().find(|f| f.0 == p.at(1)) {
                Some(f) => f.1 = p,
                None => fields.push((p.at(1), p)),
            }
        }
    }
    let mut said = false;
    for n in base.items().iter().skip(2) {
        if n.name() == "property" {
            if !std::mem::replace(&mut said, true) {
                for (_, p) in &fields {
                    out.push(' ');
                    put(&text, p, version, &mut out);
                }
            }
        } else if n.name() == "symbol" {
            // "R_0_1" of the one that it stands on is "R_US_0_1" here.
            let tail = n.at(1).strip_prefix(base.at(1)).unwrap_or_default();
            out += &format!(" (symbol {}", quoted(&format!("{own}{tail}")));
            for x in n.items().iter().skip(2) {
                out.push(' ');
                put(&text, x, version, &mut out);
            }
            out.push(')');
        } else if !gone(n, version) {
            out.push(' ');
            put(&text, n, version, &mut out);
        }
    }
    out.push(')');
    parse(&out).map_err(|e| format!("could not read {name}: {e}"))?;
    Ok(Symbol { name: name.into(), text: out })
}

/// What files of this version do not know yet.
fn gone(n: &Node, version: u32) -> bool {
    match n.name() {
        "in_pos_files" | "duplicate_pin_numbers_are_jumpers" | "show_name" | "do_not_autoplace" | "body_styles" | "jumper_pin_groups" => version < TEN,
        "embedded_fonts" | "embedded_files" => version < NINE,
        "exclude_from_sim" => version < EIGHT,
        _ => false,
    }
}

/// Writes a list again in the words of this version.
fn put(text: &str, n: &Node, version: u32, out: &mut String) {
    if n.items().is_empty() {
        return out.push_str(&text[n.place()]);
    }
    if version < NINE && n.name() == "hide" {
        out.push_str(if n.at(1) == "no" { "" } else { "hide" });
        return;
    }
    if version < NINE && n.name() == "power" {
        return out.push_str("(power)");
    }
    // A field says since version 10 itself that it is hidden, and before that its letters do.
    let hidden = version < TEN && n.name() == "property" && n.one("hide").is_some_and(|h| h.at(1) != "no");
    out.push('(');
    let mut first = true;
    for i in n.items() {
        if gone(i, version) || hidden && i.name() == "hide" {
            continue;
        }
        let mut s = String::new();
        if hidden && i.name() == "effects" {
            put(text, i, version, &mut s);
            s.pop();
            s += if version >= EIGHT { " (hide yes))" } else { " hide)" };
        } else {
            put(text, i, version, &mut s);
        }
        if s.is_empty() {
            continue;
        }
        if !std::mem::take(&mut first) {
            out.push(' ');
        }
        *out += &s;
    }
    out.push(')');
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = r#"(kicad_symbol_lib (version 20251024)
	(symbol "BASE"
		(pin_numbers (hide yes))
		(in_pos_files yes)
		(property "Reference" "U" (at 0 0 0) (show_name no) (effects (font (size 1 1))))
		(property "Value" "BASE" (at 0 0 0) (effects (font (size 1 1))))
		(property "Description" "Says \"hello\", low power" (at 0 0 0) (hide yes) (effects (font (size 1 1))))
		(symbol "BASE_1_1" (pin input line (at 0 0 0) (length 1) (hide yes) (name "A") (number "1")))
		(embedded_fonts no))
	(symbol "CHILD"
		(extends "BASE")
		(property "Value" "CHILD" (at 1 1 0) (effects (font (size 1 1))))
		(property "ki_keywords" "greeting" (at 0 0 0) (hide yes) (effects (font (size 1 1)))))
	(symbol "LOOP"
		(extends "LOOP"))
)"#;

    #[test]
    fn a_symbol_is_found_and_made_whole() {
        let d = std::env::temp_dir().join(format!("quarter-library-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("Test.kicad_sym"), LIB).unwrap();
        let all = index(&d);
        assert_eq!(all.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Test:BASE", "Test:CHILD", "Test:LOOP"]);
        assert_eq!(all[0].about, "Says \"hello\", low power");
        assert_eq!(search(&all, "greeting", 9)[0].name, "Test:CHILD");
        assert!(search(&all, "", 9).is_empty() && search(&all, "hello nobody", 9).is_empty());
        let s = fetch(&d, "Test:CHILD", EIGHT).unwrap();
        let n = parse(&s.text).unwrap();
        assert_eq!((n.at(1), n.field(&["Value"]).as_str(), n.field(&["Reference"]).as_str()), ("Test:CHILD", "CHILD", "U"));
        assert_eq!(n.one("symbol").unwrap().at(1), "CHILD_1_1");
        assert!(!["in_pos_files", "show_name", "embedded_fonts", "extends"].iter().any(|w| s.text.contains(w)), "{}", s.text);
        assert!(s.text.contains("(pin_numbers hide)") && s.text.contains("(length 1) hide (name"), "{}", s.text);
        assert!(n.property(&["Description"]).unwrap().hidden() && n.property(&["Description"]).unwrap().one("hide").is_none());
        let s = fetch(&d, "Test:BASE", TEN).unwrap();
        assert!(s.text.contains("(in_pos_files yes)") && s.text.contains("(pin_numbers (hide yes))"));
        for (name, why) in [("Test:NONE", "NONE not found"), ("Other:R", "library Other not found"), ("../x:R", "not a valid library name"), ("Test:LOOP", "itself")] {
            let e = fetch(&d, name, EIGHT).unwrap_err();
            assert!(e.contains(why), "{name}: {e}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
