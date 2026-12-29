//! Through the real program, on a made-up BOM. C1 stands across the mains and needs an X2 approval. The parts have to be there in 12
//! weeks: the relay takes 20, the capacitor 8.

use std::process::Command;

const BOM: &str = "Reference,Value,MPN,Quantity\nC1,100n,CAP-X,1\nK1,relay,REL-1,1\n";
const PARTS: &str = "MPN,Approval,Certificate,Valid until,Lead weeks\nCAP-X,X2,E12345,2999-01-31,8\nREL-1,,,,20\n";
const NEEDS: &str = "Reference,Approval\nC1,X2\n";

#[test]
fn row_71_approved_parts_and_the_ones_to_order_first() {
    let dir = std::env::temp_dir().join(format!("voltage-approved-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |bom: &str, parts: &str, needs: &str, weeks: &str| {
        for (name, text) in [("bom.csv", bom), ("parts.csv", parts), ("needs.csv", needs)] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["approved", "bom.csv", "parts.csv", "needs.csv", "--weeks", weeks]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let (code, said) = say(BOM, PARTS, NEEDS, "20");
    assert!(code == 0 && said.contains("C1 has a valid X2 approval: E12345, until 2999-01-31") && said.contains("Order 1: REL-1 (K1), 20 weeks.\nOrder 2: CAP-X (C1), 8 weeks."), "{code} {said}");
    let (code, said) = say(BOM, PARTS, NEEDS, "12");
    assert!(code == 3 && said.contains("[FAIL]        K1 comes within 12 weeks: 20 weeks") && said.contains("1 of 5 checks failed"), "{code} {said}");
    // The certificate ran out, there is none, or the part is not in the list.
    assert_eq!(say(BOM, &PARTS.replace("2999-01-31", "2020-01-31"), NEEDS, "20").0, 3);
    let (code, said) = say(BOM, &PARTS.replace("X2,E12345,2999-01-31", ",,"), NEEDS, "20");
    assert!(code == 3 && said.contains("CAP-X has none in parts.csv"), "{code} {said}");
    let (code, said) = say(&BOM.replace("REL-1", "REL-2"), PARTS, NEEDS, "20");
    assert!(code == 3 && said.contains("REL-2 is not in parts.csv"), "{code} {said}");
    // No certificate number, no lead time, and a place that the BOM does not have: not known.
    assert_eq!(say(BOM, &PARTS.replace("E12345", ""), NEEDS, "20").0, 5);
    assert_eq!(say(BOM, &PARTS.replace(",,,,20", ",,,,"), NEEDS, "20").0, 5);
    assert!(say(BOM, PARTS, "Reference,Approval\nC9,X2\n", "20").1.contains("The BOM has no C9."));
    assert_eq!(say(BOM, &PARTS.replace("2999-01-31", "2999-02-30"), NEEDS, "20").0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// C1 has a capacitor without an approval, and K1 has no part yet. By hand, of the four other capacitors CAP-Y alone has X2, 275 V or more,
/// the same package and 8 weeks or less; REL-F and REL-S both switch 10 A, in 3 and in 6 weeks.
#[test]
fn row_71_an_approved_part_is_chosen_from_the_list() {
    let dir = std::env::temp_dir().join(format!("voltage-approved-choose-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let bom = "Reference,Value,MPN,Quantity\nC1,100n,CAP-0,1\nK1,relay,,1\n";
    let list = "MPN,Approval,Certificate,Valid until,Lead weeks\nCAP-0,,,,4\nCAP-Y,X2,E1,2999-01-31,8\nCAP-OLD,X2,E2,2020-01-31,2\nCAP-LOW,X2,E3,none,2\nCAP-LATE,X2,E4,none,30\nCAP-BIG,X2,E5,none,2\nREL-S,,,,6\nREL-F,,,,3\nREL-5,,,,1\n";
    let cap = |mpn: &str, package: &str, volts: &str| format!("{mpn},{package},Voltage V,max,{volts},p. 2\n{mpn},{package},Capacitance nF,same,100,p. 1\n");
    let relay = |mpn: &str, amps: &str| format!("{mpn},THT-5,Contact A,max,{amps},p. 3\n");
    let ratings = format!("MPN,Package,Quantity,Kind,Rating,Source\n{}{}{}{}{}{}{}{}{}{}", cap("CAP-0", "P15", "275"), cap("CAP-Y", "P15", "310"), cap("CAP-OLD", "P15", "310"), cap("CAP-LOW", "P15", "250"), cap("CAP-LATE", "P15", "310"), cap("CAP-BIG", "P22", "310"), relay("K1", "10"), relay("REL-S", "10"), relay("REL-F", "16"), relay("REL-5", "5"));
    let say = |bom: &str, ratings: &str| {
        for (name, text) in [("bom.csv", bom), ("parts.csv", list), ("needs.csv", NEEDS), ("ratings.csv", ratings)] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["approved", "bom.csv", "parts.csv", "needs.csv", "--weeks", "12", "--ratings", "ratings.csv", "--to", "p.html", "--force"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    // The BOM still fails: a choice is an offer, and the engineer puts it in.
    let (code, said) = say(bom, &ratings);
    assert!(code == 3 && said.contains("For C1, CAP-0 (it has no X2 approval): take CAP-Y (8 weeks).\n") && said.contains("For K1 (the line has no part number): take REL-F (3 weeks), or REL-S (6 weeks).\n"), "{code} {said}");
    let page = std::fs::read_to_string(dir.join("p.html")).unwrap();
    for why in ["its X2 approval ended on 2020-01-31", "its voltage v is 250 and not 275", "it takes 30 weeks", "its package is P22", "its contact a is 5 and not 10"] {
        assert!(page.contains(why), "{why}");
    }
    // With the parts that were chosen everything holds, and nothing is offered any more.
    let (code, said) = say(&bom.replace("CAP-0", "CAP-Y").replace("relay,,", "relay,REL-F,"), &ratings);
    assert!(code == 0 && !said.contains("For C1") && !said.contains("For K1"), "{code} {said}");
    // Without the ratings of the place, or of the only part that would do, none is offered.
    assert!(say(bom, &ratings.replace("K1,THT-5,Contact A,max,10,p. 3\n", "")).1.contains("For K1 (the line has no part number): not known"));
    assert!(say(bom, &ratings.replace("CAP-Y,P15,Voltage V,max,310,p. 2\n", "")).1.contains("For C1, CAP-0 (it has no X2 approval): no part of the list will do."));
    std::fs::remove_dir_all(&dir).ok();
}
