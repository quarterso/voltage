//! Through the real program. By hand: a resistor of 0.25 W to 70 C that is at zero at 155 C has 0.25 x 55 / 85 =
//! 0.1618 W at 100 C, and half of that is 0.0809 W: too little for 0.09 W. One of 0.5 W has 0.3235 W, and half is 0.1618 W. The
//! voltage of 40 V needs 50 V at 80 %. The lowest temperature is -30 C, and a part that goes to -25 C does not.

use std::process::Command;

use voltage::choose::left;

const NEEDS: &str = "Quantity,Kind,Applied,Use at most %,Margin\nPower W,max,0.09,50,\nVoltage V,max,40,80,\nHot C,max,100,,25\nCold C,min,-30,,\n";
const HEAD: &str = "Part,Quantity,Rating,Full to C,Zero at C,Source\n";

/// The four ratings of a part.
fn part(name: &str, watts: &str, volts: &str, cold: &str) -> String {
    format!("{name},Power W,{watts},70,155,sheet p. 3\n{name},Voltage V,{volts},,,sheet p. 3\n{name},Hot C,155,,,sheet p. 1\n{name},Cold C,{cold},,,sheet p. 1\n")
}

#[test]
fn row_64_a_part_is_chosen_by_rating_derating_and_temperature() {
    assert!((left(0.25, 70., 155., 100.) - 0.161765).abs() < 1e-6);
    assert_eq!((left(0.25, 70., 155., 25.), left(0.25, 70., 155., 200.)), (0.25, 0.));
    let dir = std::env::temp_dir().join(format!("voltage-choose-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("needs.csv"), NEEDS).unwrap();
    let say = |parts: &str, more: &[&str]| {
        std::fs::write(dir.join("parts.csv"), format!("{HEAD}{parts}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["choose", "needs.csv", "parts.csv"]).args(more).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let at = ["--ambient", "100"];
    let all = part("R0603", "0.25", "75", "-55") + &part("R1206", "0.5", "50", "-55") + &part("LOWV", "0.5", "49", "-55") + &part("WARM", "0.5", "50", "-25");
    let (code, said) = say(&all, &at);
    assert!(code == 0 && said.contains("Fits: R1206. Does not fit: R0603, LOWV, WARM. Not known: none."), "{code} {said}");
    assert!(said.contains("R0603, Power W: rated 0.25, 0.1618 at 100 C, usable to 0.0809, asked 0.09: NO") && said.contains("LOWV, Voltage V: rated 49, usable to 39.2000, asked 40: NO"), "{said}");
    // None fits.
    assert_eq!(say(&part("R0603", "0.25", "75", "-55"), &at).0, 3);
    // Without the ambient, without a rating, or without a page to look it up, nothing is known to fit.
    let one = part("R1206", "0.5", "50", "-55");
    assert_eq!(say(&one, &at).0, 0);
    let (code, said) = say(&one, &[]);
    assert!(code == 5 && said.contains("--ambient is not given") && said.contains("Not known: R1206."), "{code} {said}");
    let (code, said) = say(&one.replace("R1206,Cold C,-55,,,sheet p. 1\n", ""), &at);
    assert!(code == 5 && said.contains("R1206, Cold C: no rating in the table: not checked"), "{code} {said}");
    let (code, said) = say(&one.replace("50,,,sheet p. 3", "50,,,"), &at);
    assert!(code == 5 && said.contains("not checked, no source"), "{code} {said}");
    // A quantity that is written another way is refused, and so is a rating with a unit.
    assert_eq!(say(&one.replace("Voltage V", "Volts"), &at).0, 2);
    assert_eq!(say(&one.replace("0.5,70", "0.5W,70"), &at).0, 2);
    // A P-channel part of -30 V does not stand -40 V. With signs the numbers would say that it does, so signs are refused.
    let (code, said) = say(&one.replace("Voltage V,50", "Voltage V,-50"), &at);
    assert!(code == 2 && said.contains("write the size without its sign"), "{code} {said}");
    assert_eq!(say(&one.replace("Cold C,-55,,", "Cold C,-55,70,155"), &at).0, 2);
    std::fs::write(dir.join("needs.csv"), NEEDS.replace("max,40", "max,-40")).unwrap();
    assert_eq!(say(&one, &at).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
