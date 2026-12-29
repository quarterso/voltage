use super::*;

/// Files that no app compares stay with their lines, and so do two versions that are the same.
#[test]
fn files_no_app_knows_are_left_to_their_lines() {
    for (n, a, b) in [("main.c", "int a;", "int b;"), ("people.csv", "first,last\na,b\n", "first,last\na,c\n"), ("bom.csv", "Reference,Value\nR1,1k\n", "Reference,Value\nR1,1k\n"), ("data.csv", "Reference,Value\nR1,1k\n", "time,alt\n0,1\n")] {
        assert_eq!(explain_here(Path::new(n), a.as_bytes(), b.as_bytes(), None), None, "{n}");
    }
}

#[test]
fn numbers_are_written_as_a_person_would() {
    assert_eq!(["3", "0.1", "1250.5", "1.200e-9", "no number"].map(String::from).to_vec(), vec![num(3.), num(0.1), num(1250.5), num(1.2e-9), num(f64::NAN)]);
}

const BOM_A: &str = "Reference,Value,Footprint\nR1,10k,0402\n";
const BOM_B: &str = "Reference,Value,Footprint\nR1,4.7k,0402\n";

fn cards(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quarter-explain-cards-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// With no other Quarter app on this computer, Kernel says which app to install to see what changed, and shows the plain
/// lines that changed. It never guesses what they mean.
#[test]
fn with_no_other_app_installed_it_names_the_app_that_explains_the_file() {
    let d = cards("none");
    // explain() looks where the apps leave their cards: here, none.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &d) };
    unsafe { std::env::set_var("APPDATA", &d) };
    let t = explain(Path::new("hw/bom.csv"), BOM_A.as_bytes(), BOM_B.as_bytes()).expect("a parts list is Voltage's");
    assert_eq!((t.by.as_str(), t.file.as_str()), ("Voltage", "circuit parts list"));
    assert_eq!(t.headline, "Install Voltage to see what changed in this circuit parts list");
    assert_eq!(t.lines, vec![line(Sort::Changed, "Line 2", "line", "R1,10k,0402", "R1,4.7k,0402")]);
    assert!(t.not_checked[0].contains("Voltage is not installed on this computer"), "{t:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// When the app is installed, its own program reads the two versions and its answer is what Kernel shows.
#[cfg(unix)]
#[test]
fn the_installed_app_answers_for_its_files() {
    use std::os::unix::fs::PermissionsExt;
    let d = cards("here");
    let program = d.join("voltage-app");
    let answer = r#"{"by":"Voltage","file":"circuit parts list","headline":"1 change to a part","lines":[{"sort":"changed","what":"R1","field":"value","before":"10k","after":"4.7k"}],"more":0,"not_checked":[],"refused":null}"#;
    std::fs::write(&program, format!("#!/bin/sh\n[ \"$1\" = --explain ] && [ -f \"$3\" ] && [ -f \"$4\" ] && echo '{answer}'\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    quarter_link::announce_answering(&d, AppId::Voltage, "0.0.5", &program, &["explain"]).unwrap();
    let t = explain_here(Path::new("hw/bom.csv"), BOM_A.as_bytes(), BOM_B.as_bytes(), Some(&d)).unwrap();
    assert_eq!(t.headline, "1 change to a part");
    assert_eq!((t.lines[0].before.as_str(), t.lines[0].after.as_str()), ("10k", "4.7k"));
    // A program that fails says so, and names the app.
    std::fs::write(&program, "#!/bin/sh\nexit 3\n").unwrap();
    let t = explain_here(Path::new("hw/bom.csv"), BOM_A.as_bytes(), BOM_B.as_bytes(), Some(&d)).unwrap();
    assert!(t.not_checked[0].starts_with("Voltage did not answer: it ended with 3"), "{t:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// An older app says nothing of answering on its card. It would open its window on --explain and Kernel would wait,
/// so it is never started: Kernel says to update it, at once.
#[cfg(unix)]
#[test]
fn an_older_app_is_never_started() {
    use std::os::unix::fs::PermissionsExt;
    let d = cards("older");
    let (program, started) = (d.join("voltage-app"), d.join("started"));
    std::fs::write(&program, format!("#!/bin/sh\ntouch '{}'\nsleep 30\n", started.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    quarter_link::announce(&d, AppId::Voltage, "0.0.5", &program).unwrap();
    let at = std::time::Instant::now();
    let t = explain_here(Path::new("hw/bom.csv"), BOM_A.as_bytes(), BOM_B.as_bytes(), Some(&d)).unwrap();
    assert!(at.elapsed() < std::time::Duration::from_secs(2), "no wait");
    assert!(!started.exists(), "the older app was started");
    assert!(t.not_checked[0].contains("older") && t.not_checked[0].contains("Update Voltage"), "{t:?}");
    assert_eq!(t.headline, "Update Voltage to see what changed in this circuit parts list");
    let _ = std::fs::remove_dir_all(&d);
}

/// When no lines can be shown, Kernel does not say that these are the lines that changed: a binary file, and a pair too
/// large to set side by side.
#[test]
fn first_ten_no_lines_shown_says_no_lines() {
    let stl = |n: u8| { let mut b = vec![0u8; 84]; b.extend([n, 0xff, 0xfe, 0x00, 0x80]); b };
    let row = |i: usize, v: &str| format!("R{i},{v},0402\n");
    let (mut big_a, mut big_b) = (String::from("Reference,Value,Footprint\n"), String::from("Reference,Value,Footprint\n"));
    for i in 0..2100 {
        big_a.push_str(&row(i, "10k"));
        big_b.push_str(&row(i, if i % 2 == 0 { "4.7k" } else { "10k" }));
    }
    for (name, a, b) in [("frame/arm.stl", stl(1), stl(2)), ("hw/bom.csv", big_a.into_bytes(), big_b.into_bytes())] {
        let t = explain_here(Path::new(name), &a, &b, None).unwrap_or_else(|| panic!("{name} has an app"));
        assert!(t.lines.is_empty(), "{name}: {:?}", t.lines);
        assert!(t.not_checked[0].contains("is not installed on this computer"), "{name}: {t:?}");
        assert!(!t.not_checked[0].contains("these are the lines that changed"), "{name}: {t:?}");
    }
}
