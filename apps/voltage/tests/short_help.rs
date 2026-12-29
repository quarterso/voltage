//! A wrong or a missing argument is answered with one line that says what is wrong and the usage of that command, and `--help` after a command
//! shows that command alone. The whole help pushed the answer out of a terminal that shows only the end.

use std::process::Command;

fn said(words: &[&str]) -> (Option<i32>, String, String) {
    let folder = std::env::temp_dir().join(format!("voltage-short-help-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(words).current_dir(&folder).output().unwrap();
    (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}

/// The commands that the whole help names, each once.
fn commands() -> Vec<String> {
    let (code, whole, err) = said(&["--help"]);
    assert!(code == Some(0) && err.is_empty(), "{code:?} {err}");
    let mut all: Vec<String> = whole.lines().filter(|l| !l.starts_with("        ")).filter_map(|l| l.trim_start().trim_start_matches("usage: ").strip_prefix("voltage ")).filter_map(|l| l.split_whitespace().next()).map(String::from).collect();
    all.sort();
    all.dedup();
    assert!(all.len() > 60, "{all:?}");
    all
}

#[test]
fn the_help_of_a_command_shows_that_command_only() {
    let all = commands();
    for c in &all {
        let (code, out, err) = said(&[c, "--help"]);
        assert!(code == Some(0) && err.is_empty(), "{c}: {code:?} {err}");
        assert!(out.contains(&format!("voltage {c}")), "{c}: {out}");
        assert!(out.lines().count() < 40, "{c}: {out}");
        let other = out.lines().filter_map(|l| l.trim_start().trim_start_matches("usage: ").strip_prefix("voltage ")).filter_map(|l| l.split_whitespace().next()).find(|w| w != c && all.iter().any(|a| a == w));
        assert_eq!(other, None, "{c}: {out}");
        assert_eq!(said(&["help", c]), (code, out, err), "{c}");
    }
}

#[test]
fn a_wrong_argument_is_named_with_the_usage_of_its_command() {
    for (words, says, command) in [
        // The commands of the program itself, and one of the many that have their own usage.
        (&["check"][..], "voltage check needs DRAWING.asc|PROJECT.\nusage: voltage check ", "voltage check "),
        (&["compare", "a.csv"], "voltage compare needs A B. Only 1 of these 2 is given.\nusage: voltage compare A B ", "voltage compare "),
        (&["steps", "a.asc", "--prat", "R1"], "voltage steps: the option --prat is not in its usage.\nusage: voltage steps ", "voltage steps "),
        (&["compare", "a.csv", "b.csv", "--key"], "voltage compare: --key needs a value.\nusage: voltage compare ", "voltage compare "),
        (&["memmap"], "voltage memmap needs MAP.csv.\nusage: voltage memmap MAP.csv ", "voltage memmap "),
    ] {
        let (code, out, err) = said(words);
        assert!(code == Some(2) && out.is_empty() && err.starts_with(says), "{words:?}: {code:?} {out} {err}");
        assert!(err.lines().count() < 20, "{words:?}: {err}");
        assert!(err.lines().skip(1).filter_map(|l| l.trim_start().trim_start_matches("usage: ").strip_prefix("voltage ")).all(|l| command.ends_with(&format!(" {} ", l.split(' ').next().unwrap()))), "{words:?}: {err}");
    }
    let (code, out, err) = said(&["chekc", "a.asc"]);
    assert_eq!((code, out.as_str(), err.as_str()), (Some(2), "", "There is no command \"chekc\".\nusage: voltage COMMAND ...\nEvery command: voltage --help\n"));
}
