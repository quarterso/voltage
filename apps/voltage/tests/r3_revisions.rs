//! Through the real program: a design of two files is released twice. From A to B the board changes, a BOM is added and
//! the notes are removed.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn say(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(args).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }
    /// Releases the design, and gives the sum that was printed.
    fn release(&self, rev: &str) -> String {
        let (code, said) = self.say(&["release", "design", "--to", &format!("releases/{rev}"), "--rev", rev, "--by", "Ada"]);
        assert_eq!(code, 0, "{said}");
        said.lines().find_map(|l| l.strip_prefix("SHA-256 of the record: ")).unwrap().trim().to_string()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn row_149_the_release_records_of_a_design_and_what_changed_between_them() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-revisions-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(d.0.join("design")).unwrap();
    std::fs::create_dir_all(d.0.join("releases")).unwrap();
    assert_eq!(d.say(&["revisions", "releases"]).0, 2);
    d.put("design/board.kicad_pcb", "one");
    d.put("design/notes.txt", "n");
    let a = d.release("A");
    d.put("design/board.kicad_pcb", "two");
    d.put("design/bom.csv", "Ref\n");
    std::fs::remove_file(d.0.join("design/notes.txt")).unwrap();
    let b = d.release("B");
    d.put("register.csv", &format!("Revision,Record SHA-256,Why\nA,{a},First build\nB,{b},Wider 5 V track\n"));
    let go = || d.say(&["revisions", "releases", "--register", "register.csv", "--design", "design"]);
    let (code, said) = go();
    assert!(code == 0 && said.contains("All 4 checks passed") && said.contains("2 releases, the last is revision B."), "{code} {said}");
    assert!(said.contains("by Ada (First build): the first, 2 files.") && said.contains("by Ada (Wider 5 V track): changed board.kicad_pcb, added bom.csv, removed notes.txt.") && said.contains("design is the same as revision B."), "{said}");
    // Work goes on: that is said, and the releases are still good.
    d.put("design/board.kicad_pcb", "three");
    let (code, said) = go();
    assert!(code == 0 && said.contains("design since revision B: changed board.kicad_pcb. This is not released."), "{code} {said}");
    // Without a register a rewritten record would not show, so it is not checked.
    let (code, said) = d.say(&["revisions", "releases"]);
    assert!(code == 5 && said.contains("There is no register") && said.contains("Two releases are of one day"), "{code} {said}");
    // A file of revision A is changed; then its record is rewritten to fit; then the release is gone.
    d.put("releases/A/notes.txt", "m");
    let (code, said) = go();
    assert!(code == 3 && said.contains("changed: notes.txt"), "{code} {said}");
    d.put("releases/A/notes.txt", "n");
    let record = std::fs::read_to_string(d.0.join("releases/A/MANIFEST.csv")).unwrap();
    d.put("releases/A/MANIFEST.csv", &record.replacen("Ada", "Bob", 1));
    let (code, said) = go();
    assert!(code == 3 && said.contains("the record has another sum than in the register"), "{code} {said}");
    std::fs::remove_dir_all(d.0.join("releases/A")).unwrap();
    let (code, said) = go();
    assert!(code == 3 && said.contains("revision A: its release is there: no folder in releases has it"), "{code} {said}");
}

fn git(d: &Dir, args: &[&str]) {
    let o = Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@e.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", "-c", "core.autocrlf=false", "-c", "init.defaultBranch=main"]).args(args).current_dir(&d.0).output().expect("git runs");
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// The design is a folder of a Git project. Revision A is released from the tag rev-A, and B from what was never committed.
#[test]
fn row_149_every_release_is_held_against_its_commit_in_git() {
    let d = Dir(std::env::temp_dir().join(format!("voltage-revisions-git-{}", std::process::id())));
    std::fs::remove_dir_all(&d.0).ok();
    std::fs::create_dir_all(d.0.join("design")).unwrap();
    std::fs::create_dir_all(d.0.join("releases")).unwrap();
    git(&d, &["init", "-q"]);
    d.put("README", "not a part of the design");
    d.put("design/board.kicad_pcb", "one\n");
    d.put("design/.gitignore", "*.lck\n");
    git(&d, &["add", "README", "design"]);
    git(&d, &["commit", "-q", "-m", "A"]);
    git(&d, &["tag", "rev-A"]);
    let a = d.release("A");
    let go = |rows: &str| {
        d.put("register.csv", &format!("Revision,Record SHA-256,Why,Commit\n{rows}"));
        d.say(&["revisions", "releases", "--register", "register.csv", "--design", "design"])
    };
    let (code, said) = go(&format!("A,{a},First build,rev-A\n"));
    assert!(code == 0 && said.contains("[PASS]        A revision A: its files are the ones of its commit: commit rev-A") && said.contains("[PASS]        Design every file is under version control"), "{code} {said}");
    // B is released with a change that is not committed, and with a file that Git does not know.
    d.put("design/board.kicad_pcb", "two\n");
    d.put("design/bom.csv", "Ref\n");
    let b = d.release("B");
    let rows = |commit: &str| format!("A,{a},First build,rev-A\nB,{b},Wider track,{commit}\n");
    let (code, said) = go(&rows("rev-A"));
    assert!(code == 3 && said.contains("commit rev-A: bom.csv is not in it; board.kicad_pcb is another one there") && said.contains("not in Git: bom.csv"), "{code} {said}");
    git(&d, &["add", "design"]);
    // Added is not committed.
    assert!(go(&rows("rev-A")).1.contains("not in Git: bom.csv"));
    git(&d, &["commit", "-q", "-m", "B"]);
    git(&d, &["tag", "rev-B"]);
    assert_eq!(go(&rows("rev-B")).0, 0);
    // A later commit has a file that was not released. A commit that is not there, or none, is not checked.
    d.put("design/notes.txt", "n");
    git(&d, &["add", "design"]);
    git(&d, &["commit", "-q", "-m", "C"]);
    let (code, said) = go(&rows("main"));
    assert!(code == 3 && said.contains("notes.txt is in it and was not released"), "{code} {said}");
    let (code, said) = go(&rows("rev-X"));
    assert!(code == 5 && said.contains("Git has no commit rev-X"), "{code} {said}");
    assert_eq!(go(&rows("")).0, 5);
    assert_eq!(go(&rows("--all")).0, 5);
    // The commits are of no use without the folder.
    assert_eq!(d.say(&["revisions", "releases", "--register", "register.csv"]).0, 2);
}
