//! Scale work M3: a capture over the limit is not read. It is named with its size and the limit, and nothing of it passes.
//! The file is sparse: long, and holds nothing.

#[test]
fn a_capture_over_the_limit_is_refused_with_both_numbers() {
    let dir = std::env::temp_dir().join(format!("voltage-limit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join("huge.csv")).unwrap().set_len(voltage::csv::LARGEST_CAPTURE + 1).unwrap();
    let b = voltage::bench::read(&dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let why = b.files[0].refused.as_deref().unwrap();
    assert!(why.contains("it is 2049 MB") && why.contains("limit of 2048 MB"), "{why}");
    assert!(b.rows.is_empty());
}
