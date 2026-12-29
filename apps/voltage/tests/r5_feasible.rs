//! Through the real program. By hand: concept A costs 8 to 10 for a unit and 20000 to 30000 once: over 1000 units 28 to 40.
//! Sold for 25 it has 15 left at its high cost, and 30000 / 15 = 2000 units pay it back.

use std::process::Command;

const NEEDS: &str = "ID,Requirement,Least,Most,Unit\nR1,Battery life,24,,h\nR2,Mass,,50,g\n";
const CONCEPTS: &str = "Concept,ID,Value,Off by,Basis\nA,R1,30,4,calculated\nA,R2,42,3,data sheet\nB,R1,12,3,simulated\nB,R2,30,3,data sheet\n";
const COSTS: &str = "Concept,Item,Kind,Low,High\nA,Parts,unit,6,7\nA,Assembly,unit,2,3\nA,Tools,once,20000,30000\nB,Parts,unit,5,6\nB,Tools,once,10000,12000\n";

#[test]
fn row_150_requirements_feasibility_and_cost_of_a_project() {
    let dir = std::env::temp_dir().join(format!("voltage-feasible-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |concepts: &str, costs: &str, most: [&str; 2]| {
        std::fs::write(dir.join("n.csv"), NEEDS).unwrap();
        std::fs::write(dir.join("c.csv"), concepts).unwrap();
        std::fs::write(dir.join("k.csv"), costs).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["feasible", "n.csv", "c.csv", "k.csv", "--units", "1000", "--unit-cost", most[0], "--budget", most[1], "--price", "25"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let usual = ["12", "35000"];
    // A meets everything. B does not, is told, and does not fail the project.
    let (code, said) = say(CONCEPTS, COSTS, usual);
    assert!(code == 0 && said.contains("the best one, A") && said.contains("All 4 checks passed"), "{code} {said}");
    for is in ["A: 28.00 to 40.00 for each of 1000 units", "Paid back after 2000 units", "A: can,", "B: cannot, 1 of 4 points are not met", "B, not the best: R1 Battery life: 12 h, simulated. FAIL"] {
        assert!(said.contains(is), "{is}: {said}");
    }
    // Without A nothing can.
    let only_b = |s: &str| s.lines().filter(|l| !l.starts_with("A,")).map(|l| format!("{l}\n")).collect::<String>();
    let (code, said) = say(&only_b(CONCEPTS), &only_b(COSTS), usual);
    assert!(code == 3 && said.contains("the best one, B"), "{code} {said}");
    // A guess, a value that may be off by more than its room, a number that claims to be exact, and a requirement left out.
    for (from, to, why) in [("30,4,calculated", "30,4,guess", "It is a guess"), ("30,4,", "30,8,", "Too close to the limit"), ("30,4,", "30,0,", "Off by is 0"), ("A,R2,42,3,data sheet\n", "", "says nothing about it")] {
        assert!(CONCEPTS.contains(from), "{from}");
        let (code, said) = say(&CONCEPTS.replace(from, to), COSTS, usual);
        assert!(code == 5 && said.contains(why), "{to}: {code} {said}");
    }
    // The cost of a unit: over at its high end is open, over at its low end is no. What is paid once has its own limit.
    assert_eq!(say(CONCEPTS, COSTS, ["9", "35000"]).0, 5);
    let (code, said) = say(CONCEPTS, COSTS, ["4", "35000"]);
    assert!(code == 3 && said.contains("a unit costs at most 4"), "{code} {said}");
    assert_eq!(say(CONCEPTS, COSTS, ["12", "15000"]).0, 3);
    assert_eq!(say(&CONCEPTS.replace("A,R1", "A,R7"), COSTS, usual).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
