//! Through the real program, on a made-up BOM. The limits are those of RoHS: 1000 ppm by weight in every homogeneous
//! material, 100 ppm for cadmium. 1000 is on the limit and inside, 1200 is over.

use std::process::Command;

const BOM: &str = "Reference,Value,MPN,Quantity\n\"R1,R2\",10k,RES-1,2\nC1,100n,CAP-1,1\n";
const HEAD: &str = "MPN,Material,Substance,ppm,Exemption,Source\n";
const TEN: [&str; 10] = ["Pb", "Hg", "Cd", "Cr6", "PBB", "PBDE", "DEHP", "BBP", "DBP", "DIBP"];

/// One material of a part with the same amount of all ten.
fn material(mpn: &str, name: &str, ppm: &str) -> String {
    TEN.iter().map(|s| format!("{mpn},{name},{s},{ppm},,decl-{mpn}.pdf\n")).collect()
}

#[test]
fn row_72_a_substance_declaration_from_the_bom() {
    let dir = std::env::temp_dir().join(format!("voltage-substances-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |bom: &str, declared: &str, more: &[&str]| {
        std::fs::write(dir.join("bom.csv"), bom).unwrap();
        std::fs::write(dir.join("d.csv"), format!("{HEAD}{declared}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["substances", "bom.csv", "d.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let good = material("RES-1", "plating", "<50") + &material("RES-1", "body", "0") + &material("CAP-1", "ceramic", "10");
    let (code, said) = say(BOM, &good, &["--to", "rohs.html"]);
    assert!(code == 0 && said.contains("2 BOM lines: 2 inside, 0 over, 0 not known.") && said.contains("By the declarations of the makers"), "{code} {said}");
    assert!(std::fs::read_to_string(dir.join("rohs.html")).unwrap().contains("no homogeneous material"));
    // On the limit is inside, over it is not, and cadmium has a limit of its own.
    let lead = |ppm: &str, exemption: &str| good.replace("CAP-1,ceramic,Pb,10,,", &format!("CAP-1,ceramic,Pb,{ppm},{exemption},"));
    assert_eq!(say(BOM, &lead("1000", ""), &[]).0, 0);
    let (code, said) = say(BOM, &lead("1200", ""), &[]);
    assert!(code == 3 && said.contains("ceramic: Pb 1200 ppm, limit 1000 ppm") && said.contains("This is no declaration yet"), "{code} {said}");
    let (code, said) = say(BOM, &good.replace("CAP-1,ceramic,Cd,10,", "CAP-1,ceramic,Cd,150,"), &[]);
    assert!(code == 3 && said.contains("Cd 150 ppm, limit 100 ppm"), "{code} {said}");
    // An exemption is no pass, "<2000" says nothing about 1000, and neither does silence.
    let (code, said) = say(BOM, &lead("20000", "7(c)-I"), &[]);
    assert!(code == 5 && said.contains("under exemption 7(c)-I: whether it holds is for a person") && said.contains("Exemptions named: 7(c)-I."), "{code} {said}");
    assert_eq!(say(BOM, &lead("<2000", ""), &[]).0, 5);
    let (code, said) = say(BOM, &good.replace("RES-1,body,DIBP,0,,decl-RES-1.pdf\n", ""), &[]);
    assert!(code == 5 && said.contains("body: DIBP is not declared"), "{code} {said}");
    let (code, said) = say(BOM, &material("RES-1", "body", "0"), &[]);
    assert!(code == 5 && said.contains("[not checked] C1 CAP-1, restricted substances. No declaration for this part."), "{code} {said}");
    assert_eq!(say(&BOM.replace("CAP-1", ""), &good, &[]).0, 5);
    assert_eq!(say(BOM, &good.replace("ceramic,Pb,10", "ceramic,Lead,10"), &[]).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}

/// Runs one BOM against one table of declarations.
fn ask(name: &str, declared: &str, more: &[&str]) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!("voltage-substances-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bom.csv"), BOM).unwrap();
    std::fs::write(dir.join("d.csv"), declared).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["substances", "bom.csv", "d.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
    std::fs::remove_dir_all(&dir).ok();
    (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// A requirement on lead alone: 0.08 % is 800 ppm and under 1000, 0.12 % is 1200 ppm and over.
#[test]
fn row_72_one_substance_can_be_asked_and_the_others_are_not_asked() {
    let table = |cap: &str| format!("MPN,Material,Substance,%,Exemption,Source\nRES-1,plating,Pb,<0.005,,a.pdf\nCAP-1,ceramic,Pb,{cap},,b.pdf\nCAP-1,ceramic,Cd,0.05,,b.pdf\n");
    for only in ["Pb", "lead"] {
        let (code, said) = ask("lead", &table("0.08"), &["--only", only]);
        assert!(code == 0 && said.contains("Not asked: Hg, Cd, Cr6") && said.contains("no declaration for RoHS") && !said.contains("[not checked]"), "{code} {said}");
        // Cadmium was not asked, and 500 ppm of it is said all the same.
        assert!(said.contains("Not asked, and over its limit by the declaration") && said.contains("Cd 500 ppm, limit 100 ppm"), "{said}");
    }
    let (code, said) = ask("over", &table("0.12"), &["--only", "Pb"]);
    assert!(code == 3 && said.contains("Pb 1200 ppm, limit 1000 ppm") && !said.contains("By the declarations of the makers"), "{code} {said}");
    // Without the option all ten are asked, as before.
    let (code, said) = ask("all", &table("0.08"), &[]);
    assert!(code == 3 && said.contains("Cd 500 ppm"), "{code} {said}");
    // A part whose material says nothing of lead is open, and so is a word that is no substance refused.
    let (code, said) = ask("silent", &table("0.08").replace("RES-1,plating,Pb", "RES-1,plating,Hg"), &["--only", "Pb"]);
    assert!(code == 5 && said.contains("plating: Pb is not declared"), "{code} {said}");
    assert_eq!(ask("word", &table("0.08"), &["--only", "leed"]).0, 2);
}

/// Lead is 207.2 / (207.2 + 15.999) = 92.83 % of PbO: 1100 ppm of the oxide hold 1021.15 ppm of lead, over the limit, and 1000
/// ppm hold 928.32, under it. Both say that they were worked out.
#[test]
fn row_72_an_oxide_is_worked_out_as_its_metal_and_that_is_said() {
    let table = |cap: &str, what: &str| format!("MPN,Material,Substance,Amount,Exemption,Source\nRES-1,plating,Pb,40 ppm,,a.pdf\nCAP-1,ceramic,{what},{cap},,b.pdf\n");
    let (code, said) = ask("under", &table("0.1 %", "PbO"), &["--only", "Pb"]);
    assert!(code == 0 && said.contains("0.1 % of PbO is worked out as 928.32 ppm of Pb, which is 92.83 % of its weight"), "{code} {said}");
    let (code, said) = ask("oxide", &table("1100 ppm", "PbO"), &["--only", "Pb"]);
    assert!(code == 3 && said.contains("Pb 1021.15 ppm, limit 1000 ppm") && said.contains("1100 ppm of PbO is worked out"), "{code} {said}");
    // A compound that is not in the list, an amount without its unit, and the oxide beside the metal.
    let (code, said) = ask("other", &table("1100 ppm", "PbTiO3"), &["--only", "Pb"]);
    assert!(code == 2 && said.contains("not for their compounds"), "{code} {said}");
    assert_eq!(ask("bare", &table("0.08", "Pb"), &["--only", "Pb"]).0, 2);
    let (code, said) = ask("twice", &(table("900 ppm", "PbO") + "CAP-1,ceramic,Pb,900 ppm,,b.pdf\n"), &["--only", "Pb"]);
    assert!(code == 2 && said.contains("Pb is there twice"), "{code} {said}");
}
