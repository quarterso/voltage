//! Through the real program. The waves are made here bit by bit, from the rules of each bus, and not by the reader.

use std::process::Command;

type Wave = Vec<(u64, u8, u8)>;

/// An I2C bus in microseconds: time, clock, data.
struct I2c(u64, Wave);

impl I2c {
    fn put(&mut self, c: u8, d: u8) {
        self.0 += 2;
        self.1.push((self.0, c, d));
    }
    fn start(&mut self) {
        let low = self.1.last().unwrap().1 == 0;
        if low {
            self.put(0, 1);
        }
        self.put(1, 1);
        self.put(1, 0);
        self.put(0, 0);
    }
    fn byte(&mut self, v: u8, answer: bool) {
        for k in 0..9 {
            let d = if k < 8 { v >> (7 - k) & 1 } else { u8::from(!answer) };
            self.put(0, d);
            self.put(1, d);
            self.put(0, d);
        }
    }
    fn stop(&mut self) {
        self.put(0, 0);
        self.put(1, 0);
        self.put(1, 1);
    }
    /// Asks register 0F of 6A, and gets this byte.
    fn identity(&mut self, answers: bool, id: u8) {
        self.start();
        self.byte(0xd4, answers);
        if answers {
            self.byte(0x0f, true);
            self.start();
            self.byte(0xd5, true);
            self.byte(id, false);
        }
        self.stop();
    }
}

fn i2c(turns: &[(bool, u8)]) -> String {
    let mut b = I2c(0, vec![(0, 1, 1)]);
    turns.iter().for_each(|t| b.identity(t.0, t.1));
    b.1.iter().fold("Time (us),D0,D1\n".to_string(), |s, r| format!("{s}{},{},{}\n", r.0, r.1, r.2))
}

/// Mode 0: the data stands before the clock rises. 9F goes out, and these bytes come back.
fn spi(back: [u8; 3]) -> String {
    let mut out = "Time (us),CLK,MOSI,MISO,CS\n0,0,0,0,1\n5,0,0,0,0\n".to_string();
    let mut t = 10;
    for (a, b) in [0x9f, 0, 0, 0].into_iter().zip([0, back[0], back[1], back[2]]) {
        for k in (0..8).rev() {
            let (x, y) = (a >> k & 1, b >> k & 1);
            out += &format!("{t},0,{x},{y},0\n{},1,{x},{y},0\n{},0,{x},{y},0\n", t + 2, t + 4);
            t += 5;
        }
    }
    out + &format!("{t},0,0,0,1\n")
}

/// 8N1 at 115200 bit/s, and the line at rest after it.
fn uart(text: &str) -> String {
    let mut bits = vec![1; 5];
    for b in text.bytes() {
        bits.push(0);
        bits.extend((0..8).map(|k| b >> k & 1));
        bits.push(1);
    }
    bits.extend([1; 5]);
    bits.iter().enumerate().fold("Time (s),TX\n".to_string(), |s, (k, b)| format!("{s}{:.9},{b}\n", k as f64 / 115_200.))
}

/// One CAN frame of 11 bits identifier at 500 kbit/s, with its check, its stuffed bits and an answer.
fn can(id: u32, data: &[u8], answer: bool) -> String {
    let mut b: Vec<u8> = vec![0];
    let mut put = |v: u32, n: u32| b.extend((0..n).rev().map(|k| (v >> k & 1) as u8));
    put(id, 11);
    put(0, 3);
    put(data.len() as u32, 4);
    data.iter().for_each(|d| put(u32::from(*d), 8));
    let sum = b.iter().fold(0u32, |c, x| {
        let turn = u32::from(*x) != (c >> 14 & 1);
        let c = c << 1 & 0x7fff;
        if turn { c ^ 0x4599 } else { c }
    });
    b.extend((0..15).rev().map(|k| (sum >> k & 1) as u8));
    let mut raw: Vec<u8> = vec![];
    for x in b {
        raw.push(x);
        if raw.len() >= 5 && raw[raw.len() - 5..].iter().all(|y| *y == x) {
            raw.push(1 - x);
        }
    }
    raw.extend([1, u8::from(!answer), 1]);
    raw.extend([1; 12]);
    let head = "Time (us),RX\n0,1\n".to_string();
    raw.iter().enumerate().fold(head, |s, (k, x)| format!("{s}{},{x}\n", 40 + 2 * k))
}

#[test]
fn row_110_buses_are_brought_up_with_the_identity_and_the_state_of_each() {
    let dir = std::env::temp_dir().join(format!("voltage-buses-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let say = |capture: String, row: &str| {
        std::fs::write(dir.join("c.csv"), capture).unwrap();
        std::fs::write(dir.join("e.csv"), format!("Device,Bus,Lines,Rate,Mode,Address,Send,Expect\n{row}\n")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_voltage")).args(["buses", "c.csv", "e.csv"]).current_dir(&dir).output().expect("run voltage");
        (o.status.code().expect("exit code"), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    };
    // I2C: the identity register 0F of the device 6A holds 6C.
    let imu = "IMU,i2c,scl=D0 sda=D1,,,6A,0F,6C";
    let (code, said) = say(i2c(&[(true, 0x6c), (true, 0x6c)]), imu);
    assert!(code == 0 && said.contains("identity as expected: 6C, 2 times") && said.contains("All 3 checks passed"), "{code} {said}");
    // One wrong answer of two is a fail, and so is a device that never answers.
    let (code, said) = say(i2c(&[(true, 0x6c), (true, 0x69)]), imu);
    assert!(code == 3 && said.contains("1 of 2 times something else came back, such as 69"), "{code} {said}");
    let (code, said) = say(i2c(&[(false, 0)]), imu);
    assert!(code == 3 && said.contains("no answer at 6A, 1 times"), "{code} {said}");
    // Once it did not answer: nobody can say why.
    assert_eq!(say(i2c(&[(false, 0), (true, 0x6c)]), imu).0, 5);
    // Another address, or another register, was never asked.
    for other in ["IMU,i2c,scl=D0 sda=D1,,,68,0F,6C", "IMU,i2c,scl=D0 sda=D1,,,6A,75,6C"] {
        assert_eq!(say(i2c(&[(true, 0x6c)]), other).0, 5, "{other}");
    }
    // SPI: a flash answers 9F with EF 40 18.
    let flash = "Flash,spi,clk=CLK out=MOSI in=MISO select=CS,,0,,9F,EF 40 18";
    let (code, said) = say(spi([0xef, 0x40, 0x18]), flash);
    assert!(code == 0 && said.contains("EF 40 18, 1 times"), "{code} {said}");
    let (code, said) = say(spi([0xff; 3]), flash);
    assert!(code == 3 && said.contains("The line from the device never moves"), "{code} {said}");
    assert_eq!(say(spi([0xef, 0x40, 0x17]), &flash.replace("18", "xx")).0, 0);
    // 00 is expected and the line is dead: nobody can tell the two apart. When the line moves elsewhere, 00 is an answer.
    let (code, said) = say(spi([0; 3]), &flash.replace("EF 40 18", "00"));
    assert!(code == 5 && said.contains("a line with no device on it looks the same"), "{code} {said}");
    assert_eq!(say(spi([0, 0x40, 0x18]), &flash.replace("EF 40 18", "00")).0, 0);
    // The controller read three bytes and four are expected: that is no fault of the device. A wrong byte in it still is.
    let longer = flash.replace("18", "18 C2");
    let (code, said) = say(spi([0xef, 0x40, 0x18]), &longer);
    assert!(code == 5 && said.contains("1 of 1 reads have fewer bytes than Expect"), "{code} {said}");
    assert_eq!(say(spi([0xef, 0x41, 0x18]), &longer).0, 3);
    // UART: the text of the boot, and the same line read at a wrong speed.
    let gps = "GPS,uart,line=TX,115200,8N1,,,ready";
    let (code, said) = say(uart("GPS ready"), gps);
    assert!(code == 0 && said.contains("9 pieces read"), "{code} {said}");
    assert_eq!(say(uart("GPS wait"), gps).0, 3);
    assert_eq!(say(uart("GPS ready"), &gps.replace("115200", "57600")).0, 3);
    // CAN: one frame, then one that nobody answers.
    let motor = "Motor,can,line=RX,500000,,123,,DE AD";
    let (code, said) = say(can(0x123, &[0xde, 0xad], true), motor);
    assert!(code == 0 && said.contains("sends what is expected: DE AD, 1 times"), "{code} {said}");
    let (code, said) = say(can(0x123, &[0xde, 0xad], false), motor);
    assert!(code == 3 && said.contains("nobody answered"), "{code} {said}");
    // A cut capture is not passed, and a wire that is not there is refused.
    let mut cut = i2c(&[(true, 0x6c)]);
    cut.pop();
    assert_eq!(say(cut, imu).0, 5);
    assert_eq!(say(i2c(&[(true, 0x6c)]), &imu.replace("D1", "D7")).0, 2);
    std::fs::remove_dir_all(&dir).ok();
}
