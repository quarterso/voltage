//! Through the real program: a release is made, verified, and then changed in three ways.

use std::process::Command;

#[test]
fn row_97_a_frozen_design_package_with_its_record() {
    let dir = std::env::temp_dir().join(format!("voltage-release-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(dir.join("design/gerber")).unwrap();
    std::fs::write(dir.join("design/board.kicad_pcb"), "(kicad_pcb)\n").unwrap();
    std::fs::write(dir.join("design/gerber/top.gbr"), "G04*\n").unwrap();
    std::fs::write(dir.join("design/.history"), "x").unwrap();
    let say = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("release").args(args).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&["design", "--to", "revB", "--rev", "B", "--by", "Ada"]);
    assert!(code == 0 && said.contains("2 files in revB") && said.contains("Not copied: .history"), "{code} {said}");
    let sum = said.split("SHA-256 of the record: ").nth(1).unwrap().lines().next().unwrap().to_string();
    assert_eq!(say(&["design", "--to", "revB", "--rev", "B", "--by", "Ada"]).0, 2);
    assert_eq!(say(&["design", "--to", "design/rel", "--rev", "B", "--by", "Ada"]).0, 2);
    assert_eq!(say(&["--verify", "revB"]).0, 5);
    assert_eq!(say(&["--verify", "revB", "--sum", &sum]).0, 0);
    std::fs::write(dir.join("revB/board.kicad_pcb"), "(kicad_pcb )\n").unwrap();
    std::fs::remove_file(dir.join("revB/gerber/top.gbr")).unwrap();
    std::fs::write(dir.join("revB/new.txt"), "x").unwrap();
    let (code, said) = say(&["--verify", "revB", "--sum", &sum]);
    assert!(code == 3 && said.contains("changed: board.kicad_pcb") && said.contains("missing: gerber/top.gbr") && said.contains("added: new.txt"), "{code} {said}");
    // A name that could not be verified is not released.
    // Windows has no such name: there it is a second content of the file "a".
    if !cfg!(windows) {
        std::fs::write(dir.join("design/a:b.txt"), "x").unwrap();
        assert_eq!(say(&["design", "--to", "revC", "--rev", "C", "--by", "Ada"]).0, 2);
        assert!(!dir.join("revC").exists());
    }
    let record = std::fs::read_to_string(dir.join("revB/MANIFEST.csv")).unwrap();
    // On Windows a \ divides folders too, and \\host\share is another computer.
    for name in [r"..\design\board.kicad_pcb", r"\\host\share\board.kicad_pcb"] {
        std::fs::write(dir.join("revB/MANIFEST.csv"), record.replace("board.kicad_pcb", name)).unwrap();
        let (code, said) = say(&["--verify", "revB"]);
        assert!(code == 2 && said.contains("outside the release"), "{code} {said}");
    }
    std::fs::write(dir.join("revB/MANIFEST.csv"), &record[..record.len() - 7]).unwrap();
    assert_eq!(say(&["--verify", "revB"]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
