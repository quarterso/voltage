//! Limits written in a drawing, held by `voltage check`: the first line, the JSON and the exit codes.

use std::path::PathBuf;
use std::process::{Command, Output};

/// The sample with limits in its drawing, written as a file, with its limit lines changed by `edit`.
struct Drawing(PathBuf);

impl Drawing {
    fn new(name: &str, edit: impl Fn(String) -> String) -> Drawing {
        let text = edit(voltage::samples::SAMPLES.iter().find(|s| s.id == "rc-limits").unwrap().sheet().write());
        let dir = std::env::temp_dir().join(format!("voltage-sim-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join(format!("{name}.asc"));
        std::fs::write(&f, text).unwrap();
        Drawing(f)
    }

    fn check(&self, more: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_voltage")).arg("check").arg(&self.0).args(more).output().unwrap()
    }

    /// Where the window keeps the limits of this drawing.
    fn beside(&self) -> PathBuf {
        self.0.with_extension("limits.txt")
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
        std::fs::remove_file(self.beside()).ok();
        std::fs::remove_dir(self.0.parent().unwrap()).ok();
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_failed_limit_in_the_drawing_gives_exit_3_and_says_so_in_the_first_line() {
    let d = Drawing::new("fails", |t| t);
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), String::from_utf8_lossy(&o.stderr));
    let text = out(&o);
    let mut lines = text.lines();
    assert!(lines.next().unwrap().starts_with("1 of 2 checks failed. Failed: vtop: 4.9"), "{text}");
    assert!(lines.next().unwrap().starts_with("FAIL"), "failures come first: {text}");
    assert!(lines.next().unwrap().starts_with("PASS"), "{text}");
}

#[test]
fn the_json_has_every_check_and_the_same_exit_code() {
    let d = Drawing::new("json", |t| t);
    let o = d.check(&["--json"]);
    assert_eq!(o.status.code(), Some(3));
    let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((j["exit_code"].as_i64(), j["limits_in_the_drawing"].as_i64()), (Some(3), Some(2)));
    assert_eq!(j["checks"].as_array().unwrap().iter().map(|c| c["verdict"].as_str().unwrap()).collect::<Vec<_>>(), ["PASS", "FAIL"]);
}

#[test]
fn all_passed_is_0_and_a_meas_that_is_not_there_is_5() {
    let d = Drawing::new("passes", |t| t.replace(">= 4.99 V", ">= 4.9 V"));
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", out(&o));
    assert!(out(&o).starts_with("All 2 checks passed"), "{}", out(&o));
    let d = Drawing::new("open", |t| t.replace("* limit vtop", "* limit nowhere"));
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(5), "{}", out(&o));
    assert!(out(&o).contains("Not checked") && out(&o).contains("no .meas"), "{}", out(&o));
}

#[test]
fn a_limit_that_cannot_be_read_refuses_everything_with_exit_2() {
    let d = Drawing::new("unread", |t| t.replace("* limit vtop value >= 4.99 V", "* limit vtop >= 4.99"));
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
    assert!(String::from_utf8_lossy(&o.stderr).contains("* limit vtop >= 4.99"), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(out(&o).is_empty(), "nothing was checked, so nothing is said as a result");
    // And a drawing with no limit at all, and no file, is refused and not passed.
    let d = Drawing::new("none", |t| t.replace("* limit", "* note"));
    assert_eq!(d.check(&[]).status.code(), Some(2));
}

/// The sample with both of its own limits passing: vtop is 5 V * (1 - e^-5) = 4.966 V.
fn passing(name: &str) -> Drawing {
    Drawing::new(name, |t| t.replace(">= 4.99 V", ">= 4.9 V"))
}

/// The output rises to 4.966 V, so 1 V fails and 5 V passes. The window shows the failure, and the command said PASS.
#[test]
fn a_limit_in_the_file_beside_the_drawing_is_checked_and_named() {
    let d = passing("kept");
    std::fs::write(d.beside(), "V(out) max <= 1 V\n").unwrap();
    let o = d.check(&[]);
    let sum = quarter_report::sha256(b"V(out) max <= 1 V\n");
    assert_eq!(o.status.code(), Some(3), "{}", out(&o));
    assert!(out(&o).starts_with("1 of 3 checks failed"), "{}", out(&o));
    assert!(out(&o).contains("Limits file beside the drawing: kept.limits.txt, 1 limit.") && out(&o).contains(&sum), "{}", out(&o));
    let j: serde_json::Value = serde_json::from_slice(&d.check(&["--json"]).stdout).unwrap();
    assert_eq!((j["exit_code"].as_i64(), j["limits"].as_i64(), j["limits_in_the_drawing"].as_i64()), (Some(3), Some(3), Some(2)));
    assert_eq!(j["limits_beside_the_drawing"], serde_json::json!({"file": "kept.limits.txt", "sha256": sum, "limits": 1, "could_not_be_read": 0}));
    // Good limits there pass, with and without limits in the drawing.
    std::fs::write(d.beside(), "V(out) max <= 5 V\n").unwrap();
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", out(&o));
    assert!(out(&o).starts_with("All 3 checks passed"), "{}", out(&o));
    let d = Drawing::new("onlykept", |t| t.replace("* limit", "* note"));
    std::fs::write(d.beside(), "V(out) max <= 5 V\n").unwrap();
    assert_eq!(d.check(&[]).status.code(), Some(0));
    // A title alone is no limit, and nothing to check is refused.
    std::fs::write(d.beside(), "# Filter\n").unwrap();
    let o = d.check(&[]);
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
    assert!(String::from_utf8_lossy(&o.stderr).contains("NAME.limits.txt"));
}

#[test]
fn a_file_beside_the_drawing_that_cannot_be_read_is_not_checked_and_never_passes() {
    let d = passing("halfkept");
    for (bytes, says) in [(&b"V(out) max <= 5 V\nV(out) max <=\n"[..], "halfkept.limits.txt line 2"), (&[0xff, 0xfe, b'V', 0][..], "not a UTF-8 text file")] {
        std::fs::write(d.beside(), bytes).unwrap();
        let o = d.check(&[]);
        assert_eq!(o.status.code(), Some(5), "{}", out(&o));
        assert!(out(&o).contains("Not checked") && out(&o).contains(says), "{}", out(&o));
    }
    // A failure stays a failure when a different line cannot be read.
    std::fs::write(d.beside(), "V(out) max <= 1 V\nV(out) max <=\n").unwrap();
    assert_eq!(d.check(&[]).status.code(), Some(3));
    std::fs::remove_file(d.beside()).unwrap();
    std::fs::create_dir(d.beside()).unwrap();
    let o = d.check(&[]);
    std::fs::remove_dir(d.beside()).unwrap();
    assert_eq!(o.status.code(), Some(5), "{}", out(&o));
    assert!(out(&o).contains("could not be read"), "{}", out(&o));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("nowhere.txt", d.beside()).unwrap();
        assert_eq!(d.check(&[]).status.code(), Some(5), "a link to a file that is not there is not the same as no limits");
    }
}

#[test]
fn a_limits_file_that_is_named_is_checked_together_with_the_one_beside_the_drawing() {
    let d = passing("both");
    std::fs::write(d.beside(), "V(out) max <= 1 V\n").unwrap();
    let named = d.0.with_file_name("both-named.txt");
    std::fs::write(&named, "V(out) max <= 5 V\n").unwrap();
    let o = d.check(&["--limits", named.to_str().unwrap()]);
    let twice = d.check(&["--json", "--limits", d.beside().to_str().unwrap()]);
    std::fs::remove_file(&named).unwrap();
    assert_eq!(o.status.code(), Some(3), "{}", out(&o));
    assert!(out(&o).starts_with("1 of 4 checks failed") && out(&o).contains("Its limits were checked together with those in"), "{}", out(&o));
    // The same file named and beside the drawing counts once.
    let j: serde_json::Value = serde_json::from_slice(&twice.stdout).unwrap();
    assert_eq!((j["limits"].as_i64(), j["exit_code"].as_i64()), (Some(3), Some(3)), "{j}");
}

/// The report names every file that was read, also the models that the drawing includes and the limits.
#[test]
fn the_report_has_the_sum_of_the_model_file_and_of_the_limits() {
    let d = Drawing::new("sums", |t| t.replace(">= 4.99 V", ">= 4.9 V") + "TEXT 96 900 Left 2 !.include sums-models.lib\n");
    std::fs::write(d.beside(), "V(out) max <= 5 V\n").unwrap();
    let (models, page) = (d.0.with_file_name("sums-models.lib"), d.0.with_file_name("sums.html"));
    std::fs::write(&models, ".model MYD D(Is=1e-14)\n").unwrap();
    let o = d.check(&["--to", page.to_str().unwrap()]);
    let html = std::fs::read_to_string(&page).unwrap_or_default();
    std::fs::remove_file(&models).unwrap();
    std::fs::remove_file(&page).ok();
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), String::from_utf8_lossy(&o.stderr));
    for (name, text) in [("sums-models.lib", ".model MYD D(Is=1e-14)\n"), ("sums.limits.txt", "V(out) max <= 5 V\n")] {
        assert!(html.contains(&format!("<td>{name}</td><td>{}</td>", quarter_report::sha256(text.as_bytes()))), "{name}");
    }
}

/// A step into R = 100 ohm, L = 10 mH and C = 10 nF rings with a damping of R / 2 * sqrt(C / L) = 0.05, so by the closed form of
/// a second-order step it goes exp(-pi * 0.05 / sqrt(1 - 0.05^2)) = 85.4 % over its end value.
#[test]
fn the_overshoot_of_a_simulated_step_is_that_of_the_closed_form() {
    let dir = std::env::temp_dir().join(format!("voltage-sim-overshoot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "rlc").unwrap().sheet().write();
    let later = text.replace("PULSE(0 1 0 10n 10n 1m 2m)", "PULSE(0 1 300u 10n 10n 3m 8m)").replace(".tran 600u", ".tran 1500u");
    assert!(later.contains("300u") && later.contains("1500u"), "{text}");
    let (drawing, limits) = (dir.join("rlc.asc"), dir.join("l.txt"));
    std::fs::write(&drawing, later).unwrap();
    for (limit, code) in [("V(out) overshoot <= 90 %", 0), ("V(out) overshoot <= 80 %", 3), ("V(out) fall time <= 1 s", 5)] {
        std::fs::write(&limits, limit).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("check").arg(&drawing).arg("--limits").arg(&limits).arg("--json").output().unwrap();
        assert_eq!(o.status.code(), Some(code), "{limit}: {}{}", out(&o), String::from_utf8_lossy(&o.stderr));
        let j: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        if code != 5 {
            let v = j["checks"][0]["value"].as_f64().unwrap();
            assert!((v - 85.4).abs() < 1.5, "{v}");
        }
    }
    std::fs::remove_dir_all(&dir).ok();
}
