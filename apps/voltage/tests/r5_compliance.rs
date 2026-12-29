//! Through the real program: made-up compliance files of a product X1. The words are those of 47 CFR 15.19, 15.21 and 15.105
//! and of annex IV of 2014/30/EU, copied from the eCFR and from EUR-Lex.

use std::path::Path;
use std::process::Command;

const DECLARATION: &str = "Supplier's Declaration of Conformity. Model X1. This device complies with part 15 of the FCC Rules. Operation is subject to the\nfollowing two conditions: (1) This device may not cause harmful interference, and (2) this device must accept any interference\nreceived, including interference that may cause undesired operation. Responsible party: Example Inc, 1 Main Street, Springfield, www.example.com\n";
const LABEL: &str = "Example X1. This device complies with part 15 of the FCC Rules. Operation is subject to the following two conditions: (1) This device may not cause harmful interference, and (2) this device must accept any interference received, including interference that may cause undesired operation.\n";
const USER: &str = "<p>X1. Changes or modifications not expressly approved by the party responsible for compliance could void the user's authority to operate the equipment.</p><p>This equipment has been tested and found to comply with the limits for a <b>Class B</b> digital device, pursuant to part 15 of the FCC Rules. However, there is no guarantee that interference will not occur in a particular installation.</p>\n";

fn fill(dir: &Path) {
    for (name, text) in [("report.txt", "Test report of model X1, FCC Part 15 subpart B\n"), ("sdoc.txt", DECLARATION), ("label.txt", LABEL), ("user.html", USER)] {
        std::fs::write(dir.join(name), text).unwrap();
    }
}

#[test]
fn row_141_a_compliance_file_with_reports_declarations_and_labels() {
    let dir = std::env::temp_dir().join(format!("voltage-compliance-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    fill(&dir);
    let sum = |name: &str| quarter_report::sha256(&std::fs::read(dir.join(name)).unwrap());
    let good = format!("Item,File,Text,Model,Date,Signed by,SHA-256\nTest report,report.txt,,X1,2026-03-01,Lab One,{}\nDeclaration,sdoc.txt,,X1,2026-03-05,Ada Byron,{}\nLabel,label.txt,,X1,,,{}\nUser information,user.html,,X1,,,{}\n", sum("report.txt"), sum("sdoc.txt"), sum("label.txt"), sum("user.html"));
    let say = |table: &str, market: &str, model: &str| {
        std::fs::write(dir.join("f.csv"), table).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["compliance", "f.csv", "--for", market, "--model", model, "--maker", "Example Inc"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(&good, "fcc", "X1");
    assert!(code == 0 && said.contains("declaration names Example Inc") && said.contains("label has the statement of 15.19") && said.contains("2026-03-05, and the last report 2026-03-01"), "{code} {said}");
    // A report of 0 bytes, with its words in a copy: the sum of nothing is right, and there is no report.
    std::fs::write(dir.join("report.pdf"), "").unwrap();
    let hollow = good.replace("Test report,report.txt,,", "Test report,report.pdf,report.txt,").replace(&sum("report.txt"), &sum("report.pdf"));
    let (code, said) = say(&hollow, "fcc", "X1");
    assert!(code == 5 && said.contains("There is nothing in this file: it has 0 bytes"), "{code} {said}");
    std::fs::write(dir.join("report.pdf"), "%PDF-1.7 made up").unwrap();
    let (code, said) = say(&good.replace("Test report,report.txt,,", "Test report,report.pdf,report.txt,").replace(&sum("report.txt"), &sum("report.pdf")), "fcc", "X1");
    assert_eq!(code, 0, "{said}");
    // Another model, a file that is missing, no signature, no sum, and a declaration from before the report.
    assert_eq!(say(&good, "fcc", "X10").0, 3);
    let (code, said) = say(&good.replace("label.txt", "none.txt"), "fcc", "X1");
    assert!(code == 3 && said.contains("none.txt was not opened"), "{code} {said}");
    let (code, said) = say(&good.replace("Ada Byron", ""), "fcc", "X1");
    assert!(code == 5 && said.contains("Nobody has signed it"), "{code} {said}");
    let (code, said) = say(&good.replace(&sum("label.txt"), ""), "fcc", "X1");
    assert!(code == 5 && said.contains(&format!("SHA-256 of label.txt: {}", sum("label.txt"))), "{code} {said}");
    assert_eq!(say(&good.replace("2026-03-05", "2026-02-05"), "fcc", "X1").0, 3);
    let (code, said) = say(good.split_once("User information").unwrap().0, "fcc", "X1");
    assert!(code == 3 && said.contains("user information is in the file"), "{code} {said}");
    assert_eq!(say(&good.replace("report.txt", "../report.txt"), "fcc", "X1").0, 3);
    // A file that changed after it was signed, and one that lost a sentence.
    std::fs::write(dir.join("sdoc.txt"), DECLARATION.replace("must accept any interference", "accepts interference")).unwrap();
    let (code, said) = say(&good, "fcc", "X1");
    assert!(code == 3 && said.contains("[FAIL]        declaration sdoc.txt is the file of the table") && said.contains("[FAIL]        declaration says that it accepts any interference"), "{code} {said}");
    // A label without the statement fails; with it in the manual only, a person has to say that the device is too small. Other words
    // for the user, and a responsible party that nobody can reach, are left open. A responsible party of another name is a fail.
    let with = |name: &str, text: &str| {
        fill(&dir);
        let old = sum(name);
        std::fs::write(dir.join(name), text).unwrap();
        good.replace(&old, &sum(name))
    };
    let (code, said) = say(&with("label.txt", "Example X1\n"), "fcc", "X1");
    assert!(code == 3 && said.contains("[FAIL]        label has the statement of 15.19"), "{code} {said}");
    let bare = with("user.html", &format!("{USER}{LABEL}"));
    let both = bare.replace(&sum("label.txt"), &quarter_report::sha256(b"Example X1\n"));
    std::fs::write(dir.join("label.txt"), "Example X1\n").unwrap();
    let (code, said) = say(&both, "fcc", "X1");
    assert!(code == 5 && said.contains("15.19(a)(5)"), "{code} {said}");
    let (code, said) = say(&with("user.html", "Manual of X1\n"), "fcc", "X1");
    assert!(code == 5 && said.contains("The usual words are not in it"), "{code} {said}");
    let (code, said) = say(&with("sdoc.txt", &DECLARATION.replace("www.example.com", "IL 62701-1234")), "fcc", "X1");
    assert!(code == 5 && said.contains("2.1077 asks for one"), "{code} {said}");
    // A day and the number beside it have ten digits together.
    let (code, said) = say(&with("sdoc.txt", &DECLARATION.replace("www.example.com", "2026-03-05 47 CFR")), "fcc", "X1");
    assert!(code == 5 && said.contains("2.1077 asks for one"), "{code} {said}");
    assert_eq!(say(&with("sdoc.txt", &DECLARATION.replace("www.example.com", "+1 217-555-0123")), "fcc", "X1").0, 0);
    let (code, said) = say(&with("sdoc.txt", &DECLARATION.replace("Example Inc", "")), "fcc", "X1");
    assert!(code == 3 && said.contains("[FAIL]        declaration names Example Inc"), "{code} {said}");
    // The words of a PDF are not read, and a copy of them is.
    fill(&dir);
    std::fs::write(dir.join("report.pdf"), b"%PDF-1.7 \xff\xfe").unwrap();
    let pdf = good.replace("report.txt,,", "report.pdf,,").replace(&sum("report.txt"), &sum("report.pdf"));
    let (code, said) = say(&pdf, "fcc", "X1");
    assert!(code == 5 && said.contains("The words of report.pdf were not read"), "{code} {said}");
    assert_eq!(say(&pdf.replace("report.pdf,,", "report.pdf,report.txt,"), "fcc", "X1").0, 0);
    // The EU: a label whose only "ce" is inside "device" has no CE mark.
    for (name, text) in [
        ("emc.txt", "Test report, model X1, EN 55032 and EN 55035\n"),
        ("tech.txt", "Technical documentation of X1, with its risk assessment\n"),
        ("rohs.txt", "X1, assessed by EN IEC 63000\n"),
        ("doc.txt", "EU declaration of conformity. Model X1. Example Inc, 1 Main Street. This declaration of conformity is issued under the sole responsibility of the manufacturer. 2014/30/EU, 2011/65/EU. EN 55032, EN 55035, EN IEC 63000.\n"),
        ("eulabel.txt", "Example Inc, 1 Main Street. Device X1 CE\n"),
        ("man.txt", "Manual of X1\n"),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let eu = [("Test report", "emc.txt", "2026-03-01,Lab One"), ("Technical documentation", "tech.txt", ","), ("Substances", "rohs.txt", "2026-03-02,Lab Two"), ("Declaration", "doc.txt", "2026-03-05,Ada Byron"), ("Label", "eulabel.txt", ","), ("User information", "man.txt", ",")]
        .iter().fold("Item,File,Text,Model,Date,Signed by,SHA-256\n".to_string(), |s, (item, name, by)| s + &format!("{item},{name},,X1,{by},{}\n", sum(name)));
    let (code, said) = say(&eu, "eu", "X1");
    assert_eq!(code, 0, "{said}");
    std::fs::write(dir.join("eulabel.txt"), "Example device X1\n").unwrap();
    let (code, said) = say(&eu, "eu", "X1");
    assert!(code == 3 && said.contains("[FAIL]        label has the CE mark"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}

/// The declaration and the label are written from the facts of the product, and the check of the same command then holds them: not before a person
/// has signed, and only as they were signed.
#[test]
fn row_141_the_declaration_and_the_label_are_written_for_a_person_to_sign() {
    let dir = std::env::temp_dir().join(format!("voltage-declare-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.txt"), "Test report of model X1, FCC Part 15 subpart B, EN 55032:2015 and EN 55035:2017\n").unwrap();
    let facts = "Field,Value\nProduct,Logger <8 channels>\nAddress,\"1 Main Street, Springfield\"\nPlace,Springfield\nSigner,Ada Byron\nFunction,Head of hardware\nReport,report.txt\nReport date,2026-03-01\nReport by,Lab One\n";
    let run = |facts: Option<&str>, table: &str, market: &str, more: &[&str]| {
        if let Some(f) = facts {
            std::fs::write(dir.join("facts.csv"), f).unwrap();
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["compliance", table, "--for", market, "--model", "X1", "--maker", "Example & Sons Inc"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let sum = |name: &str| quarter_report::sha256(&std::fs::read(dir.join(name)).unwrap());
    // What is missing, and what is no contact, writes nothing. Without a test report nothing is declared.
    let fcc = format!("{facts}Contact,www.example.com\nClass,B\n");
    for bad in [facts.to_string(), fcc.replace("Class,B", "Class,C"), fcc.replace("www.example.com", "ask us"), fcc.replace("Signer,Ada Byron\n", ""), fcc.replace("report.txt", "none.txt"), fcc.replace("report.txt", "../report.txt"), fcc.replace("2026-03-01", "2999-03-01"), fcc.replace("Place,", "Town,")] {
        let (code, said) = run(Some(&bad), "facts.csv", "fcc", &["--draft", "files.csv"]);
        assert!(code == 2 && !dir.join("files.csv").exists() && !dir.join("declaration.html").exists(), "{code} {said}");
    }
    let (code, said) = run(Some(&fcc), "facts.csv", "fcc", &["--draft", "files.csv"]);
    assert!(code == 0 && said.contains("not signed: declaration.html, label.html, user.html, files.csv."), "{code} {said}");
    let declaration = read("declaration.html");
    assert!(declaration.contains("Logger &lt;8 channels&gt;") && declaration.contains("Example &amp; Sons Inc<br>1 Main Street, Springfield<br>www.example.com") && declaration.contains("Ada Byron, Head of hardware"), "{declaration}");
    assert!(read("user.html").contains("Reorient or relocate the receiving antenna."));
    // Nobody has signed: no pass.
    let (code, said) = run(None, "files.csv", "fcc", &[]);
    assert!(code == 5 && said.contains("Nobody has signed it") || code == 5 && said.contains("Date is no day"), "{code} {said}");
    assert!(!said.contains("[FAIL]"), "{said}");
    // A person signs, and puts in the day, the name and the sum.
    let table = read("files.csv");
    let unsigned = "Declaration,declaration.html,,X1,,,\n";
    assert!(table.contains(unsigned), "{table}");
    let sign = |table: &str| table.replace(unsigned, &format!("Declaration,declaration.html,,X1,2026-03-05,Ada Byron,{}\n", sum("declaration.html")));
    std::fs::write(dir.join("files.csv"), sign(&table)).unwrap();
    let (code, said) = run(None, "files.csv", "fcc", &[]);
    assert_eq!(code, 0, "{said}");
    // What is signed is not written over.
    let (code, said) = run(None, "facts.csv", "fcc", &["--draft", "files.csv"]);
    assert!(code == 2 && said.contains("may be signed") && read("declaration.html") == declaration, "{code} {said}");
    // A label that was changed after that is seen.
    std::fs::write(dir.join("label.html"), read("label.html").replace("may not cause", "may cause")).unwrap();
    assert_eq!(run(None, "files.csv", "fcc", &[]).0, 3);

    // The EU: the standards of the report, and the mark on the label. The rest of the file is the maker's.
    let eu = format!("{facts}Standard,EN 55032:2015\nStandard,EN 55035:2017\nStandard,EN IEC 63000:2018\n");
    assert_eq!(run(Some(facts), "facts.csv", "eu", &["--draft", "eu.csv", "--force"]).0, 2);
    let (code, said) = run(Some(&eu), "facts.csv", "eu", &["--draft", "eu.csv", "--force"]);
    assert!(code == 0 && said.contains("Still to come from you"), "{code} {said}");
    assert!(read("declaration.html").contains("<li>EN 55035:2017</li>") && read("label.html").contains("<title>CE</title>"));
    let table = sign(&read("eu.csv"));
    std::fs::write(dir.join("eu.csv"), &table).unwrap();
    let (code, said) = run(None, "eu.csv", "eu", &[]);
    assert!(code == 3 && said.contains("[FAIL]        technical documentation is in the file") && !said.contains("[FAIL]        declaration") && !said.contains("[FAIL]        label"), "{code} {said}");
    for (name, text) in [("tech.txt", "Technical documentation of X1, with its risk assessment\n"), ("rohs.txt", "X1, assessed by EN IEC 63000\n"), ("man.txt", "Manual of X1\n")] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let whole = format!("{table}Technical documentation,tech.txt,,X1,,,{}\nSubstances,rohs.txt,,X1,2026-03-02,Lab Two,{}\nUser information,man.txt,,X1,,,{}\n", sum("tech.txt"), sum("rohs.txt"), sum("man.txt"));
    std::fs::write(dir.join("eu.csv"), whole).unwrap();
    let (code, said) = run(None, "eu.csv", "eu", &[]);
    assert_eq!(code, 0, "{said}");
    std::fs::remove_dir_all(&dir).ok();
}
