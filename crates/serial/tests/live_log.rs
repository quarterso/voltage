//! "Plot numbers from a live log": the numbers of a log become a curve, and a line that is cut or damaged gives no
//! wrong point. The door is the one the serial window uses: `Record::take` with the bytes as the port gives them, then the
//! channels that the chart draws. Not driven here: the pixels of the chart and a real port (no board is on the test computer).

use quarter_serial::Record;

fn values(r: &Record, name: &str) -> Vec<f64> {
    r.channels.iter().find(|c| c.name == name).map(|c| c.v.iter().copied().collect()).unwrap_or_default()
}

/// By hand: three lines, so temp is 23.5, 24, 24.5 and hum is 40, 41, 42.
const LOG: &[u8] = b"temp=23.5 hum=40\ntemp=24 hum=41\ntemp=24.5 hum=42\n";

#[test]
fn the_same_curve_comes_from_a_log_in_pieces_of_any_size() {
    for size in 1..=LOG.len() {
        let mut r = Record::default();
        for (i, piece) in LOG.chunks(size).enumerate() {
            r.take(i as f64 * 0.1, piece);
        }
        assert_eq!(values(&r, "temp"), [23.5, 24., 24.5], "pieces of {size} bytes");
        assert_eq!(values(&r, "hum"), [40., 41., 42.], "pieces of {size} bytes");
        assert_eq!(r.channels.len(), 2, "pieces of {size} bytes");
        assert_eq!(r.skipped, 0);
    }
}

#[test]
fn a_log_cut_anywhere_gives_the_points_of_the_whole_lines_and_no_more() {
    let temps = [23.5, 24., 24.5];
    for cut in 0..=LOG.len() {
        let mut r = Record::default();
        r.take(0., &LOG[..cut]);
        let whole = LOG[..cut].iter().filter(|b| **b == b'\n').count();
        assert_eq!(values(&r, "temp"), temps[..whole], "cut at byte {cut}");
        assert_eq!(values(&r, "hum"), [40., 41., 42.][..whole], "cut at byte {cut}");
        // What was not ended is not a line yet: it stands in the open part, and no number of it was drawn.
        assert_eq!(r.lines.len(), whole, "cut at byte {cut}");
    }
}

#[test]
fn a_damaged_line_gives_no_point_and_is_counted() {
    let mut r = Record::default();
    // 1 fine; 2 a byte that is no text where a digit was; 3 a control byte where a digit was; 4 fine; 5 colours, which are no damage;
    // 6 a Latin-1 sign behind the number (no point, which the window says: the line is kept in the log).
    r.take(0., b"temp=20\ntemp=2\xff3\ntemp=2\x003\ntemp=21\n\x1b[32mtemp=22\x1b[0m\ntemp=23.5\xb0C\n");
    assert_eq!(values(&r, "temp"), [20., 21., 22.], "2\\xff3 is not 2, and not 23 either");
    assert_eq!(r.skipped, 3);
    assert_eq!(r.lines.len(), 6, "every line stays in the log");
}

#[test]
fn a_line_cut_for_being_too_long_gives_no_point_from_either_piece() {
    // The limit is 4096 bytes. 4089 commas, then " temp=2" make exactly 4096: the first piece ends inside the number 23.5.
    let mut line = ",".repeat(4089);
    line += " temp=23.5 end\n";
    let mut r = Record::default();
    r.take(0., line.as_bytes());
    assert!(values(&r, "temp").is_empty(), "a temp of 2 came out of the number 23.5: {:?}", r.channels);
    assert_eq!(r.skipped, 1);
    // The line after it is whole again.
    r.take(1., b"temp=25\n");
    assert_eq!(values(&r, "temp"), [25.]);
}

#[test]
fn a_port_opened_in_the_middle_of_a_line_gives_no_point_from_that_line() {
    let mut r = Record::default();
    r.listening_began();
    // "3.5" is the end of "temp=23.5": taken for a number on its own it would be a value of 3.5.
    r.take(0., b"3.5\ntemp=24\n");
    assert_eq!(values(&r, "temp"), [24.]);
    assert_eq!(r.channels.len(), 1, "no curve called value 1: {:?}", r.channels);
    assert_eq!(r.skipped, 1);
    // A log that is read from its start has no such first line.
    let mut r = Record::default();
    r.take(0., b"3.5\ntemp=24\n");
    assert_eq!(r.channels.len(), 2);
}

#[test]
fn a_board_that_starts_again_is_said_and_each_run_is_its_own() {
    let mut r = Record::default();
    // The board says its own times: 1 s, 2 s, then 10 ms after it started anew.
    r.take(0., b">x:1000:5\n>x:2000:6\n>y:1000:1\n");
    assert_eq!((values(&r, "x"), r.restarts), (vec![5., 6.], 0));
    r.take(0., b">x:10:7\n>x:20:8\n");
    assert_eq!(r.restarts, 1, "the window says that the first run is no longer drawn");
    assert_eq!(values(&r, "x"), [7., 8.], "the curve is the last run, not the two runs run together");
    assert_eq!(values(&r, "y"), [1.], "a curve that did not start again is left");
}

#[test]
fn nan_and_endless_numbers_and_empty_input_give_no_point() {
    let mut r = Record::default();
    r.take(0., b"");
    r.take(0., b"\n\n\n");
    r.take(0., b"temp=nan\ntemp=inf\ntemp=-inf\ntemp=\ntemp=1e999\n");
    assert!(r.channels.is_empty(), "{:?}", r.channels);
    assert_eq!(r.lines.len(), 8);
    r.take(0., b"temp=1.7976931348623157e308\n");
    assert_eq!(values(&r, "temp"), [f64::MAX], "a value exactly at its limit is a value");
}
