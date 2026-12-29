//! Rows 68 and 69, through the real program, on made-up offers. By hand, for 10 boards: 20 of RA at 0.05 from 10 pieces on are
//! 1.00, and 10 of UA at 2.00 are 20.00, together 21.00.

use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("voltage-stock-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("bom.csv"), "Reference,Value,Footprint,Qty,MPN\n\"R1,R2\",10k,0402,2,RA\nU1,LDO,SOT-23-5,1,UA\n").unwrap();
        Dir(d)
    }
    /// DAY in the offers is today.
    fn say(&self, offers: &str, parts: &str, more: &[&str]) -> (i32, String) {
        std::fs::write(self.0.join("offers.csv"), format!("MPN,Supplier,Stock,Min qty,Price,Lifecycle,Lead weeks,As of\n{}", offers.replace("DAY", &quarter_report::today()))).unwrap();
        std::fs::write(self.0.join("parts.csv"), format!("MPN,Package,Quantity,Kind,Rating,Source\n{parts}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["stock", "bom.csv", "offers.csv", "--boards", "10"]).args(more).current_dir(&self.0).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

const RA: &str = "RA,Shop,100,1,0.10,active,4,DAY\nRA,Shop,100,10,0.05,active,4,DAY\n";

#[test]
fn row_68_stock_price_and_lifecycle_of_a_bom() {
    let d = Dir::new("68");
    let (code, said) = d.say(&format!("{RA}UA,Shop,50,1,2,active,8,DAY\n"), "", &[]);
    assert!(code == 0 && said.contains("Parts for 10 boards: 21.00.") && said.contains("RA (R1 R2) 20 can be had from stock: Shop has 100, 0.0500 each"), "{code} {said}");
    // Too few in stock; in 8 weeks they come.
    let few = format!("{RA}UA,Shop,9,1,2,active,8,DAY\n");
    let (code, said) = d.say(&few, "", &[]);
    assert!(code == 3 && said.contains("Shop has 9 of 10") && said.contains("not all priced, at least 1.00"), "{code} {said}");
    assert_eq!(d.say(&few, "", &["--weeks", "8"]).0, 0);
    assert_eq!(d.say(&few, "", &["--weeks", "7"]).0, 3);
    // A reel of 3000 has to be there, and is paid as a whole: 3000 x 0.01 = 30 and 20 for UA.
    let (code, said) = d.say("RA,Shop,5000,3000,0.01,active,4,DAY\nUA,Shop,50,1,2,active,8,DAY\n", "", &[]);
    assert!(code == 0 && said.contains("3000 at once at least") && said.contains("Parts for 10 boards: 50.00."), "{code} {said}");
    assert_eq!(d.say("RA,Shop,100,3000,0.01,active,4,DAY\nUA,Shop,50,1,2,active,8,DAY\n", "", &[]).0, 3);
    // Not for new designs is no active part. Two suppliers that do not agree, an old offer and an empty stock are not known.
    let (code, said) = d.say(&format!("{RA}UA,Shop,50,1,2,nrnd,8,DAY\n"), "", &[]);
    assert!(code == 3 && said.contains("[FAIL]        UA (U1) is active: nrnd"), "{code} {said}");
    assert_eq!(d.say(&format!("{RA}UA,Shop,50,1,2,active,8,DAY\nUA,Store,50,1,2,obsolete,8,DAY\n"), "", &[]).0, 5);
    let (code, said) = d.say(&format!("{RA}UA,Shop,50,1,2,active,8,2020-01-01\n"), "", &[]);
    assert!(code == 5 && said.contains("the offer is of 2020-01-01"), "{code} {said}");
    assert_eq!(d.say(&format!("{RA}UA,Shop,,1,2,active,8,DAY\n"), "", &[]).0, 5);
    assert_eq!(d.say(RA, "", &[]).0, 5);
    // A price of 0 is one that the export does not have. Obsolete and not for new designs are both not active.
    let (code, said) = d.say(&format!("{RA}UA,Shop,50,1,0,active,8,DAY\n"), "", &[]);
    assert!(code == 5 && said.contains("Shop: no price"), "{code} {said}");
    assert_eq!(d.say(&format!("{RA}UA,Shop,50,1,2,nrnd,8,DAY\nUA,Store,50,1,2,obsolete,8,DAY\n"), "", &[]).0, 3);
    // A quantity that is no number, or below 0, is not bought from any stock.
    let good = std::fs::read_to_string(d.0.join("bom.csv")).unwrap();
    for quantity in ["nan", "-1"] {
        std::fs::write(d.0.join("bom.csv"), format!("MPN,Qty\nRA,2\nUA,{quantity}\n")).unwrap();
        let (code, said) = d.say(&format!("{RA}UA,Shop,50,1,2,active,8,DAY\n"), "", &[]);
        assert!(code == 2 && said.contains("the quantity is no number of 0 or more"), "{quantity}: {code} {said}");
    }
    std::fs::write(d.0.join("bom.csv"), "MPN,Qty\nRA,2\nUA,1\n").unwrap();
    assert_eq!(d.say(&format!("{RA}UA,Shop,50,1,2,active,8,DAY\n"), "", &[]).0, 0);
    std::fs::write(d.0.join("bom.csv"), good).unwrap();
    // The cheaper of two suppliers is taken.
    assert!(d.say(&format!("{RA}UA,Shop,50,1,2,active,8,DAY\nUA,Store,50,1,1.5,active,8,DAY\n"), "", &[]).1.contains("Parts for 10 boards: 16.00."));
    for bad in ["UA,Shop,50,1,2,alive,8,DAY\n", "UA,Shop,-1,1,2,active,8,DAY\n", "UA,Shop,50,1,2,active,8,DAY\nUA,Shop,51,10,1,active,8,DAY\n", "UA,Shop,50,1,2,active,8,24.12.2026\n"] {
        assert_eq!(d.say(bad, "", &[]).0, 2, "{bad}");
    }
}

#[test]
fn row_69_alternates_with_the_same_package_and_ratings_as_good() {
    let d = Dir::new("69");
    let part = |mpn: &str, package: &str, volts: &str, drop: &str| format!("{mpn},{package},Input V,max,{volts},p. 4\n{mpn},{package},Dropout mV,min,{drop},p. 5\n{mpn},{package},Output V,same,3.3,p. 1\n");
    let offers = |more: &str| format!("{RA}UA,Shop,0,1,2,active,,DAY\nGOOD,Shop,50,1,3,active,2,DAY\nLOW,Shop,50,1,1,active,2,DAY\nBIG,Shop,50,1,1,active,2,DAY\n{more}");
    let table = part("UA", "SOT-23-5", "16", "200") + &part("GOOD", "SOT-23-5", "20", "200") + &part("LOW", "SOT-23-5", "6", "100") + &part("BIG", "SOT-223", "40", "100") + &part("GONE", "SOT-23-5", "20", "150") + &part("LATE", "SOT-23-5", "20", "150");
    let (code, said) = d.say(&offers("GONE,Shop,50,1,1,obsolete,2,DAY\nLATE,Shop,1,1,1,active,30,DAY\n"), &table, &["--weeks", "4", "--parts", "parts.csv", "--to", "p.html"]);
    assert!(code == 5 && said.contains("Alternates for UA: GOOD."), "{code} {said}");
    // The lead time of the part that cannot be had is not in the table, and that of its alternate is.
    assert!(said.contains("Lead time of UA: Shop has 0, lead time not known.") && said.contains("Lead time of GOOD, for UA: Shop has 50, lead time 2 weeks."), "{said}");
    let page = std::fs::read_to_string(d.0.join("p.html")).unwrap();
    for why in ["its input v is 6 and not 16", "its package is SOT-223", "it is not known to be active: obsolete", "it cannot be had: Shop has 1 of 10", "Shop has 1, lead time 30 weeks", "Shop has 50, lead time 2 weeks"] {
        assert!(page.contains(why), "{why}");
    }
    // Too late is said with its weeks, by each supplier, and an old offer gives no lead time.
    let late = |day: &str| d.say(&format!("{RA}UA,Shop,0,1,2,active,26,DAY\nUA,Store,3,1,2,active,40,{day}\n"), "", &["--weeks", "4"]);
    let (code, said) = late("DAY");
    assert!(code == 3 && said.contains("Lead time of UA: Shop has 0, lead time 26 weeks; Store has 3, lead time 40 weeks."), "{code} {said}");
    let (code, said) = late("2020-01-01");
    assert!(code == 5 && said.contains("Lead time of UA: Shop has 0, lead time 26 weeks; Store not known, the offer is of 2020-01-01."), "{code} {said}");
    // A rating without a source or that is missing is no reason to take a part.
    let none = |table: &str| d.say(&offers(""), table, &["--parts", "parts.csv"]).1;
    let two = part("UA", "SOT-23-5", "16", "200") + &part("GOOD", "SOT-23-5", "20", "200");
    assert!(none(&two).contains("Alternates for UA: GOOD."));
    assert!(none(&two.replace("GOOD,SOT-23-5,Input V,max,20,p. 4", "GOOD,SOT-23-5,Input V,max,20,")).contains("Alternates for UA: none in the table."));
    assert!(none(&two.replace("GOOD,SOT-23-5,Dropout mV,min,200,p. 5\n", "")).contains("Alternates for UA: none in the table."));
    assert!(none(&part("GOOD", "SOT-23-5", "20", "200")).contains("Alternates for UA: not known"));
}
