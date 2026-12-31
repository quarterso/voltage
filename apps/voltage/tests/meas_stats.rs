//! The spread and the yield of a Monte Carlo run of the tolerance example.

use std::sync::atomic::AtomicBool;

use voltage::meas_stats::over;
use voltage::work::work;

#[test]
fn a_hundred_random_runs_have_their_spread_and_yield() {
    let a = work(&voltage::samples::tolerance_run(), "tolerance", None, &AtomicBool::new(false));
    assert_eq!(a.faults, vec![], "{}", a.netlist);
    let (limits, bad) = voltage::sim_check::in_drawing(&a.netlist);
    assert!(bad.is_empty(), "{bad:?}");
    let v = voltage::sim_check::check(&a, &quarter_report::limits::Limits { title: String::new(), all: limits });
    let s = over(&a.meas, &v);
    let t = s.iter().find(|s| s.name.eq_ignore_ascii_case("t63")).expect("t63");
    assert_eq!((t.found + t.missing, t.bins.iter().sum::<usize>()), (100, t.found));
    assert!(t.min < t.mean && t.mean < t.max && t.sd > 0., "{t:?}");
    assert!(t.passed > 0 && t.failed > 0, "{t:?}");
}
