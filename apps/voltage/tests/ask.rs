//! A question for an agent, asked of a small program of our own that plays the agent. No real agent and no network.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use voltage::ask::{Found, ask, find_in};

/// A folder with a program in it that is called like an agent.
fn stage(name: &str, program: &str, script: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("voltage-ask-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(program);
    // Written by another process: a file that this one still holds open for writing, or a child that another test starts
    // took along, cannot be run ("Text file busy").
    let mut w = std::process::Command::new("/bin/sh").args(["-c", "cat > \"$0\" && chmod 755 \"$0\""]).arg(&p).stdin(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Write::write_all(&mut w.stdin.take().unwrap(), format!("#!/bin/sh\n{script}\n").as_bytes()).unwrap();
    assert!(w.wait().unwrap().success());
    d
}

fn found(d: &Path) -> Found {
    let mut f = find_in(&[d.to_path_buf()]);
    assert_eq!(f.len(), 1);
    f.remove(0)
}

const SECONDS: Duration = Duration::from_secs(20);

#[test]
fn the_agent_gets_the_text_in_an_empty_folder_and_no_tool() {
    let d = stage("text", "claude", "echo \"files: $(ls -A | wc -l | tr -d ' ')\"; for a in \"$@\"; do echo \"arg:$a:\"; done; echo said:; cat");
    let t = ask(&found(&d), "Question: why\n& \"quotes\" $HOME `id`\n", &AtomicBool::new(false), SECONDS).unwrap();
    assert!(t.starts_with("files: 0\n"), "{t}");
    assert!(t.contains("arg:--tools:\narg::\n") && t.contains("arg:--strict-mcp-config:"), "{t}");
    assert!(t.ends_with("said:\nQuestion: why\n& \"quotes\" $HOME `id`"), "what a person types comes through as it is: {t}");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_agent_that_fails_or_hangs_is_told_about() {
    let no = AtomicBool::new(false);
    let d = stage("fails", "codex", "echo 'Please sign in first' >&2; exit 1");
    let e = ask(&found(&d), "x", &no, SECONDS).unwrap_err();
    assert_eq!(e, "Codex ended without an answer. Please sign in first");
    let _ = std::fs::remove_dir_all(d);
    let d = stage("old", "claude", "echo \"error: unknown option '--safe-mode'\" >&2; exit 1");
    assert!(ask(&found(&d), "x", &no, SECONDS).unwrap_err().ends_with("too old for Voltage: update it and ask again."));
    let _ = std::fs::remove_dir_all(d);
    let d = stage("empty", "claude", "cat > /dev/null");
    assert!(ask(&found(&d), "x", &no, SECONDS).unwrap_err().contains("answered with nothing"));
    let _ = std::fs::remove_dir_all(d);
    // With a program of its own that holds the pipes.
    let d = stage("hangs", "claude", "sleep 60 & sleep 60");
    let began = Instant::now();
    assert!(ask(&found(&d), "x", &no, Duration::from_millis(300)).unwrap_err().contains("was stopped"));
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(ask(&found(&d), "x", &stop, SECONDS).unwrap_err(), "Stopped.");
    });
    assert!(began.elapsed() < Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(d);
    // More than a pipe holds, both ways.
    let d = stage("much", "claude", "cat > /dev/null; i=0; while [ $i -lt 9000 ]; do echo 'a line that is there to fill the pipe up to its end and over it'; i=$((i+1)); done");
    let t = ask(&found(&d), &"y".repeat(110_000), &no, SECONDS).unwrap();
    assert!(t.len() > 300_000 && t.len() <= 400_000);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_command_line_asks_and_leaves_the_drawing_as_it_was() {
    let d = stage("line", "claude", "grep -E '^(Question|- V\\(out\\) =|- R2)'; echo changed > ./drawing.asc");
    let file = d.join("drawing.asc");
    let text = voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap().sheet().write();
    std::fs::write(&file, &text).unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).env("PATH", format!("{}:/usr/bin:/bin", d.display())).env("HOME", &d).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let f = file.to_str().unwrap();
    let (code, out, err) = run(&["ask", f, "Why is it 6.9 V?", "--agent", "claude"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Question: Why is it 6.9 V?") && out.contains("- R2: Resistor, 2.2k") && out.contains("- V(out) = 6.88 V"), "{out}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text, "the drawing is as it was");
    // What would be sent, without starting anything.
    let (code, out, _) = run(&["ask", f, "Why?", "--show"]);
    assert!(code == Some(0) && out.contains("Question: Why?") && out.contains("The netlist that was worked out"), "{out}");
    let (code, _, err) = run(&["ask", f, "Why?", "--agent", "codex"]);
    assert!(code == Some(2) && err.contains("Codex is not on this computer"), "{err}");
    // The steps need no agent at all.
    let (code, out, err) = run(&["steps", f, "--part", "R2"]);
    assert!(code == Some(0) && out.contains("What R2 sees") && out.contains("VTh = 10.0 V") && out.contains("Wire out: 6.88 V"), "{out} {err}");
    assert_eq!(run(&["steps", f, "--part", "R9"]).0, Some(2));
    let _ = std::fs::remove_dir_all(d);
}
