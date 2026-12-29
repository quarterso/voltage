//! The proof that real scope files were read against a second program is kept in `proofs/scopes.json`. These fail when it
//! no longer fits the reader. Then the proof is made again on the test computer:
//!   python3 -I tools/check/bench.py VOLTAGE FOLDER --proof apps/voltage/proofs/scopes.json
//! (FOLDER is the one of tools/check/scopes.py, VOLTAGE the built `voltage`).

use voltage::proof::{self, UNNAMED};

#[test]
fn the_proof_is_there_and_every_record_is_whole() {
    let r = proof::record().unwrap();
    assert!(r.files.len() >= 28, "only {} files are kept as proof", r.files.len());
    assert_eq!(r.wrong, 0, "the proof was kept with {} wrong", r.wrong);
    for f in &r.files {
        assert!(f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{}: sha256 {}", f.file, f.sha256);
        assert!(!f.maker.is_empty() && !f.named_by.is_empty() && f.numbers > 0, "{}", f.file);
        assert!(f.largest_difference <= 1e-9, "{}: {} apart from the second program", f.file, f.largest_difference);
    }
    let mut hashes: Vec<&str> = r.files.iter().map(|f| f.sha256.as_str()).collect();
    hashes.sort_unstable();
    hashes.dedup();
    assert_eq!(hashes.len(), r.files.len(), "two records are of the same file");
    let mut makers: Vec<&str> = r.files.iter().map(|f| f.maker.as_str()).filter(|m| *m != UNNAMED).collect();
    makers.sort_unstable();
    makers.dedup();
    assert!(makers.len() >= 5, "{makers:?}");
}

#[test]
fn the_proof_is_of_the_reader_as_it_is() {
    let r = proof::record().unwrap();
    assert_eq!(r.reader_fnv64, proof::reader_now(), "apps/voltage/src/scope.rs or csv.rs changed after the real files were read against a second program: make the proof again (see the top of this file)");
}

#[test]
fn what_voltage_says_of_it_is_what_was_kept() {
    let said = proof::line();
    assert!(said.starts_with("read against a second program: ") && said.contains(" files from ") && !said.contains("changed since"), "{said}");
}
