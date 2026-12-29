//! Through the real program: a specification, a test procedure and a test report from tables, and what is found in bad ones.

use std::process::Command;

const FRONT: &str = "Item,Text\nTitle,Sensor board\nNumber,SPEC-12\nRevision,B\nPurpose,Says what the board has to do.\nScope,The board and its cable.\nAuthor,Ada Byron\nEquipment,\"Meter SN4, supply SN2\"\nSafety,The input is under 60 V.\n";
const REQS: &str = "ID,Section,Requirement,Limit,Condition,Verify by\nPWR-1,Power,The 3.3 V rail shall stay inside its limits.,3.2..3.4 V,0 to 1 A,test\nPWR-2,Power,The board shall take no more than its limit.,<= 120 mA,12 V,test\nUI-1,Display,The LED shall be green when the board is ready.,observe: green,after power on,inspection\n";
const STEPS: &str = "Step,Do,Expect,Record\n1,Connect the supply SN2 to J1.,observe: no sound and no smell,no\n2,Measure TP3 to ground.,3.2..3.4 V,yes\n";

#[test]
fn row_148_a_specification_and_a_procedure_are_written_and_checked() {
    let dir = std::env::temp_dir().join(format!("voltage-document-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |kind: &str, rows: &str, front: &str, to: &str| {
        std::fs::write(dir.join("r.csv"), rows).unwrap();
        std::fs::write(dir.join("f.csv"), front).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["document", kind, "r.csv", "f.csv", "--force", "--to", to]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say("specification", REQS, FRONT, "spec.html");
    assert!(code == 0 && said.contains("Specification SPEC-12, revision B, with 3 requirements."), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("spec.html")).unwrap();
    for on in ["Sensor board: specification", "Says what the board has to do.", "The board and its cable.", "PWR-2", "0 to 1 A", "Display", "Ada Byron", "Approved by"] {
        assert!(page.contains(on), "{on}: {page}");
    }
    let (code, said) = say("procedure", STEPS, FRONT, "proc.html");
    assert!(code == 0 && said.contains("Test procedure SPEC-12, revision B, with 2 steps."), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("proc.html")).unwrap();
    for on in ["Connect the supply SN2 to J1.", "value:", "Meter SN4, supply SN2", "The input is under 60 V."] {
        assert!(page.contains(on), "{on}: {page}");
    }
    // What leaves a specification open.
    for (from, to, why) in [
        ("stay inside its limits", "be adequate", "adequate"),
        ("3.2..3.4 V", "TBD", "is no limit"),
        ("shall stay", "stays", "it is a remark"),
        ("shall stay inside its limits.", "shall start and shall stay inside its limits.", "Part them"),
        ("0 to 1 A,test", "0 to 1 A,", "Verify by is empty"),
        ("0 to 1 A,test", "TBD,test", "The condition is empty or still open"),
        ("0 to 1 A,test", ",test", "The condition is empty or still open"),
        ("observe: green,after power on,inspection", "observe: green,after power on,test", "the limit has none"),
        ("observe: green", "observe: ??", "Its limit is still open"),
    ] {
        assert!(REQS.contains(from), "{from}");
        let (code, said) = say("specification", &REQS.replace(from, to), FRONT, "x.html");
        assert!(code == 5 && said.contains(why), "{to}: {code} {said}");
    }
    assert_eq!(say("specification", &REQS.replace("inside its limits", "below 3.4 V"), FRONT, "x.html").0, 0);
    assert_eq!(say("specification", &REQS.replace("UI-1", "PWR-1"), FRONT, "x.html").0, 2);
    let (code, said) = say("specification", REQS, &FRONT.replace("Says what the board has to do.", "TBD"), "x.html");
    assert!(code == 5 && said.contains("has its purpose"), "{code} {said}");
    let (code, said) = say("specification", REQS, &FRONT.replace("SPEC-12", "SPEC-??"), "x.html");
    assert!(code == 5 && said.contains("[not checked] Front has its number"), "{code} {said}");
    let (code, said) = say("specification", REQS, &(FRONT.to_string() + "Storage,to be defined\n"), "x.html");
    assert!(code == 5 && said.contains("has its Storage"), "{code} {said}");
    // A procedure: a step out of its order, one without a result, a value without a limit, and no word on safety.
    assert_eq!(say("procedure", &STEPS.replace("\n2,", "\n3,"), FRONT, "x.html").0, 3);
    assert_eq!(say("procedure", &STEPS.replace("observe: no sound and no smell", ""), FRONT, "x.html").0, 5);
    let (code, said) = say("procedure", &STEPS.replace("3.2..3.4 V", "it is right"), FRONT, "x.html");
    assert!(code == 5 && said.contains("has a limit for what is written down"), "{code} {said}");
    let (code, said) = say("procedure", STEPS, FRONT.split_once("Safety").unwrap().0, "x.html");
    assert!(code == 5 && said.contains("has its safety"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}

/// By hand: 3.31 V with 20 mV is between 3.29 and 3.33 V, inside 3.2 to 3.4 V. 98 mA with 2 mA is 100 mA at most, under 120 mA.
const RESULTS: &str = "ID,Test,Condition,Limit,Result,Accuracy,By,Date\nR-1,Rail at TP3,1 A,3.2..3.4 V,3.31 V,20 mV,Ada Byron,2026-12-20\nR-2,Current of the input,12 V,<= 120 mA,98 mA,2 mA,Ada Byron,2026-12-20\nR-3,LED after power on,12 V,observe: green,seen,,Ada Byron,2026-12-21\n";

#[test]
fn row_148_a_test_report_is_written_and_its_results_are_judged() {
    let dir = std::env::temp_dir().join(format!("voltage-report-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let front = FRONT.replace("SPEC-12", "REP-7") + "Unit,\"Sensor board 0007, revision B\"\n";
    let say = |rows: &str, front: &str| {
        std::fs::write(dir.join("r.csv"), rows).unwrap();
        std::fs::write(dir.join("f.csv"), front).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["document", "report", "r.csv", "f.csv", "--force", "--to", "report.html"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(RESULTS, &front);
    assert!(code == 0 && said.contains("Test report REP-7, revision B, with 3 results: 3 passed, 0 failed, 0 not checked."), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("report.html")).unwrap();
    for on in ["Sensor board: test report", "Sensor board 0007, revision B", "Meter SN4, supply SN2", "Rail at TP3", "3.31 V", "20 mV", "2026-12-21", "Of 3 results 3 passed", "Written by", "Approved by"] {
        assert!(page.contains(on), "{on}: {page}");
    }
    assert!(!page.contains("FAIL"), "{page}");
    // One thing changed in the results: the code, and what is said of it.
    for (from, to, code, why) in [
        // The same value with another prefix, and one that is 20 mV from the limit: on it is allowed.
        ("3.31 V", "3310 mV", 0, "[PASS]        R-1 meets its limit"),
        ("3.31 V", "3.38 V", 0, "[PASS]        R-1 meets its limit"),
        // 3.45 - 0.02 is over 3.4. 3.39 + 0.02 is over it too, and 3.39 - 0.02 is not; the same for 3.41.
        ("3.31 V", "3.45 V", 3, "[FAIL]        R-1 meets its limit: 3.45 V, limit 3.2..3.4 V"),
        ("3.31 V", "3.15 V", 3, "[FAIL]        R-1 meets its limit"),
        ("3.31 V", "3.39 V", 5, "Too close to call"),
        ("3.31 V", "3.41 V", 5, "Too close to call"),
        ("98 mA", "123 mA", 3, "[FAIL]        R-2 meets its limit"),
        ("98 mA", "119 mA", 5, "Too close to call"),
        ("3.31 V,20 mV", "3.31 V,", 5, "The accuracy of the equipment is not given"),
        ("3.31 V,20 mV", "3.45 V,", 3, "[FAIL]        R-1 meets its limit"),
        ("20 mV", "0 mV", 5, "has to be above 0"),
        // An accuracy as a data sheet writes it. Before, the first of these was not compared at all.
        ("3.31 V,20 mV", "3.45 V,±20 mV", 3, "[FAIL]        R-1 meets its limit"),
        ("3.31 V,20 mV", "3.45 V,+/-20 mV", 3, "[FAIL]        R-1 meets its limit"),
        ("20 mV", "± 20 mV", 0, "[PASS]        R-1 meets its limit"),
        ("3.31 V", "\"3,31 V\"", 5, "with a decimal point"),
        ("observe: green", "observe: TBD", 5, "Its limit is still open"),
        ("20 mV", "1 %", 5, "The accuracy is in \"%\""),
        ("3.31 V", "3.31 A", 5, "The result is in \"A\" and the limit in \"V\""),
        ("3.31 V", "3.31", 5, "The result has no unit"),
        ("3.31 V", "fine", 5, "not a value with its unit"),
        ("3.31 V", "", 5, "It has no result"),
        ("3.2..3.4 V", "", 5, "It has no limit"),
        ("green,seen", "green,not seen: it is red", 3, "[FAIL]        R-3 meets its limit"),
        ("green,seen", "green,ok", 5, "Write seen, or not seen and why"),
        ("20 mV,Ada Byron", "20 mV,", 5, "R-1 says who tested it"),
        ("2026-12-21", "", 5, "R-3 has its date"),
        ("2026-12-21", "2026-02-30", 2, "is not a day"),
        ("R-2", "R-1", 2, "is listed twice"),
    ] {
        assert!(RESULTS.contains(from), "{from}");
        let (is, said) = say(&RESULTS.replace(from, to), &front);
        assert!(is == code && said.contains(why), "{from} to {to}: {is} {said}");
    }
    // The page has the failed result too, and what was tested has to be named.
    assert_eq!(say(&RESULTS.replace("3.31 V", "3.45 V"), &front).0, 3);
    let page = std::fs::read_to_string(dir.join("report.html")).unwrap();
    assert!(page.contains("FAIL") && page.contains("Of 3 results 2 passed, 1 failed and 0 are not checked."), "{page}");
    let (code, said) = say(RESULTS, FRONT);
    assert!(code == 5 && said.contains("has its unit"), "{code} {said}");
    // A unit whose serial number nobody filled in.
    let (code, said) = say(RESULTS, &front.replace("Sensor board 0007, revision B", "PSU board, serial ??, rev ??"));
    assert!(code == 5 && said.contains("[not checked] Front has its unit"), "{code} {said}");
    // Decimal commas, as a European Excel writes them. By hand: 52.5 - 50.5 = 2.0 mV of room, under the 2.5 mV of the accuracy. With
    // what is behind the commas cut off it was 52 - 50 = 2 mV of room for 2 mV, and a PASS.
    let row = "ID;Test;Condition;Limit;Result;Accuracy;By;Date\nR-1;Ripple at C7;1 A;<= 52,5 mV;50,5 mV;2,5 mV;Ada Byron;2026-12-20\n";
    let (code, said) = say(row, &front);
    assert!(code == 5 && said.contains("with a decimal point"), "{code} {said}");
    let (code, said) = say(&row.replace(',', "."), &front);
    assert!(code == 5 && said.contains("Too close to call"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
