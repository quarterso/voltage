//! Through the real program. By hand: 3.2 to 3.4 V has 100 mV of room to each side of its middle. A meter of ±10 mV is 10
//! times better than that, one of ±40 mV 2.5 times. With ±10 mV the rail passes when the meter reads 3.21 to 3.39 V. A ripple
//! of at most 50 mV on a scope of ±5 mV passes at 45 mV or less.

use std::process::Command;

use voltage::testplan::{limit, Limit};

const LIST: &str = "ID,Requirement\nPWR-001,The 3.3 V rail is 3.2 V to 3.4 V\nPWR-002,Ripple is at most 50 mV\nUI-001,The LED is green when ready\n";
const HEAD: &str = "Test,Requirement,Method,Equipment,Condition,Limit,Accuracy,Fail means\n";
const PLAN: &str = "Rail,PWR-001,Meter at TP2,DMM SN4,\"1 A load, 25 C\",3200..3400 mV,10 mV,no-go\nRipple,PWR-002,Scope at C7 with 20 MHz,Scope SN2,1 A load,<= 50 mV,5 mV,no-go\nReady LED,UI-001,Power on and look,Eye,Bench supply 5 V,observe: green within 2 s,,conditions\n";

#[test]
fn row_125_a_limit_is_read_with_its_unit() {
    assert_eq!(limit("3.2..3.4 V"), Ok(Limit::Number(Some(3.2), Some(3.4), "V".into())));
    assert_eq!(limit(">= 85 %"), Ok(Limit::Number(Some(85.), None, "%".into())));
    let Ok(Limit::Number(None, Some(v), unit)) = limit("≤ 50 mV") else { panic!() };
    assert!((v - 0.05).abs() < 1e-12 && unit == "V");
    // A unit that begins with a digit, which is not a second group of one.
    assert_eq!(limit("<= 3000 1/min"), Ok(Limit::Number(None, Some(3000.), "1/min".into())));
    for bad in ["", "50 mV", "3.4..3.2 V", "3.2 V..3.4 A", "<= x", "observe:", "< 5 V", "<= 52,5 mV", "3,2..3,4 V", "<= 1 000 mV", "<= 1'000 mV"] {
        assert!(limit(bad).is_err(), "{bad}");
    }
}

#[test]
fn row_125_a_test_plan_with_method_equipment_limit_and_go_or_no_go() {
    let dir = std::env::temp_dir().join(format!("voltage-testplan-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("req.csv"), LIST).unwrap();
    let say = |plan: &str, more: &[&str]| {
        std::fs::write(dir.join("plan.csv"), format!("{HEAD}{plan}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["testplan", "req.csv", "plan.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(PLAN, &["--to", "plan.html"]);
    assert_eq!(code, 0, "{said}");
    for held in ["Rail: accept when reads 3.21 V to 3.39 V.", "Ripple: accept when reads 45.0 mV or less.", "Ready LED: accept when green within 2 s.", "10.0 to 1", "No-go: one of these failed: Rail, Ripple."] {
        assert!(said.contains(held), "{held}: {said}");
    }
    let page = std::fs::read_to_string(dir.join("plan.html")).unwrap();
    assert!(page.contains("Scope at C7 with 20 MHz") && page.contains("Pass or fail") && page.contains("Approved by"), "{page}");
    // A meter of 40 mV is too coarse, unless the plan is held to 2 to 1.
    let coarse = PLAN.replace(",10 mV,", ",40 mV,");
    let (code, said) = say(&coarse, &[]);
    assert!(code == 3 && said.contains("2.5 to 1") && said.contains("1 of 15 checks failed"), "{code} {said}");
    assert_eq!(say(&coarse, &["--ratio", "2"]).0, 0);
    // One limit: 50 mV on a scope of 100 mV is 0.5 to 1, and one of 0 mV does not exist.
    let (code, said) = say(&PLAN.replace(",5 mV,", ",100 mV,"), &[]);
    assert!(code == 3 && said.contains("0.5 to 1"), "{code} {said}");
    assert_eq!(say(&PLAN.replace(",5 mV,", ",0 mV,"), &[]).0, 5);
    // A requirement without a test, and a test for a requirement that the list does not have.
    let (code, said) = say(PLAN.split_once("Ready LED").unwrap().0, &[]);
    assert!(code == 3 && said.contains("[FAIL]        UI-001 has a test"), "{code} {said}");
    let (code, said) = say(&PLAN.replace("UI-001", "UI-009"), &[]);
    assert!(code == 3 && said.contains("not in req.csv: UI-009"), "{code} {said}");
    // Without equipment, accuracy or a meaning of a fail, the plan is not whole.
    for (from, to, why) in [("DMM SN4", "", "Empty: equipment."), (",5 mV,", ",,", "The accuracy of the equipment is not given."), ("conditions", "", "It does not say what a fail means.")] {
        let (code, said) = say(&PLAN.replace(from, to), &[]);
        assert!(code == 5 && said.contains(why), "{why}: {code} {said}");
    }
    // An accuracy as a data sheet writes it, and one with a decimal comma, of which only the 5 was read.
    assert_eq!(say(&PLAN.replace(",5 mV,", ",±5 mV,"), &[]).0, 0);
    let (code, said) = say(&PLAN.replace(",5 mV,", ",\"5,5 mV\","), &[]);
    assert!(code == 2 && said.contains("with a decimal point"), "{code} {said}");
    // The accuracy of a volt limit in ampere is refused.
    assert_eq!(say(&PLAN.replace(",5 mV,", ",5 mA,"), &[]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
