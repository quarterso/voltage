//! Scale work M3: how much memory a folder with one large capture takes, against the size of the file. The capture is made
//! here. `QUARTER_SCALE_MB` sets its size (24 when it is not set). Run with `--nocapture` to read the numbers.
//! One test only in this file: the counter is of the whole program.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counted;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn took(n: usize) {
    PEAK.fetch_max(NOW.fetch_add(n, Relaxed) + n, Relaxed);
}

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            took(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        NOW.fetch_sub(l.size(), Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            if new > l.size() {
                took(new - l.size());
            } else {
                NOW.fetch_sub(l.size() - new, Relaxed);
            }
        }
        q
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

#[test]
fn a_large_capture_takes_under_two_and_a_half_times_its_size() {
    let mb: usize = std::env::var("QUARTER_SCALE_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(24);
    let dir = std::env::temp_dir().join(format!("voltage-scale-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let size = {
        let mut text = String::with_capacity((mb << 20) + 100);
        text.push_str("Time (s),CH1 (V),CH2 (V)\n");
        let mut i = 0u64;
        while text.len() < mb << 20 {
            let _ = writeln!(text, "{:.9e},{:.6e},{:.6e}", i as f64 * 1e-6, if i % 100 < 50 { 0. } else { 3.3 }, (i as f64 * 0.01).sin());
            i += 1;
        }
        std::fs::write(dir.join("long.csv"), &text).unwrap();
        text.len()
    };
    let before = NOW.load(Relaxed);
    PEAK.store(before, Relaxed);
    let from = Instant::now();
    let b = voltage::bench::read(&dir).unwrap();
    let millis = from.elapsed().as_millis();
    let peak = PEAK.load(Relaxed) - before;
    std::fs::remove_dir_all(&dir).ok();
    println!("voltage: file {} MB, read and measured in {millis} ms, peak memory {} MB, {:.2} times the file", size >> 20, peak >> 20, peak as f64 / size as f64);
    assert_eq!(b.files[0].refused, None);
    assert_eq!(b.rows.len(), 2);
    assert!(b.rows.iter().all(|r| r.measured.is_some()));
    assert!((peak as f64) < 2.5 * size as f64, "{:.2} times the file", peak as f64 / size as f64);
}
