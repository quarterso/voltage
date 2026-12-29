//! `voltage calc`: every calculator of the window, for a terminal and for an agent.
//!
//! voltage calc [--json]                          the list
//! voltage calc ID [NAME=VALUE]... [--json]       one of them, worked out
//! voltage calc lmatch ... --smith NEW.svg [--force]   the match on a Smith chart too
//!
//! An input that is not given has the value that stands in the window at first, and the text says so. A limit that was held
//! with such a value says nothing about anyone's circuit, so its verdict is then "Not checked".

use serde_json::{Value, json};

use super::{ALL, Calc, Field, Out, Verdict, read, short, shown};

/// The name of a field, a choice or a result as it is typed: "Capacitor that samples" is capacitor-that-samples.
pub fn key(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || (c == '.' && out.ends_with(|c: char| c.is_ascii_digit())) {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches(['-', '.']).to_string()
}

/// The text to print and the exit code: 0 fine, 2 refused, 3 a limit failed, 5 something not checked.
pub fn cli(args: &[String]) -> (String, i32) {
    let json = args.iter().any(|a| a == "--json");
    let force = args.iter().any(|a| a == "--force");
    let picture = args.iter().position(|a| a == "--smith");
    let mut words = args.iter().enumerate().filter(|(i, a)| *a != "--json" && *a != "--force" && picture.is_none_or(|p| *i != p && *i != p + 1)).map(|(_, a)| a);
    let Some(id) = words.next() else { return (list(json), 0) };
    let words = words.collect::<Vec<_>>();
    let done = one(id, &words, json).and_then(|(text, code, v)| match picture {
        None if force => Err("--force belongs to --smith".into()),
        None => Ok((text, code)),
        Some(_) if id != "lmatch" => Err(format!("--smith belongs to lmatch. {id} has no way on a Smith chart")),
        Some(p) => {
            let file = args.get(p + 1).filter(|f| !f.starts_with("--")).ok_or("--smith needs a new file, such as match.svg")?;
            let lines = super::rf::ways(&v)?;
            let notes = [format!("Around {}. At {}, with parts that lose nothing.", short(v[1], "Ω"), short(v[0], "Hz"))];
            crate::smith::write(std::path::Path::new(file), &crate::smith::svg("Match with a coil and a capacitor", v[1], &lines, &notes), force)?;
            Ok((text, code))
        }
    });
    match done {
        Ok(done) => done,
        Err(why) => (format!("{}\n", if why.ends_with('.') { why } else { why + "." }), 2),
    }
}

fn list(as_json: bool) -> String {
    if as_json {
        return pretty(&Value::Array(ALL.iter().map(|c| json!({ "id": c.id, "title": c.title, "group": c.group, "how": c.how, "inputs": c.fields.iter().map(|f| input(c, f, f.at, false)).collect::<Vec<_>>() })).collect()));
    }
    let mut out = String::from("Calculators. voltage calc ID shows its inputs; voltage calc ID NAME=VALUE ... works it out.\n");
    let mut group = "";
    for c in ALL {
        if c.group != group {
            group = c.group;
            out += &format!("\n{group}\n");
        }
        out += &format!("  {:<16} {}\n", c.id, c.title);
    }
    out
}

fn pretty(v: &Value) -> String {
    format!("{v:#}\n")
}

fn input(c: &Calc, f: &Field, v: f64, given: bool) -> Value {
    let mut j = json!({ "name": f.name, "key": key(f.name), "unit": f.unit, "value": v, "given": given });
    if !f.pick.is_empty() {
        j["choice"] = json!(key(&shown(f, v)));
        j["choices"] = json!(f.pick.iter().map(|w| key(w)).collect::<Vec<_>>());
    }
    if let Some((at, is)) = f.only {
        j["only_with"] = json!({ "input": key(c.fields[at].name), "choice": key(c.fields[at].pick[is - 1]) });
    }
    j
}

/// Which field a name means: the whole name, or a beginning that only one of them has.
fn field(c: &Calc, name: &str) -> Result<usize, String> {
    let want = key(name);
    let at = |full: bool| c.fields.iter().enumerate().filter(|(_, f)| !want.is_empty() && if full { key(f.name) == want } else { key(f.name).starts_with(&want) }).map(|(i, _)| i).collect::<Vec<_>>();
    let found = Some(at(true)).filter(|a| !a.is_empty()).unwrap_or_else(|| at(false));
    let names = |i: &[usize]| i.iter().map(|i| key(c.fields[*i].name)).collect::<Vec<_>>().join(", ");
    match found[..] {
        [i] => Ok(i),
        [] => Err(format!("{} has no input called {name}. It has: {}", c.id, names(&(0..c.fields.len()).collect::<Vec<_>>()))),
        _ => Err(format!("{name} can be more than one input of {}: {}", c.id, names(&found))),
    }
}

fn one(id: &str, words: &[&String], as_json: bool) -> Result<(String, i32, Vec<f64>), String> {
    let c = Calc::find(id).ok_or_else(|| {
        let near = ALL.iter().filter(|c| [c.id, c.title, c.also].iter().any(|t| t.to_lowercase().contains(&id.to_lowercase()))).map(|c| c.id).collect::<Vec<_>>();
        format!("There is no calculator called {id}. {}", if near.is_empty() { "voltage calc lists them".into() } else { format!("Perhaps: {}", near.join(", ")) })
    })?;
    let mut v = c.fields.iter().map(|f| f.at).collect::<Vec<_>>();
    let mut given = vec![false; v.len()];
    for w in words {
        let (name, text) = w.split_once('=').filter(|_| !w.starts_with("--")).ok_or_else(|| format!("{w} is not NAME=VALUE, such as {}={}", key(c.fields[0].name), shown(&c.fields[0], c.fields[0].at)))?;
        let i = field(c, name)?;
        let f = &c.fields[i];
        if std::mem::replace(&mut given[i], true) {
            return Err(format!("{} is given twice", key(f.name)));
        }
        if f.pick.is_empty() && text.contains(',') {
            return Err(format!("{name}={text}: write it without a comma, since it can mean two numbers"));
        }
        v[i] = read(f, text).ok_or_else(|| if f.pick.is_empty() { if f.unit.is_empty() { format!("{name}={text} is not a plain number, and this input has no unit") } else { format!("{name}={text} is not a number in {}. Write it like {}", f.unit, shown(f, f.at)) } } else { format!("{name}={text} is none of: {}", f.pick.iter().map(|w| key(w)).collect::<Vec<_>>().join(", ")) })?;
    }
    let used = |f: &Field| f.only.is_none_or(|(at, is)| v[at] == is as f64);
    if let Some((f, _)) = c.fields.iter().zip(&given).find(|(f, g)| **g && !used(f)) {
        let (at, is) = f.only.unwrap_or_default();
        return Err(format!("{} is used only with {}={}", key(f.name), key(c.fields[at].name), key(c.fields[at].pick[is - 1])));
    }
    let mut out = c.run(&v)?;
    let guessed = c.fields.iter().zip(&given).filter(|(f, g)| !**g && used(f)).map(|(f, _)| key(f.name)).collect::<Vec<_>>();
    if !guessed.is_empty() {
        for o in out.iter_mut().filter(|o| matches!(o.verdict, Some(Verdict::Pass | Verdict::Fail))) {
            o.verdict = Some(Verdict::NotChecked);
            o.note = Some(format!("give {} too. A starting value is not your circuit", guessed.join(", ")));
        }
    }
    let count = |v: Verdict| out.iter().filter(|o| o.verdict == Some(v)).count();
    let (bad, open, all) = (count(Verdict::Fail), count(Verdict::NotChecked), out.iter().filter(|o| o.verdict.is_some()).count());
    let whole = if bad > 0 { Some(Verdict::Fail) } else if open > 0 { Some(Verdict::NotChecked) } else if all > 0 { Some(Verdict::Pass) } else { None };
    let code = match whole { Some(Verdict::Fail) => 3, Some(Verdict::NotChecked) => 5, _ => 0 };
    if as_json {
        let inputs = c.fields.iter().zip(&v).zip(&given).filter(|((f, _), _)| used(f)).map(|((f, v), g)| input(c, f, *v, *g)).collect::<Vec<_>>();
        let outputs = out.iter().map(|o| json!({ "name": o.name, "key": key(o.name), "value": o.value, "unit": o.unit, "main": o.main, "verdict": o.verdict.map(Verdict::words), "note": o.note })).collect::<Vec<_>>();
        return Ok((pretty(&json!({ "id": c.id, "title": c.title, "how": c.how, "not_covered": c.not_covered(), "verdict": whole.map(Verdict::words), "inputs": inputs, "outputs": outputs })), code, v));
    }
    let mut text = match whole {
        Some(Verdict::Pass) => format!("PASS: {all} of {all} held\n"),
        Some(Verdict::Fail) => format!("FAIL: {bad} of {all} did not hold{}\n", if open > 0 { format!(", {open} not checked") } else { String::new() }),
        Some(Verdict::NotChecked) => format!("Not checked: {open} of {all}\n"),
        None => String::new(),
    };
    text += &format!("{}\n{}\n{}\n", c.title, c.how, c.not_covered().map_or(String::new(), |n| format!("{n}\n")));
    for ((f, v), g) in c.fields.iter().zip(&v).zip(&given).filter(|((f, _), _)| used(f)) {
        let more = match (g, f.pick.is_empty()) {
            (true, _) => String::new(),
            (false, true) => "  starting value".into(),
            (false, false) => format!("  starting value, of: {}", f.pick.iter().map(|w| key(w)).collect::<Vec<_>>().join(", ")),
        };
        text += &format!("  {} = {}{more}\n", key(f.name), if f.pick.is_empty() { short(*v, f.unit) } else { key(&shown(f, *v)) });
    }
    text.push('\n');
    out.iter().for_each(|o| text += &row(o));
    Ok((text, code, v))
}

fn row(o: &Out) -> String {
    let note = o.says().map_or(String::new(), |n| format!("\n      {n}"));
    format!("  {:<44} {}{note}\n", o.name, short(o.value, o.unit))
}
