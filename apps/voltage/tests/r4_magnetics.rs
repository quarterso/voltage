//! Through the real program, on made-up cores. By hand, and with python3 for the resistance after Dowell.
//!
//! Inductor of 10 uH: AL is 95 nH at least, so 10 turns give 9.5 uH and 11 are needed. The flux is at most 105 x 11 x 5 A / 50 mm2 =
//! 115.5 mT, and on 20 mm2 it is 288.75 mT. Loss of the core at 200 kHz and 23.1 mT: 300 x 2^1.5 x 0.231^2.5 x 2000 mm3 = 0.044 W.
//!
//! Transformer: 48 V for 4 us on 50 mm2 swing the flux by 3840 / N mT. With 24 turns that is 80 mT to each side; the loss is
//! 1.360 W in the copper and 0.971 W in the core. 20 turns lose 2.666 W.

use std::process::Command;

const HEAD: &str = "Core,AL nH,AL tolerance %,Ae mm2,Bsat mT,Window mm2,Turn mm,Ve mm3,Loss kW/m3,At kHz,At mT,f power,B power,Source\n";
const INDUCTOR: &str = "inductor cores.csv --uh 10 --peak 5 --rms 4 --ripple 2 --khz 200 --wire 0.5 --strand 0.1 --layers 2 --loss 0.5";
const TRANSFORMER: &str = "transformer cores.csv --volts 48 --on-us 4 --ratio 4 --rms 2 --rms2 8 --khz 200 --wire 0.2 --strand 0.1 --layers 2 --wire2 1 --strand2 0.1 --layers2 1";

#[test]
fn row_19_a_core_with_its_turns_for_an_inductor_and_a_transformer() {
    let dir = std::env::temp_dir().join(format!("voltage-magnetics-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |cores: &str, words: &str| {
        std::fs::write(dir.join("cores.csv"), format!("{HEAD}{cores}")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).arg("magnetics").args(words.split(' ')).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    let big = "BIG,100,5,50,400,40,40,2000,300,100,100,1.5,2.5,sheet 1\n";
    let small = "SMALL,100,5,20,300,40,40,2000,300,100,100,1.5,2.5,sheet 2\n";
    let (code, said) = say(&format!("{small}{big}"), INDUCTOR);
    assert!(code == 0 && said.contains("Fits: BIG. Does not fit: SMALL."), "{code} {said}");
    assert!(said.contains("BIG: 11 turns, 115.5 mT of 320.0") && said.contains("0.374 W (0.330 copper, 0.044 core) of 0.5: fits"), "{said}");
    assert!(said.contains("SMALL: 11 turns, 288.8 mT of 240.0") || said.contains("SMALL: 11 turns, 288.7 mT of 240.0"), "{said}");
    assert_eq!(say(small, INDUCTOR).0, 3);
    // Too much loss, and a window that is too small.
    assert_eq!(say(big, &INDUCTOR.replace("--loss 0.5", "--loss 0.3")).0, 3);
    assert_eq!(say(big, &format!("{INDUCTOR} --fill 0.1")).0, 3);
    // Without a source, without the loss curve or without AL nobody knows.
    assert_eq!(say(&big.replace("sheet 1", ""), INDUCTOR).0, 5);
    let (code, said) = say(&big.replace("300,100,100,1.5,2.5", ",,,,"), INDUCTOR);
    assert!(code == 5 && said.contains("the loss of the core is not known"), "{code} {said}");
    assert_eq!(say(&big.replace("BIG,100,5", "BIG,,"), INDUCTOR).0, 5);
    // Without that curve the copper alone can still be too much.
    assert_eq!(say(&big.replace("300,100,100,1.5,2.5", ",,,,"), &INDUCTOR.replace("--loss 0.5", "--loss 0.3")).0, 3);

    let core = "T,,,50,400,60,40,2000,300,100,100,1.5,2.5,sheet 3\n";
    let (code, said) = say(core, &format!("{TRANSFORMER} --swing both --loss 2.4"));
    assert!(code == 0 && said.contains("T: 24 to 6 turns, 80.0 mT of 320.0") && said.contains("2.331 W (1.360 copper, 0.971 core)"), "{code} {said}");
    assert_eq!(say(core, &format!("{TRANSFORMER} --swing both --loss 2")).0, 3);
    // Flux that goes up from 200 mT and back: 200 + 3840 / N stays under 320 mT from 32 turns on.
    let (code, said) = say(core, &format!("{TRANSFORMER} --swing one --remanence 200 --loss 2.4"));
    assert!(code == 0 && said.contains("T: 32 to 8 turns, 320.0 mT of 320.0"), "{code} {said}");
    // 4 A RMS with a ripple of 2 A has a peak of 3.958 + 1 A at least.
    let (code, said) = say(big, &INDUCTOR.replace("--peak 5", "--peak 4.1"));
    assert!(code == 2 && said.contains("--peak is below 4.958 A"), "{code} {said}");
    // What is missing or does not belong is refused.
    for bad in [format!("{TRANSFORMER} --swing one --loss 2.4"), format!("{TRANSFORMER} --loss 2.4"), format!("{INDUCTOR} --volts 5"), INDUCTOR.replace("--rms 4", "--rms 6"), INDUCTOR.replace("--strand 0.1", "--strand 2")] {
        assert_eq!(say(big, &bad).0, 2, "{bad}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
