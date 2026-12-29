//! Through the real program. By hand: with no failure the lower bound of a yield is 0.05^(1/n): 95.05 % for 59 units and
//! 94.97 % for 58, so 59 good units show 95 % and 58 do not.

use std::process::Command;

const BOM: &str = "Reference,Value,MPN,Quantity\n\"R1,R2\",10k,RES-1,2\nC1,100n,CAP-1,1\nU1,MCU,STM-1,1\n";
const PLAN: &str = "Step,Kind,Parts,Equipment,Limit,Seconds,Stations\nLook,inspection,*,AOI 1,\"observe: every part there, none turned\",20,1\nICT,in-circuit,R1-R2 C1,Fixture 3,9.9..10.1 kohm,25,1\nFunction,functional,U1,Bench 2,<= 120 mA,50,2\n";

/// This many units through all three steps, and these serial numbers fail at first in the last one and pass a retest.
fn results(n: usize, bad: &[usize]) -> String {
    (0..n).fold("Serial,Step,Result\n".to_string(), |s, k| {
        let first = if bad.contains(&k) { format!("S{k},Function,fail\n") } else { String::new() };
        s + &format!("S{k},Look,pass\nS{k},ICT,pass\n{first}S{k},Function,pass\n")
    })
}

#[test]
fn row_142_a_production_test_plan_with_coverage_pace_and_yield() {
    let dir = std::env::temp_dir().join(format!("voltage-production-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bom.csv"), BOM).unwrap();
    let say = |plan: &str, results: Option<String>, more: &[&str]| {
        std::fs::write(dir.join("plan.csv"), plan).unwrap();
        let mut c = Command::new(env!("CARGO_BIN_EXE_voltage"));
        c.args(["production", "plan.csv", "bom.csv", "--takt", "30"]).args(more).current_dir(&dir);
        if let Some(r) = results {
            std::fs::write(dir.join("res.csv"), r).unwrap();
            c.args(["--results", "res.csv", "--yield", "95"]);
        }
        let o = c.output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(PLAN, None, &["--to", "plan.html"]);
    assert!(code == 0 && said.contains("3 steps for 4 parts") && said.contains("The slowest step is ICT: 25.0 s for each unit, 144 units an hour."), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("plan.html")).unwrap();
    assert!(page.contains("Fixture 3") && page.contains("Approved by"), "{page}");
    // A part that is only looked at, one in no step, one that the BOM does not have.
    let (code, said) = say(&PLAN.replace("R1-R2 C1", "R1-R2"), None, &[]);
    assert!(code == 5 && said.contains("measured and not only looked at: C1"), "{code} {said}");
    let (code, said) = say(&PLAN.replace("inspection,*", "inspection,U1").replace("R1-R2 C1", "R1-R2"), None, &[]);
    assert!(code == 3 && said.contains("in no step: C1"), "{code} {said}");
    let (code, said) = say(&PLAN.replace("R1-R2 C1", "R1-R3 C1"), None, &[]);
    assert!(code == 3 && said.contains("not in bom.csv: R3"), "{code} {said}");
    // One station less, and the step does not keep the pace. No limit, and an in-circuit test without a number.
    let (code, said) = say(&PLAN.replace("mA,50,2", "mA,50,1"), None, &[]);
    assert!(code == 3 && said.contains("50.0 s"), "{code} {said}");
    assert_eq!(say(&PLAN.replace("<= 120 mA", ""), None, &[]).0, 5);
    assert_eq!(say(&PLAN.replace("9.9..10.1 kohm", "observe: it is there"), None, &[]).0, 5);
    // The yield: 59 good units show 95 %, 58 are too few to say.
    let (code, said) = say(PLAN, Some(results(59, &[])), &[]);
    assert!(code == 0 && said.contains("59 of 59 units, at least 95.0 %"), "{code} {said}");
    let (code, said) = say(PLAN, Some(results(58, &[])), &[]);
    assert!(code == 5 && said.contains("58 units show only that it is between 95.0 and 100.0 %"), "{code} {said}");
    // A retest that passes does not mend the first result: 15 of 20 is under 95 %.
    let (code, said) = say(PLAN, Some(results(20, &[1, 3, 5, 7, 9])), &[]);
    assert!(code == 3 && said.contains("75.0 %, 15 of 20 units"), "{code} {said}");
    // A unit that stopped on its way is not counted as good.
    let (code, said) = say(PLAN, Some(results(100, &[]) + "S200,Look,pass\n"), &[]);
    assert!(code == 5 && said.contains("1 of 101 did not") && said.contains("100 of 100 units"), "{code} {said}");
    std::fs::remove_dir_all(&dir).ok();
}
